use std::sync::Arc;

use super::*;
use crate::model::{Project, TaskItem, TaskStatus};
use crate::people::Profile;
use crate::store::IN_MEMORY;
use crate::transfer::ImportMode;

fn person(name: &str) -> Arc<ProjectStore> {
    let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
    store.set_actor("");
    if !name.is_empty() {
        store.set_profile(Profile { name: name.into(), ..Profile::default() }).unwrap();
    }
    store
}

fn add(store: &ProjectStore, project: &Project, title: &str) -> TaskItem {
    let lane = store.lanes(project.id.clone()).unwrap().into_iter().find(|one| one.status == TaskStatus::Todo);
    store.create_task(lane.unwrap().id, title.into(), false).unwrap()
}

fn get(to: &ProjectStore, from: &ProjectStore) {
    let lines = from.changes_for(0, 100_000, &to.device().unwrap(), "").unwrap();
    assert_eq!(to.apply_changes(&lines).unwrap().refusals, []);
}

fn say(store: &ProjectStore, task: &TaskItem, text: &str) -> Comment {
    store.add_comment(task.id.clone(), text.into()).unwrap()
}

fn texts(store: &ProjectStore, task: &TaskItem) -> Vec<String> {
    let comments = store.comments(task.id.clone()).unwrap();
    comments.into_iter().map(|one| format!("{}: {}", one.who, one.text)).collect()
}

fn told(store: &ProjectStore) -> Vec<String> {
    let entries = store.inbox().unwrap().entries.into_iter().filter(|one| one.unread);
    entries.map(|one| format!("{} {} {}", one.name, one.who, one.what)).collect()
}

/// Ama's and Ben's board with one task, up to date on both.
fn two() -> (Arc<ProjectStore>, Arc<ProjectStore>, Project, TaskItem) {
    let (ama, ben) = (person("Ama"), person("Ben"));
    let project = ama.create_project("Website".into()).unwrap();
    let task = add(&ama, &project, "First");
    get(&ben, &ama);
    add(&ben, &project, "Second");
    get(&ama, &ben);
    (ama, ben, project, task)
}

fn members(names: &[&str]) -> Vec<Member> {
    let one = |name: &&str| Member { id: format!("id-{name}").replace(' ', "-"), ..member(name) };
    names.iter().map(one).collect()
}

fn member(name: &str) -> Member {
    people::new_member("x".into(), "p", name).unwrap()
}

#[test]
fn mentions_are_kept_as_ids_and_read_as_names() {
    let people = members(&["Ben", "Ben Adu", "Zoë"]);
    for (text, stored) in [
        ("@Ben look", "<@id-Ben> look"),
        ("Ask @ben adu, or @BEN.", "Ask <@id-Ben-Adu>, or <@id-Ben>."),
        ("@Zoë's idea (@zoë)", "<@id-Zoë>'s idea (<@id-Zoë>)"),
        ("**@Ben**", "**<@id-Ben>**"),
        ("@Benjamin, ama@ben.com, @Nobody", "@Benjamin, ama@ben.com, @Nobody"),
        ("`@Ben` and ```\n@Ben\n``` @Ben", "`@Ben` and ```\n@Ben\n``` <@id-Ben>"),
        ("an odd ` and @Ben", "an odd ` and <@id-Ben>"),
        ("@Ben@Ben", "<@id-Ben>@Ben"),
    ] {
        assert_eq!(to_stored(text, &people, "").unwrap(), stored);
    }
    let shown = to_shown("<@id-Ben> `<@id-Ben>` <@id-gone> <@", &people);
    assert_eq!(shown, ("@Ben `<@id-Ben>` <@id-gone> <@".into(), vec!["@Ben".to_string()]));
    // The id of someone who joined a shared project.
    assert_eq!(mentioned("<@O8_ajie-NltPe2haU7vZA> <@no id>"), ["O8_ajie-NltPe2haU7vZA"]);
}

#[test]
fn two_people_of_one_name_have_to_be_told_apart() {
    let mut people = members(&["Ben", "ben"]);
    assert!(to_stored("@Ben", &people, "").unwrap_err().to_string().contains("Two people here"));
    // An edit still means who it meant.
    assert_eq!(to_stored("@Ben!", &people, "<@id-ben>").unwrap(), "<@id-ben>!");
    // Someone who left is only named by a comment that named them already.
    people.remove(1);
    people[0].state = people::MemberState::Removed;
    assert_eq!(to_stored("@Ben", &people, "").unwrap(), "@Ben");
    assert_eq!(to_stored("@Ben", &people, "<@id-Ben>").unwrap(), "<@id-Ben>");
}

#[test]
fn a_list_shows_a_comment_on_one_line_without_marks() {
    for (text, shown) in [
        (
            "The **small** one, @Ama. See `sizes.md`:\n\n- phone\n- [x] *big* tablet",
            "The small one, @Ama. See sizes.md: phone big tablet",
        ),
        ("## Plan\n> 2 * 3 in snake_case\n```rust\nlet a;\n```", "Plan 2 * 3 in snake_case let a;"),
        ("See [the **draft**](https://a.b/c) and ![shot](attachments/1.png) [x", "See the draft and shot [x"),
        ("", ""),
    ] {
        assert_eq!(short(text), shown);
    }
    let long = short(&"é ".repeat(200));
    assert_eq!((long.chars().count(), long.ends_with("é…")), (MAX_SHORT, true));
}

#[test]
fn typing_an_at_sign_suggests_people() {
    let mut people = members(&["Ama", "Ben", "Ben Adu"]);
    people[0].is_me = true;
    for (before, typed, names) in [
        ("Ask @", "@", vec!["Ben", "Ben Adu"]),
        ("Ask @bE", "@bE", vec!["Ben", "Ben Adu"]),
        ("Ask @ben a", "@ben a", vec!["Ben Adu"]),
        ("(@ad", "@ad", vec!["Ben Adu"]),
        ("@am", "", vec![]),
        ("@Ben look", "", vec![]),
        ("ben@be", "", vec![]),
        ("@ be", "", vec![]),
        ("Ask", "", vec![]),
    ] {
        let found = choices(before, people.clone());
        let shown: Vec<&str> = found.people.iter().map(|one| one.name.as_str()).collect();
        assert_eq!((found.typed.as_str(), shown), (typed, names), "{before}");
    }
}

#[test]
fn a_comment_is_written_edited_and_deleted_by_its_author() {
    let (ama, ben, web, task) = two();
    let first = say(&ama, &task, "  Is this right, @ben?  ");
    assert_eq!((first.who.as_str(), first.text.as_str(), first.is_mine), ("Ama", "Is this right, @Ben?", true));
    ama.set_actor("claude");
    assert_eq!(say(&ama, &task, "Yes").who, "Claude for Ama");
    get(&ben, &ama);
    assert_eq!(texts(&ben, &task), ["Ama: Is this right, @Ben?", "Claude for Ama: Yes"]);
    assert!(!ben.comments(task.id.clone()).unwrap()[0].is_mine);
    let refused = ben.edit_comment(first.id.clone(), "No".into()).unwrap_err().to_string();
    assert!(refused.contains("from Ama"), "{refused}");
    assert!(ben.delete_comment(first.id.clone()).is_err());

    // A new name is in every mention.
    ben.set_profile(Profile { name: "Benedict".into(), ..Profile::default() }).unwrap();
    get(&ama, &ben);
    assert_eq!(ama.comments(task.id.clone()).unwrap()[0].mentions, ["@Benedict"]);
    assert_eq!(ama.edit_comment(first.id.clone(), "Is this right, @Benedict?".into()).unwrap().edited_at, None);
    assert!(ama.edit_comment(first.id.clone(), "Right.".into()).unwrap().edited_at.is_some());
    ama.delete_comment(ama.comments(task.id.clone()).unwrap()[1].id.clone()).unwrap();
    get(&ben, &ama);
    assert_eq!(texts(&ben, &task), ["Ama: Right."]);

    assert!(ama.add_comment(task.id.clone(), "  ".into()).is_err());
    assert!(ama.add_comment(task.id.clone(), "x".repeat(MAX_TEXT + 1)).is_err());
    assert!(ama.add_comment("nothing".into(), "Hi".into()).is_err());
    ama.delete_project(web.id).unwrap();
    assert!(rows(&ama.connection(), None).unwrap().is_empty());
}

#[test]
fn a_board_of_ones_own_needs_no_name() {
    let store = person("");
    let project = store.create_project("Mine".into()).unwrap();
    let task = add(&store, &project, "One");
    let note = say(&store, &task, "Remember this");
    assert_eq!((note.who.as_str(), note.is_mine), ("Someone", true));
    store.edit_comment(note.id.clone(), "Remember that".into()).unwrap();
    store.set_profile(Profile { name: "Ama".into(), ..Profile::default() }).unwrap();
    store.delete_comment(note.id).unwrap();
    assert_eq!(store.inbox().unwrap().entries, []);
}

#[test]
fn a_deleted_comment_comes_back_from_history() {
    let (ama, ben, web, task) = two();
    let comment = say(&ama, &task, "Keep me");
    ama.delete_comment(comment.id.clone()).unwrap();
    get(&ben, &ama);
    let seq: i64 = ama
        .connection()
        .query_row("SELECT seq FROM entity_change WHERE entity = 'comment' AND project_id = ?1", [&web.id], |row| {
            row.get(0)
        })
        .unwrap();
    ama.restore_change(format!("e{seq}")).unwrap();
    assert!(!was_deleted(&ama.connection(), &comment.id).unwrap());
    get(&ben, &ama);
    for store in [&ama, &ben] {
        assert_eq!(texts(store, &task), ["Ama: Keep me"]);
    }
}

#[test]
fn the_inbox_has_what_is_for_the_person_here() {
    let (ama, ben, web, task) = two();
    let ama_id = ben.members(Some(web.id.clone())).unwrap().into_iter().find(|one| !one.is_me).unwrap().id;
    // Nobody's task, and no one is named: only on the task.
    say(&ben, &task, "Hm");
    get(&ama, &ben);
    assert_eq!(told(&ama), [""; 0]);
    // Named in an edit, assigned, and answered.
    let mention = say(&ben, &task, "Look");
    get(&ama, &ben);
    ben.edit_comment(mention.id.clone(), "Look, @Ama".into()).unwrap();
    get(&ama, &ben);
    assert_eq!(told(&ama), ["WEB-1 Ben mentioned you"]);
    ben.set_assignee(task.id.clone(), Some(ama_id)).unwrap();
    ben.set_actor("claude");
    say(&ben, &task, "I'm on it");
    ben.set_actor("");
    get(&ama, &ben);
    let mut now = told(&ama);
    now.sort();
    assert_eq!(
        now,
        [
            "WEB-1 Ben assigned this to you",
            "WEB-1 Ben commented on your task",
            "WEB-1 Ben mentioned you",
            "WEB-1 Claude for Ben commented on your task",
        ]
    );
    let answered = add(&ama, &web, "Third");
    say(&ama, &answered, "What do you think?");
    get(&ben, &ama);
    say(&ben, &answered, "Good");
    get(&ama, &ben);
    assert_eq!(told(&ama)[0], "WEB-3 Ben answered");
    // What is hers isn't news to her, nor to Ben, who wasn't meant.
    assert_eq!(told(&ben), [""; 0]);

    // One at a time, by opening the task, or all.
    let entry = ama.inbox().unwrap().entries[0].clone();
    ama.see_inbox_entry(entry.id).unwrap();
    assert_eq!((told(&ama).len(), ama.inbox().unwrap().entries.len()), (4, 5));
    ama.see_task(task.id.clone()).unwrap();
    assert_eq!(ama.inbox().unwrap().unread, 0);
    say(&ben, &task, "One more");
    get(&ama, &ben);
    let through = ama.inbox().unwrap().through;
    say(&ben, &task, "And another");
    get(&ama, &ben);
    ama.see_inbox(through).unwrap();
    assert_eq!(told(&ama).len(), 1);
    // Gone with the comment, the assignment, or the task.
    ama.archive_task(task.id.clone()).unwrap();
    assert_eq!(told(&ama), [""; 0]);
}

#[test]
fn an_answer_stands_below_what_it_answers() {
    let (ama, ben, _, task) = two();
    // Written in one go, and after someone whose clock is ahead.
    let words: Vec<String> = (0..20).map(|n| n.to_string()).collect();
    for word in &words {
        say(&ama, &task, word);
    }
    ama.connection().execute("UPDATE comment SET created_at = created_at + 60000 WHERE text = '19'", []).unwrap();
    say(&ama, &task, "last");
    get(&ben, &ama);
    let shown: Vec<_> = ama.comments(task.id.clone()).unwrap().into_iter().map(|one| one.text).collect();
    assert_eq!((&shown[..20], shown[20].as_str()), (&words[..], "last"));
    assert_eq!(ben.comments(task.id.clone()).unwrap().last().unwrap().text, "last");
}

#[test]
fn a_notification_tells_everything_once() {
    let (ama, ben, _, task) = two();
    say(&ben, &task, "@Ama one");
    say(&ben, &task, "@Ama two");
    get(&ama, &ben);
    assert_eq!(ama.inbox_to_tell().unwrap().len(), 2);
    assert_eq!(ama.inbox_to_tell().unwrap(), []);
    say(&ben, &task, "@Ama three");
    get(&ama, &ben);
    let through = ama.inbox().unwrap().through;
    ama.see_inbox(through).unwrap();
    assert_eq!(ama.inbox_to_tell().unwrap(), []);
}

#[test]
fn comments_are_news_and_activity() {
    let (ama, ben, web, task) = two();
    ama.news(web.id.clone()).unwrap();
    say(&ben, &task, "One");
    let gone = say(&ben, &task, "Two");
    ben.delete_comment(gone.id).unwrap();
    get(&ama, &ben);
    let news = ama.news(web.id.clone()).unwrap();
    assert_eq!((news.summary.as_str(), news.entries[0].what.as_str()), ("Ben changed 1 task.", "commented"));
    assert_eq!(ama.activity(web.id.clone(), None, None, 50).unwrap().entries[0].what, "commented");
    ama.see_task(task.id).unwrap();
    assert_eq!(ama.news(web.id).unwrap().entries, []);
}

#[test]
fn comments_are_in_the_export_and_what_was_read_is_not() {
    let (ama, ben, web, task) = two();
    say(&ben, &task, "@Ama hello");
    get(&ama, &ben);
    let file = ama.export_json().unwrap();
    assert!(file.contains("\"version\": 17") || file.contains("\"version\":17"));
    let other = person("Ama");
    other.import_json(file, ImportMode::Replace).unwrap();
    assert_eq!(texts(&other, &task), ["Ben: @Ama hello"]);
    // Brought in here, not sent by someone.
    assert_eq!(other.inbox().unwrap().entries, []);
    assert!(ama.export_project_json(web.id).unwrap().contains("hello"));
    ama.import_json(person("Ama").export_json().unwrap(), ImportMode::Replace).unwrap();
    assert!(rows(&ama.connection(), None).unwrap().is_empty());
}

#[test]
fn an_older_board_starts_with_an_empty_inbox() {
    let (ama, ben, _, task) = two();
    ben.assign_to_me(task.id.clone()).unwrap();
    get(&ama, &ben);
    let connection = ama.connection();
    connection
        .execute_batch(
            "DROP TABLE inbox; DROP TABLE inbox_read; DROP TABLE comment;
             DROP INDEX change_feed_by_comment; DROP INDEX change_feed_for_inbox;",
        )
        .unwrap();
    create_tables(&connection).unwrap();
    let since: i64 = connection.query_row("SELECT since FROM inbox", [], |row| row.get(0)).unwrap();
    assert_eq!((since, since > 0), (feed::latest(&connection).unwrap(), true));
}
