//! What agents and planning helpers used, and the person's limits for a week. Only what was measured or
//! reported: how long an agent's program was open, and the tokens a provider counted. Nothing is guessed
//! from the length of a text, and there are no prices.
//!
//! For this device only: never in the change feed, an export, or a shared project.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::connector::schedule::{civil_from_days, days_from_civil, local_minutes};
use crate::error::CoreError;
use crate::store::ProjectStore;
use crate::{db, model};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60;
/// Without a word for this long the computer slept, and that time wasn't used.
const ASLEEP: i64 = 5 * MINUTE;
/// More than one request can use, so a server can't write nonsense into the week's total.
const MOST_TOKENS: i64 = 100_000_000;

/// `agent_setting` keys: the limits, and which of them the person was told about.
const TOKENS: &str = "week_tokens";
const HOURS: &str = "week_hours";
const TOLD: &str = "week_told";

/// Projects and tasks are only named, not referred to: deleting one doesn't give its week back.
pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TABLE ai_use (
            id INTEGER PRIMARY KEY,
            at INTEGER NOT NULL,
            provider TEXT NOT NULL,
            model TEXT NOT NULL,
            keyed INTEGER NOT NULL,
            project_id TEXT NOT NULL,
            tokens_in INTEGER,
            tokens_out INTEGER
         );
         CREATE INDEX ai_use_by_time ON ai_use (at);
         CREATE TABLE agent_time (
            id INTEGER PRIMARY KEY,
            run_id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            agent TEXT NOT NULL,
            queued INTEGER NOT NULL,
            began INTEGER NOT NULL,
            seen INTEGER NOT NULL
         );
         CREATE INDEX agent_time_by_run ON agent_time (run_id);
         CREATE INDEX agent_time_by_time ON agent_time (seen);",
    )?;
    Ok(())
}

/// The tokens a provider counted for one request, as far as it said.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Used {
    pub input: Option<i64>,
    pub output: Option<i64>,
}

impl Used {
    /// Counts are totals so far, so the newest one said is the one that holds.
    pub(crate) fn hear(&mut self, input: Option<i64>, output: Option<i64>) {
        let fair = |count: &i64| (0..=MOST_TOKENS).contains(count);
        self.input = input.filter(fair).or(self.input);
        self.output = output.filter(fair).or(self.output);
    }

    pub(crate) fn words(self) -> String {
        match (self.input, self.output) {
            (None, None) => "The provider didn't report tokens.".into(),
            (input, output) => {
                let said = |count: Option<i64>| count.map_or("not reported".into(), grouped);
                format!("Tokens: {} in, {} out.", said(input), said(output))
            }
        }
    }
}

/// The person's limits for a week, which begins on Monday. Nothing is limited until they say so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct UsageLimits {
    /// Tokens of planning helpers, over all providers with a key.
    #[serde(default)]
    pub tokens: Option<i64>,
    /// Hours that agents started by the queue are open, added up.
    #[serde(default)]
    pub hours: Option<i64>,
}

/// What one project, agent, or model used in a week.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct UsageLine {
    pub name: String,
    pub minutes: i64,
    pub requests: i64,
    pub tokens: i64,
    /// Requests whose provider didn't say all it counted, so `tokens` is less than what was used.
    pub unreported: i64,
    /// All of it in words, the same in every app.
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentUsage {
    /// The Monday it begins on.
    pub week: String,
    pub by_project: Vec<UsageLine>,
    /// Agents, then the models that planning helpers asked.
    pub by_source: Vec<UsageLine>,
    pub limits: UsageLimits,
    /// What counts toward each limit.
    pub limited_tokens: i64,
    pub queue_minutes: i64,
    /// How far each limit is used up, in words. Empty for one that isn't set.
    pub token_words: String,
    pub hour_words: String,
    /// What these numbers leave out, when something is.
    pub note: String,
}

/// `12400` as `12,400`.
fn grouped(number: i64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `3 h 5 min`.
fn duration_words(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, 0) => "under a minute".into(),
        (0, rest) => format!("{rest} min"),
        (hours, 0) => format!("{} h", grouped(hours)),
        (hours, rest) => format!("{} h {rest} min", grouped(hours)),
    }
}

/// A week as moments: from its Monday at midnight, local time, up to the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Week {
    monday: i64,
    from: i64,
    to: i64,
}

impl Week {
    fn at(now: i64) -> Week {
        Week::of(now, local_minutes)
    }

    fn of(now: i64, local: impl Fn(i64) -> i64) -> Week {
        let day = local(now).div_euclid(DAY);
        // 1970-01-01, day 0, was a Thursday.
        Week::from(day - (day + 3).rem_euclid(7), local)
    }

    fn from(monday: i64, local: impl Fn(i64) -> i64) -> Week {
        let midnight = |day: i64| {
            let wanted = day * DAY;
            // The first guess is off by the zone, the second by a change of the clock in between.
            (0..3).fold(wanted * MINUTE, |at, _| at + (wanted - local(at)) * MINUTE)
        };
        Week { monday, from: midnight(monday), to: midnight(monday + 7) }
    }

    fn name(self) -> String {
        let (year, month, day) = civil_from_days(self.monday);
        format!("{year:04}-{month:02}-{day:02}")
    }

    /// The part of a time that lies in it.
    fn part(self, began: i64, seen: i64) -> i64 {
        (seen.min(self.to) - began.max(self.from)).max(0)
    }
}

/// A run's program opened. It counts for the queue when the queue is what started it.
pub(crate) fn run_opened(store: &ProjectStore, run_id: &str, now: i64) -> Result<(), CoreError> {
    store.connection().execute(
        "INSERT INTO agent_time (run_id, project_id, agent, queued, began, seen)
         SELECT agent_run.id, task.project_id, agent_run.agent,
                EXISTS (SELECT 1 FROM agent_queue
                        WHERE task_id = task.id AND state IN ('starting', 'working', 'checking')),
                ?2, ?2
         FROM agent_run JOIN task ON task.id = agent_run.task_id WHERE agent_run.id = ?1",
        params![run_id, now],
    )?;
    Ok(())
}

/// It's still open, or was until now. Said once a minute, so one that is killed has a time too.
pub(crate) fn run_seen(store: &ProjectStore, run_id: &str, now: i64) -> Result<(), CoreError> {
    let connection = store.connection();
    db::in_write(&connection, || {
        let last = connection
            .query_row("SELECT id, seen FROM agent_time WHERE run_id = ?1 ORDER BY id DESC LIMIT 1", [run_id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .optional()?;
        let Some((id, seen)) = last else { return Ok(()) };
        if now - seen > ASLEEP {
            connection.execute(
                "INSERT INTO agent_time (run_id, project_id, agent, queued, began, seen)
                 SELECT run_id, project_id, agent, queued, ?2, ?2 FROM agent_time WHERE id = ?1",
                [id, now],
            )?;
        } else {
            connection.execute("UPDATE agent_time SET seen = MAX(seen, ?2) WHERE id = ?1", [id, now])?;
        }
        Ok(())
    })
}

/// How long a run was open, all its resumes together. Nothing for one from before this was counted.
fn run_minutes(connection: &Connection, run_id: &str) -> Result<Option<i64>, CoreError> {
    let sql = "SELECT SUM(seen - began) FROM agent_time WHERE run_id = ?1";
    let millis: Option<i64> = connection.prepare_cached(sql)?.query_row([run_id], |row| row.get(0))?;
    Ok(millis.map(|millis| millis / MINUTE))
}

/// What a run used, for its place in the Runs tab. Empty for one from before this was counted.
pub(crate) fn run_words(connection: &Connection, run_id: &str) -> Result<String, CoreError> {
    let minutes = run_minutes(connection, run_id)?;
    Ok(minutes
        .map_or(String::new(), |minutes| format!("Open for {} in all. Tokens not reported.", duration_words(minutes))))
}

/// A provider answered a planning helper, whether the answer was of use or not.
pub(crate) fn helper_used(
    store: &ProjectStore,
    provider: &crate::ai::AiProvider,
    project_id: &str,
    used: Used,
    now: i64,
) -> Result<(), CoreError> {
    store.connection().execute(
        "INSERT INTO ai_use (at, provider, model, keyed, project_id, tokens_in, tokens_out)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![now, provider.name, provider.model, provider.keyed, project_id, used.input, used.output],
    )?;
    Ok(())
}

fn setting(connection: &Connection, key: &str) -> Result<Option<String>, CoreError> {
    let mut statement = connection.prepare_cached("SELECT value FROM agent_setting WHERE key = ?1")?;
    Ok(statement.query_row([key], |row| row.get(0)).optional()?)
}

fn limits(connection: &Connection) -> Result<UsageLimits, CoreError> {
    let number = |key| Ok::<_, CoreError>(setting(connection, key)?.and_then(|text| text.parse().ok()));
    Ok(UsageLimits { tokens: number(TOKENS)?, hours: number(HOURS)? })
}

fn limited_tokens(connection: &Connection, week: Week) -> Result<i64, CoreError> {
    let sql = "SELECT COALESCE(SUM(COALESCE(tokens_in, 0) + COALESCE(tokens_out, 0)), 0) FROM ai_use
               WHERE keyed AND at >= ?1 AND at < ?2";
    Ok(connection.query_row(sql, [week.from, week.to], |row| row.get(0))?)
}

fn queue_millis(connection: &Connection, week: Week) -> Result<i64, CoreError> {
    let mut statement =
        connection.prepare_cached("SELECT began, seen FROM agent_time WHERE queued AND seen > ?1 AND began < ?2")?;
    let rows = statement.query_map([week.from, week.to], |row| Ok(week.part(row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?.into_iter().sum())
}

/// Why no planning helper may ask a provider with a key now, if so.
pub(crate) fn helper_limit(store: &ProjectStore, now: i64) -> Result<Option<String>, CoreError> {
    let connection = store.connection();
    let Some(most) = limits(&connection)?.tokens else { return Ok(None) };
    Ok((limited_tokens(&connection, Week::at(now))? >= most).then(|| token_limit_reached(most)))
}

fn token_limit_reached(most: i64) -> String {
    format!(
        "This week's {} tokens for planning helpers are used up. Raise the limit, or wait until Monday.",
        grouped(most)
    )
}

/// Why the queue may start nothing more now, if so.
pub(crate) fn queue_limit(store: &ProjectStore, now: i64) -> Result<Option<String>, CoreError> {
    let connection = store.connection();
    let Some(most) = limits(&connection)?.hours else { return Ok(None) };
    Ok((queue_millis(&connection, Week::at(now))? >= most * 60 * MINUTE).then(|| hour_limit_reached(most)))
}

fn hour_limit_reached(most: i64) -> String {
    let hours = if most == 1 { "hour" } else { "hours" };
    format!(
        "This week's {most} {hours} for agents in the queue are used up. Raise the limit, or start it again next week."
    )
}

fn day_of(text: &str) -> Result<i64, CoreError> {
    model::validate_date(text)?;
    let mut parts = text.split('-').map(|part| part.parse::<i64>().unwrap_or_default());
    let mut next = || parts.next().unwrap_or_default();
    Ok(days_from_civil(next(), next() as u32, next() as u32))
}

fn usage(connection: &Connection, week: Week) -> Result<AgentUsage, CoreError> {
    #[derive(Default)]
    struct Sum {
        millis: i64,
        line: UsageLine,
    }
    let mut projects: BTreeMap<String, Sum> = BTreeMap::new();
    // Agents before models, each by name.
    let mut sources: BTreeMap<(bool, String), Sum> = BTreeMap::new();

    let mut statement =
        connection.prepare("SELECT project_id, agent, began, seen FROM agent_time WHERE seen >= ?1 AND began < ?2")?;
    let times = statement.query_map([week.from, week.to], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, week.part(row.get(2)?, row.get(3)?)))
    })?;
    for time in times {
        let (project, agent, millis) = time?;
        for sum in [projects.entry(project).or_default(), sources.entry((false, agent)).or_default()] {
            sum.millis += millis;
        }
    }

    let mut statement = connection
        .prepare("SELECT project_id, provider, model, tokens_in, tokens_out FROM ai_use WHERE at >= ?1 AND at < ?2")?;
    let requests = statement.query_map([week.from, week.to], |row| {
        let source = format!("{} · {}", row.get::<_, String>(1)?, row.get::<_, String>(2)?);
        Ok((row.get::<_, String>(0)?, source, row.get::<_, Option<i64>>(3)?, row.get::<_, Option<i64>>(4)?))
    })?;
    let mut unreported = 0;
    for request in requests {
        let (project, source, input, output) = request?;
        let is_partial = i64::from(input.is_none() || output.is_none());
        unreported += is_partial;
        for sum in [projects.entry(project).or_default(), sources.entry((true, source)).or_default()] {
            sum.line.requests += 1;
            sum.line.tokens += input.unwrap_or(0) + output.unwrap_or(0);
            sum.line.unreported += is_partial;
        }
    }

    let done = |name: String, sum: Sum, has_time: bool| {
        let mut line = UsageLine { name, minutes: sum.millis / MINUTE, ..sum.line };
        let mut words = Vec::new();
        if has_time {
            words.push(duration_words(line.minutes));
        }
        if line.requests > 0 {
            words.push(match line.unreported == line.requests && line.tokens == 0 {
                true => "tokens not reported".into(),
                false => format!("{} tokens", grouped(line.tokens)),
            });
            if line.unreported > 0 && line.tokens > 0 {
                let requests = if line.unreported == 1 { "request" } else { "requests" };
                words.push(format!("{} {requests} not fully reported", line.unreported));
            }
        }
        line.words = words.join(" · ");
        line
    };
    let mut by_project = Vec::new();
    for (id, sum) in projects {
        let sql = "SELECT name FROM project WHERE id = ?1";
        let name: Option<String> = connection.query_row(sql, [&id], |row| row.get(0)).optional()?;
        let has_time = sum.millis > 0 || sum.line.requests == 0;
        by_project.push(done(name.unwrap_or_else(|| "A deleted project".into()), sum, has_time));
    }
    by_project.sort_by_key(|line| line.name.to_lowercase());

    let limits = limits(connection)?;
    let (tokens, millis) = (limited_tokens(connection, week)?, queue_millis(connection, week)?);
    Ok(AgentUsage {
        week: week.name(),
        by_project,
        by_source: sources.into_iter().map(|((is_model, name), sum)| done(name, sum, !is_model)).collect(),
        limits,
        limited_tokens: tokens,
        queue_minutes: millis / MINUTE,
        token_words: limits.tokens.map_or(String::new(), |most| {
            format!("{} of {} tokens for planning helpers", grouped(tokens), grouped(most))
        }),
        hour_words: limits
            .hours
            .map_or(String::new(), |most| format!("{} of {most} h for the queue", duration_words(millis / MINUTE))),
        note: match unreported {
            0 => String::new(),
            _ => {
                "Some providers don't report every token, so more was used, and the token limit can't count it.".into()
            }
        },
    })
}

/// What to tell the person now: 80 % and 100 % of each limit, each once a week. A changed limit is a
/// new one.
fn to_tell(connection: &Connection, now: i64) -> Result<Vec<String>, CoreError> {
    let week = Week::at(now);
    let limits = limits(connection)?;
    let mut reached = Vec::new();
    let mut look = |name: &str, used: i64, most: i64, full: String, nearly: String| {
        if used >= most {
            reached.push((format!("{name}:{most}:100"), full));
        } else if used * 5 >= most * 4 {
            reached.push((format!("{name}:{most}:80"), nearly));
        }
    };
    if let Some(most) = limits.tokens {
        let nearly = format!("Planning helpers used 80% of this week's {} tokens.", grouped(most));
        look("tokens", limited_tokens(connection, week)?, most, token_limit_reached(most), nearly);
    }
    if let Some(most) = limits.hours {
        let nearly = format!("Agents in the queue used 80% of this week's {}.", duration_words(most * 60));
        look("hours", queue_millis(connection, week)?, most * 60 * MINUTE, hour_limit_reached(most), nearly);
    }
    if reached.is_empty() {
        return Ok(Vec::new());
    }
    let told = setting(connection, TOLD)?.unwrap_or_default();
    let mut told: Vec<&str> = told.split(' ').collect();
    let name = week.name();
    if told[0] != name {
        told = vec![&name];
    }
    let new: Vec<_> = reached.iter().filter(|(key, _)| !told.contains(&key.as_str())).collect();
    if new.is_empty() {
        return Ok(Vec::new());
    }
    told.extend(new.iter().map(|(key, _)| key.as_str()));
    crate::agents::AgentHub::set_setting(connection, TOLD, Some(&told.join(" ")))?;
    Ok(new.into_iter().map(|(_, words)| words.clone()).collect())
}

#[uniffi::export]
impl ProjectStore {
    /// What agents and planning helpers used in the week of a day, or in this one.
    pub fn agent_usage(&self, day: Option<String>) -> Result<AgentUsage, CoreError> {
        let week = match day {
            Some(day) => {
                let day = day_of(&day)?;
                Week::from(day - (day + 3).rem_euclid(7), local_minutes)
            }
            None => Week::at(db::now_millis()),
        };
        usage(&self.connection(), week)
    }

    /// Only for what the person just did: an agent must not raise its own limit.
    pub fn set_agent_usage_limits(&self, limits: UsageLimits) -> Result<(), CoreError> {
        if limits.tokens.is_some_and(|tokens| !(1_000..=1_000_000_000).contains(&tokens)) {
            return Err(CoreError::invalid("The limit is 1,000 to 1,000,000,000 tokens a week, or none."));
        }
        if limits.hours.is_some_and(|hours| !(1..=1_000).contains(&hours)) {
            return Err(CoreError::invalid("The limit is 1 to 1,000 hours a week, or none."));
        }
        let connection = self.connection();
        db::in_write(&connection, || {
            for (key, limit) in [(TOKENS, limits.tokens), (HOURS, limits.hours)] {
                let limit = limit.map(|limit| limit.to_string());
                crate::agents::AgentHub::set_setting(&connection, key, limit.as_deref())?;
            }
            Ok(())
        })
    }

    /// What to tell the person about their limits, each once, whichever window asks.
    pub fn agent_usage_to_tell(&self) -> Result<Vec<String>, CoreError> {
        let connection = self.connection();
        db::in_write(&connection, || to_tell(&connection, db::now_millis()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::ai::AiProvider;

    /// Wednesday 2026-12-30, noon in UTC.
    const NOW: i64 = 1_798_632_000_000;
    const HOUR: i64 = 60 * MINUTE;
    const WEEK: i64 = 7 * 24 * HOUR;

    struct Desk {
        store: Arc<ProjectStore>,
        project: String,
        task: String,
    }

    impl Desk {
        fn new() -> Desk {
            let store = ProjectStore::open(":memory:".into()).unwrap();
            let project = store.create_project("Website".into()).unwrap().id;
            let lane = store.lanes(project.clone()).unwrap()[1].id.clone();
            let task = store.create_task(lane, "Header".into(), false).unwrap().id;
            Desk { store, project, task }
        }

        fn sql(&self, sql: &str) {
            self.store.connection().execute_batch(sql).unwrap();
        }

        fn run(&self, id: &str) {
            self.sql(&format!(
                "INSERT INTO agent_run (id, task_id, agent, session, branch, folder, base, asked_at, started_at)
                 VALUES ('{id}', '{}', 'claude', '', '', '', '', 0, 0)",
                self.task
            ));
        }

        fn queue(&self) {
            self.sql(&format!(
                "INSERT INTO agent_queue (task_id, place, agent, state, since, seen)
                 VALUES ('{}', 1, 'claude', 'starting', 0, '')",
                self.task
            ));
        }

        /// Open from `began`, seen once a minute.
        fn open_for(&self, id: &str, began: i64, minutes: i64) {
            run_opened(&self.store, id, began).unwrap();
            for minute in 1..=minutes {
                run_seen(&self.store, id, began + minute * MINUTE).unwrap();
            }
        }

        fn ask(&self, keyed: bool, input: Option<i64>, output: Option<i64>) {
            let name = if keyed { "OpenAI" } else { "http://127.0.0.1:1/v1" };
            let provider = AiProvider { id: "p".into(), name: name.into(), model: "small".into(), keyed, active: true };
            helper_used(&self.store, &provider, &self.project, Used { input, output }, NOW).unwrap();
        }

        fn limit(&self, tokens: Option<i64>, hours: Option<i64>) {
            self.store.set_agent_usage_limits(UsageLimits { tokens, hours }).unwrap();
        }

        fn week(&self) -> AgentUsage {
            usage(&self.store.connection(), Week::at(NOW)).unwrap()
        }

        fn tell(&self, now: i64) -> Vec<String> {
            to_tell(&self.store.connection(), now).unwrap()
        }
    }

    #[test]
    fn a_week_goes_from_monday_to_monday_where_the_person_is() {
        for offset in [-10 * 60, 0, 330, 13 * 60] {
            let local = |at: i64| at.div_euclid(MINUTE) + offset;
            let week = Week::of(NOW, local);
            assert_eq!(week.name(), "2026-12-28");
            assert_eq!((local(week.from).rem_euclid(DAY), week.to - week.from), (0, WEEK));
            assert_eq!(Week::of(week.from, local), week);
            assert_eq!(Week::of(week.from - 1, local).name(), "2026-12-21");
            assert_eq!(Week::of(week.to, local).name(), "2027-01-04");
        }
        // An hour was skipped on Thursday, so this week is shorter.
        let change = NOW + 24 * HOUR;
        let summer = |at: i64| at.div_euclid(MINUTE) + if at >= change { 60 } else { 0 };
        let week = Week::of(NOW, summer);
        assert_eq!((week.to - week.from, summer(week.to).rem_euclid(DAY)), (WEEK - HOUR, 0));
    }

    #[test]
    fn a_run_counts_while_it_was_open_and_again_after_a_resume() {
        let desk = Desk::new();
        desk.run("a");
        let minutes = || run_minutes(&desk.store.connection(), "a").unwrap();
        assert_eq!(minutes(), None);
        desk.open_for("a", NOW, 10);
        desk.open_for("a", NOW + HOUR, 5);
        assert_eq!(minutes(), Some(15));
        assert_eq!(desk.week().by_source[0].words, "15 min");
    }

    #[test]
    fn a_computer_that_slept_used_no_time() {
        let desk = Desk::new();
        desk.run("a");
        desk.open_for("a", NOW, 10);
        let awake = NOW + 9 * HOUR;
        run_seen(&desk.store, "a", awake).unwrap();
        run_seen(&desk.store, "a", awake + 2 * MINUTE).unwrap();
        assert_eq!(run_minutes(&desk.store.connection(), "a").unwrap(), Some(12));
        let words = |id: &str| run_words(&desk.store.connection(), id).unwrap();
        assert_eq!(
            (words("a").as_str(), words("older").as_str()),
            ("Open for 12 min in all. Tokens not reported.", "")
        );
    }

    #[test]
    fn a_run_over_the_end_of_a_week_is_split() {
        let desk = Desk::new();
        desk.run("a");
        desk.queue();
        let week = Week::at(NOW);
        desk.open_for("a", week.to - 20 * MINUTE, 50);
        assert_eq!(desk.week().queue_minutes, 20);
        assert_eq!(usage(&desk.store.connection(), Week::at(week.to)).unwrap().queue_minutes, 30);
    }

    #[test]
    fn deleting_the_work_doesnt_give_the_week_back() {
        let desk = Desk::new();
        desk.run("a");
        desk.queue();
        desk.open_for("a", NOW, 90);
        desk.ask(true, Some(1_000), Some(234));
        desk.store.delete_project(desk.project.clone()).unwrap();
        let week = desk.week();
        assert_eq!((week.queue_minutes, week.limited_tokens), (90, 1_234));
        assert_eq!(week.by_project[0].name, "A deleted project");
        assert_eq!(week.by_project[0].words, "1 h 30 min · 1,234 tokens");
    }

    #[test]
    fn what_wasnt_reported_is_said_and_never_guessed() {
        let desk = Desk::new();
        desk.ask(false, None, None);
        let week = desk.week();
        assert_eq!(week.by_source[0].words, "tokens not reported");
        assert!(!week.note.is_empty());
        desk.ask(true, Some(12_000), Some(400));
        desk.ask(true, Some(50), None);
        let week = desk.week();
        assert_eq!(week.by_source[0].name, "OpenAI · small");
        assert_eq!(week.by_source[0].words, "12,450 tokens · 1 request not fully reported");
        assert_eq!(week.by_project[0].requests, 3);
    }

    #[test]
    fn counts_are_totals_and_nonsense_is_left_out() {
        let mut used = Used::default();
        used.hear(Some(25), Some(1));
        used.hear(None, Some(15));
        used.hear(Some(-1), Some(i64::MAX));
        assert_eq!(used, Used { input: Some(25), output: Some(15) });
        assert_eq!(used.words(), "Tokens: 25 in, 15 out.");
        assert_eq!(Used::default().words(), "The provider didn't report tokens.");
    }

    #[test]
    fn only_providers_with_a_key_count_toward_the_limit() {
        let desk = Desk::new();
        assert_eq!(helper_limit(&desk.store, NOW).unwrap(), None);
        desk.limit(Some(1_000), None);
        desk.ask(false, Some(5_000), Some(5_000));
        assert_eq!(helper_limit(&desk.store, NOW).unwrap(), None);
        desk.ask(true, Some(600), Some(400));
        assert!(helper_limit(&desk.store, NOW).unwrap().unwrap().contains("1,000 tokens"));
        assert_eq!(helper_limit(&desk.store, NOW + WEEK).unwrap(), None);
        desk.limit(Some(2_000), None);
        assert_eq!(helper_limit(&desk.store, NOW).unwrap(), None);
    }

    #[test]
    fn only_what_the_queue_started_counts_toward_its_hours() {
        let desk = Desk::new();
        desk.limit(None, Some(1));
        desk.run("mine");
        desk.open_for("mine", NOW, 90);
        assert_eq!(queue_limit(&desk.store, NOW).unwrap(), None);
        desk.queue();
        desk.run("queued");
        desk.open_for("queued", NOW, 59);
        assert_eq!(queue_limit(&desk.store, NOW).unwrap(), None);
        run_seen(&desk.store, "queued", NOW + HOUR).unwrap();
        assert!(queue_limit(&desk.store, NOW).unwrap().is_some());
        assert_eq!(desk.week().hour_words, "1 h of 1 h for the queue");
    }

    #[test]
    fn each_limit_is_told_once_a_week_at_80_and_at_100_percent() {
        let desk = Desk::new();
        desk.limit(Some(1_000), None);
        desk.ask(true, Some(799), Some(0));
        assert!(desk.tell(NOW).is_empty());
        desk.ask(true, Some(1), Some(0));
        assert_eq!(desk.tell(NOW), ["Planning helpers used 80% of this week's 1,000 tokens."]);
        assert!(desk.tell(NOW).is_empty());
        desk.ask(true, Some(200), Some(0));
        assert_eq!(desk.tell(NOW), [token_limit_reached(1_000)]);
        assert!(desk.tell(NOW).is_empty() && desk.tell(NOW + WEEK).is_empty());
        // A raised limit is another one.
        desk.limit(Some(1_200), None);
        assert_eq!(desk.tell(NOW).len(), 1);
    }

    #[test]
    fn limits_are_checked_and_can_be_taken_away() {
        let desk = Desk::new();
        for (tokens, hours) in [(Some(999), None), (Some(0), None), (None, Some(0)), (None, Some(1_001))] {
            assert!(desk.store.set_agent_usage_limits(UsageLimits { tokens, hours }).is_err());
        }
        desk.limit(Some(5_000), Some(10));
        assert_eq!(desk.week().token_words, "0 of 5,000 tokens for planning helpers");
        desk.limit(None, None);
        let week = desk.week();
        assert_eq!((week.limits, week.token_words, week.hour_words), Default::default());
    }

    #[test]
    fn usage_stays_on_this_computer() {
        let desk = Desk::new();
        let before = desk.store.changes_since(0, 1_000).unwrap().len();
        desk.run("a");
        desk.open_for("a", NOW, 3);
        desk.ask(true, Some(1), Some(1));
        desk.limit(Some(1_000), Some(1));
        assert_eq!(desk.store.changes_since(0, 1_000).unwrap().len(), before);
        let export = desk.store.export_json().unwrap();
        for word in ["agent_time", "ai_use", "OpenAI", "week_tokens"] {
            assert!(!export.contains(word), "{word}");
        }
    }

    #[test]
    fn a_week_is_named_by_any_of_its_days() {
        let desk = Desk::new();
        for day in ["2026-12-28", "2027-01-03"] {
            assert_eq!(desk.store.agent_usage(Some(day.into())).unwrap().week, "2026-12-28");
        }
        assert!(desk.store.agent_usage(Some("soon".into())).is_err());
    }
}
