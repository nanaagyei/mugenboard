# Working with Mugen tasks

Mugen is a local project manager. You can read and change its work items with the `mugen`
command, or with its MCP server (`mugen mcp`). Both use the same rules as the app, every change
shows in the app within a second, and each edit is kept in the task's History.

## Names

- Projects have a key: `WEB`. Use it wherever a project is asked for (the name works too).
- Tasks have an id: `WEB-12` (project key, dash, number). Ids never change.
- Status is a lane. Use the lane name ("In Progress", "Review") or a status word:
  `backlog`, `todo`, `doing`, `done`. A project may have several lanes of one status.
- Labels and modules are named per project. Unknown names are refused with the list of real ones;
  run `mugen projects` to see them, or create them with `label-add` / `module-add` (`create_label` / `create_module`).
- People are named per project too. `me` stands for the user, once they set their name
  (`mugen me --name "Ama"`, or Settings); don't set or change it for them.
- Priority: `none`, `low`, `medium`, `high`, `urgent`. Type: `task`, `bug`, `feature`, `improvement`.
- Due dates are `YYYY-MM-DD`.

Use `--repeat daily`, `weekdays`, `weekly` (the due weekday), `weekly:mon,thu`, `monthly`, or
`after:3` (three days after completion). In MCP use `repeat` and clear with `no_repeat: true`.
The starting day is the due date or today. Finishing creates one future To Do task, skipping missed
dates. The new task takes the rule, title, type, notes with checkboxes reset, labels, module,
priority and assignee. Monthly keeps the original day through shorter months. Use the next task
instead of reopening an earlier one. `next` and the agent queue wait for a repeating task's due date.

## Command

The command is `mugen`; `openboard`, its first name, runs the same thing. Every command prints JSON. Errors go to stderr with exit code 1 and say what to fix.

```
mugen projects                                  projects, keys, lanes, labels, modules
mugen dependencies WEB                         Mermaid text and the longest open blocking chain
mugen repository WEB /absolute/path/to/repo     link local working tree (empty path unlinks)
mugen tasks WEB [--status doing] [--label Bug] [--module Launch] [--blocked] [--parent WEB-1] [--all] [--archived]
              [--assignee me] [--agent claude] [--session working]
                                                    open work items in board order (--blocked shows only blocked items,
                                                    --parent filters subtasks, --all adds done, --archived lists the archived ones instead,
                                                    --assignee takes a name, me, or none)
mugen tasks [WEB] --view "My bugs"              what a saved view shows now (without a project: one of all
                                                    projects); it goes alone, without other filters
mugen views [WEB]                               the user's saved views: a filter with a name, in the sidebar
mugen view-add WEB|--all "My bugs" [--label Bug] [--module Launch] [--priority high] [--type bug]
              [--status doing] [--due late,today,week,none] [--assignee me] [--blocked] [--words "header"]
              [--list]                          save one, for a project or for all of them (then without
                                                    labels, modules, and people other than me); stays here
mugen view-remove WEB|--all "My bugs"           delete it; the items stay
mugen next [WEB] [--label Bug] [--module Launch] [--assignee me]
                                                    top open To Do item by priority, due date, and position
                                                    (skips items blocked by an unfinished one)
mugen show WEB-12                               one item with notes, links, attachments, and change history (each entry includes `actor`,
                                                    and `person` when it's known)
mugen show WEB-12 --brief                       current fields, direct links, attachments, last 600 characters of notes; no history
mugen search "header bug" [--limit 20]          search every project
mugen quick "Fix header #WEB !high tomorrow *Bug"
                                                    create in To Do and show what was read. Use #KEY
                                                    when several projects exist. Dates are today, tomorrow,
                                                    the next weekday (fri or friday), or YYYY-MM-DD.
                                                    Repeat *labels. Unknown pieces and earlier projects,
                                                    priorities and dates stay in the title.
mugen add WEB "Title" [--notes …] [--status todo] [--priority high] [--type bug]
              [--commit-id abc1234] [--repeat RULE]
              [--due 2026-12-01] [--label Bug] [--label Design] [--module Launch]
              [--assignee Ben] [--parent WEB-1] [--top]
mugen label-add WEB "Perf" [--color orange]     create a label in a project
mugen module-add WEB "Checkout" [--description …] create a module in a project
mugen label-edit WEB Bug [--name …] [--color …] rename or recolor a label
mugen module-edit WEB Launch [--name …] [--description …]
mugen people WEB                                who is in a project, and who was
mugen person-add WEB "Ben" [--color teal] [--icon 🌍]
                                                    add someone, so items can be assigned to them
mugen person-edit WEB Ben [--name …] [--color …] [--icon …] [--me] [--back]
                                                    --me: this is the user; --back: undo a removal
mugen person-remove WEB Ben                     their name stays in History and on what they
                                                    finished; their open items become unassigned
mugen me [--name "Ama"] [--color teal] [--icon 🌍]
                                                    the name the user's changes carry; for the user to set
mugen project-add "Mobile App" [--key APP] [--icon …] [--color teal]
mugen project-edit WEB [--name …] [--key …] [--icon …] [--color …] [--notes …]
mugen lane-add WEB Review --status doing [--index N]
                                                    a board lane (todo, doing, done); N counts from
                                                    0 after the backlog
mugen lane-edit WEB Review [--name …] [--status …] [--index N]
                                                    tasks in it follow a new status
mugen edit WEB-12 [--title …] [--notes …] [--append-notes …] [--status doing]
              [--priority …] [--type …] [--due 2026-12-01 | --no-due]
              [--commit-id abc1234 | --no-commit-id] [--repeat RULE | --no-repeat]
              [--label …]… [--add-label …] [--remove-label …] [--module … | --no-module]
              [--assignee Ben | --no-assignee]
              [--parent WEB-1 | --no-parent]
              [--agent-session blocked | working --agent claude --claim KEY]
mugen claim WEB-12 --agent claude [--force]     take it before you start: moves it to In Progress;
                                                    prints the claim KEY, yours alone
mugen release WEB-12 [--agent claude --claim KEY]
                                                    hand it back unfinished, for another agent
mugen move WEB-12 "In Progress"                 same as edit --status
mugen start WEB-12 [--branch NAME] [--offline]  make a branch in a folder of its own beside the linked
                                                    repository and move the item to In Progress; prints
                                                    the folder (again: the same one). --offline doesn't
                                                    fetch first
mugen remove-folder WEB-12 [--yes]              remove that folder and keep the branch; refused with
                                                    uncommitted or unpushed work in it
mugen done WEB-12                               move to the Done lane
mugen time WEB-12                               list logged time entries and total
mugen time-log WEB-12 30m [--note …]            log time spent (30m, 1h30m, 90s)
mugen time-start WEB-12 [--note …]              start a timer; one runs at a time, so another one stops
                                                    first (done and archive stop it too)
mugen time-stop WEB-12                          stop the running timer and log its time
mugen time-delete WEB-12 <entry-id>             delete a time entry by its id from `time`
mugen archive WEB-12                            hide it from the board; kept, with its history
mugen restore WEB-12                            bring an archived item back to its lane
mugen history WEB-12 [--actor codex]            the item's History; each entry has a `change` id
mugen history WEB [--actor codex]               History of the project, its lanes, labels, modules
mugen restore-change t12                        set back the value that History entry set, as a
                                                    new edit (brings back an item deleted elsewhere)
mugen link WEB-12 blocks WEB-15                 link items (`blocks`, `relates`) or add `evidence` (<url-or-path>)
mugen unlink WEB-12 <link-id>                   remove a link by its id from `show`
mugen attach WEB-12 /path/to/file [--name …]    copy a local file (up to 100 MB) onto an item
mugen attachments WEB-12                        list an item's attachments with `path` and `exists`
mugen detach WEB-12 <attachment-id>             remove an attachment by its id from `show` or `attachments`
mugen connect WEB-12 github "o/r#24" [--url …]  for connectors (command only): tie an item to one
                                                    outside item per connector (again moves it)
mugen connections [WEB-12] [--connector github] [--outside-id "o/r#24"]
                                                    outside links; with --outside-id, the item it's tied to
mugen connect-state WEB-12 github '{"title":"…"}'
                                                    what both sides last agreed on ('' clears)
mugen disconnect WEB-12 github                  untie it; nothing changes over there
mugen delete WEB-12 --yes                       delete for good (no undo); prefer archive
mugen export [FILE] [--project WEB]             all data, or one project, as an export file
                                                    (printed when there is no FILE)
mugen import FILE [--replace --yes]             add an export file's items (same ids are
                                                    overwritten); --replace deletes everything first;
                                                    attached files come back from `attachments/`
                                                    beside FILE or from the app's backups
mugen import-file WEB export.csv                import Jira CSV, Linear CSV, or GitHub gh JSON offline
mugen changes [--since SEQ] [--follow] [--skip-device ID] [--connector NAME]
                                                    every change after SEQ, one JSON line each
                                                    (--follow keeps printing new ones; leave out
                                                    what device ID made), for sync and connectors;
                                                    --connector starts at its saved position and
                                                    leaves out its own writes (OPENBOARD_ACTOR=NAME)
mugen changes --brief [--since SEQ] [--project WEB] [--actor codex] [--not-actor claude] [--limit 50]
                                                    what people see change on work items, by id and name;
                                                    pass its `latest` as --since next time
mugen news [WEB] [--seen]                       what other people changed since the user last looked, summed
                                                    up; --seen marks it as read, for the user to say
mugen comments WEB-12                           what people and agents wrote below an item, oldest first
mugen comment WEB-12 "Which one, @Ben?"         write a comment (Markdown); @Name mentions someone in the
                                                    project, who finds it in their Inbox
mugen comment-edit WEB-12 COMMENT_ID "TEXT"     change a comment of yours or the user's; only theirs
mugen comment-remove WEB-12 COMMENT_ID          delete it, for everyone
mugen inbox [--all] [--seen]                    what others did that is for the user: mentions, comments on
                                                    their items and answers, items assigned to them (--all
                                                    adds what was read); --seen marks it as read, for the
                                                    user to say
mugen reminders [--at 08:30 | --off]            the user's notification each morning with what's due and late
mugen remind WEB-12 [--at 14:00 [--day-before] | --off]
                                                    a time to remind the user of one item, on its due date or the
                                                    day before. Both stay on this computer and show while the app
                                                    is open; for the user to say
mugen connector-state github [--position SEQ] [--set KEY=VALUE]… [--unset KEY]… [--clear]
                                                    what a connector keeps on this device: its place
                                                    in the feed and small values (not synced or
                                                    exported); in a batch it saves with the writes
mugen apply < CHANGES                           apply change lines from another device: per
                                                    field the newest edit wins, older ones are kept
                                                    in History
mugen discard-changes --after SEQ               take back this device's own changes after SEQ
                                                    that were never sent (for sync connectors)
mugen batch < CALLS                             many calls, one transaction: JSON lines like
                                                    {"tool": "update_task", "args": {"id": "WEB-12", …}};
                                                    "$1.id" is call 1's answer's id; the first failure
                                                    saves nothing (no delete, detach, export, or import)
mugen connector list | show ID                  installed connectors, their settings and last run
mugen connector add FOLDER [--yes]              shows what it asks for; --yes adds it (an update
                                                    keeps its settings and secrets)
mugen connector set ID KEY [VALUE] [--project P] [--unset]
                                                    a setting; a secret is read from stdin
mugen connector enable|disable ID [--project P] turn it, or its work for a project, on or off
mugen connector every ID 10m|"0 9 * * 1-5"|default
                                                    run a scheduled connector less often, or at the
                                                    times of a cron line (local time)
mugen connector run ID [--check | --options NAME | --action ID [--input PATH]]
mugen connector log ID | remove ID --yes
mugen connector reset ID --yes                  back to just added: settings, secrets, schedule,
                                                    and what it keeps (`connector-state`) go; it's off
mugen connector serve                           run turned-on connectors by their mode until stopped
                                                    (when the app isn't open; one of the two at a time)
mugen github login [--gh]                       connect GitHub: prints a code to enter on github.com and
                                                    waits (--gh uses the `gh` command's sign-in instead);
                                                    for the user to run, not an agent
mugen github status | logout                    who is connected; forget the sign-in on this computer
mugen github repos                              the repositories the sign-in can reach
mugen github link WEB [owner/name]              link a project to its repository on GitHub, on this
                                                    computer (without a name, shows it); `unlink WEB`
                                                    undoes it and keeps the tasks
mugen github import WEB [--label bug]… [--yes]  bring its open issues in as To Do items, each tied to
                                                    its issue; shows them first, --yes imports; an
                                                    issue that has an item is skipped
mugen github sync [WEB] [--follow]              make linked items and their issues the same: title,
                                                    notes, labels, open or closed (Done). The newest
                                                    edit wins and the other stays in History. An
                                                    item whose branch was merged moves to Done;
                                                    --follow goes on, once a minute
mugen github create WEB-12                      make a GitHub issue of an item (only this sends a
                                                    new item to GitHub); ask the user first
mugen share status [WEB]                        shared projects on this computer: up to date or not, how
                                                    many changes wait to be sent, and why
mugen share sync [WEB] [--follow]               send and get the changes of shared projects; --follow goes
                                                    on: soon after an edit, else about once a minute
mugen share people WEB | requests WEB           who a project is shared with; who asks to join, with codes
mugen share start WEB ADDRESS                   share a project through a private, empty Git repository, with
                                                    your own Git sign-in. This one and the ones below are for
                                                    the user to run, not an agent
mugen share start WEB --relay ADDRESS           the same through a relay (a small server someone runs, https://…);
                                                    asks for its password for new projects
mugen share invite WEB [--person Ben]           a link for one person; with a repository, they need access to
                                                    that too
mugen share join LINK                           ask to join; prints a code to tell whoever invited you
mugen share let-in WEB CODE [--as Ben]          let in the one with this code, as someone in the project
mugen share remove WEB Ben | leave WEB          take someone out | leave, and keep a copy of your own
mugen updates [--on | --off | --check]          whether a newer Mugen is out, as last seen. --on lets the app ask
                                                    GitHub once a day, --check asks now; both are for the user to say
mugen provider list | use ID | remove ID        local planning providers (for the user only)
mugen provider test NAME | add NAME MODEL       pipe a key or blank line on stdin. Test lists models,
                                                    add verifies and selects one. NAME is Anthropic, OpenAI,
                                                    Google, OpenRouter or an OpenAI-compatible API base URL.
                                                    HTTP is unencrypted, for localhost and private IPs only.
mugen plan WEB break WEB-12 | draft "LINE" | tidy | week | ask "QUESTION"
                                                    suggestions from the chosen provider, printed and never
                                                    added. Says what is sent and to whom, and waits for "yes".
                                                    For the user to run, not an agent; not for shared projects
mugen agents [--again]                          the AI tools on this computer: installed, missing, or not
                                                    working, with versions, and which one each project
                                                    uses (--again looks everywhere afresh)
mugen agents default claude|none [--project WEB]
                                                    the agent to use, for all projects or one
mugen agents add NAME PROGRAM [--title TEXT] [--open WORD]… [--headless WORD]… [--resume WORD]…
             [--version-flag WORD]…             your own command, one word per option; {brief} and
                                                    {session} mark where those go; `remove NAME`.
                                                    For the user to run, not an agent
mugen agents start WEB-12 [--agent claude] [--branch NAME] [--offline]
                                                    make the item's branch and folder and start an agent
                                                    there with a brief, in this terminal. For the user to
                                                    run, not an agent; `agents brief WEB-12` prints it
mugen agents runs [WEB-12]                      agents started on this computer: state, last note, branch,
                                                    folder; those that wait for the person first
mugen agents stop WEB-12 | resume WEB-12        end the item's agent and hand the item back, or go on with
                                                    the same session. For the user to run, not an agent
mugen agents queue                               items lined up for agents: state, why one waits, and
                                                    warnings about their branches
mugen agents queue add WEB-12 WEB-15… [--agent claude] | add WEB --module Launch
                                                    line items up; `go` starts them in turn, `pause` starts no
                                                    more, `stop` ends all at work; `remove WEB-12`,
                                                    `move WEB-12 1`, `limits [--at-once 2] [--minutes 45]
                                                    [--tries 1]`. For the user to run, not an agent
mugen agents serve                               work on the queue until stopped (when the app isn't open;
                                                    one of the two at a time)
mugen agents finish WEB-12 --agent claude --claim KEY [--summary TEXT]
                                                    for an agent that is finished: hands the item back and
                                                    leaves it for the person to review (not Done)
mugen agents review WEB-12                      what a finished agent did: summary, changed files, checks,
                                                    and what others changed in the item meanwhile
mugen agents checks WEB [LINES]                 commands that check an agent's work, one per line; stay here.
                                                    For the user to set, not an agent
mugen agents check WEB-12                       run them now in the item's folder
mugen agents accept WEB-12 [--commit MESSAGE]   the review is good: moves the item to Done, after committing
                                                    what isn't yet; the branch stays for the user to push
mugen agents ask WEB-12 "COMMENT"               send the comment back to the same session
mugen agents discard WEB-12 --yes               remove its folder and what isn't committed; keeps the branch.
                                                    `check` to `discard` are for the user to run, not an agent
mugen agents brief-lines WEB [TEXT]             the user's own lines at the end of every brief; stay here
mugen agents terminal [COMMAND]                 the terminal the app opens for an agent ('' for the usual)
mugen mcp                                       run as an MCP server on stdin and stdout
```

A connector is a folder with `connector.json` and a program, kept beside the store (`Connectors/`).
When it runs, it gets `OPENBOARD` (this command), `OPENBOARD_STORE`, `OPENBOARD_CONNECTOR`, and
`OPENBOARD_ACTOR` set to its id, its settings as JSON on stdin, and may only make the calls its
permissions allow (`read`, `write-tasks`, `links`, `create`, `delete`, `apply`).

Notes are Markdown (headings, lists, `- [ ]` checklists, quotes, code, bold, italic, links); the app shows them formatted.
The Mac and Linux apps also draw tables, ```` ```mermaid ```` blocks with a `flowchart` or a `sequenceDiagram` (other kinds
show as text), and images on a line of their own, `![name](attachments/STORAGE_KEY)`, with the `storage_key` that `attach` prints.
Use them where they explain something better than words. An agent's finish summary is shown the same way.

In a shared project, parents (`--parent`) and logged time stay on this computer: the others don't see them.

Attachments are local copies (up to 100 MB) stored in `attachments/` beside the database; `attachments` and `show` include each file's `path` and `exists` flag, and `detach` / `remove_attachment` refuse ids from another item. In a shared project everyone gets the files, up to 10 MB each, and `detach` removes one for everyone; `note` says when one is still on its way or isn't shared. Attach there only what the user would want the others to have: it can't be taken back from the repository.

Link each project to a local Git working tree in Project Settings or with `mugen repository`. Commit IDs resolve to a full commit hash and Git's exact committer timestamp (ISO 8601 with timezone). The timestamp is read-only; only its visibility changes. The UI shows seven characters and copies the full hash; agent output and exports retain the full hash. `--no-commit-id` unlinks the commit and clears its derived timestamp. Repository paths are machine-local and excluded from exports. Existing resolved commits remain readable when the repository is offline.

`--label` repeats; on `edit` it replaces all labels, while `--add-label` and `--remove-label`
change some. `--append-notes` adds a paragraph to the notes; prefer it to rewriting `--notes`.
Each change records an `actor` in History: set `OPENBOARD_ACTOR` on the CLI (defaults to `"cli"`),
while MCP records the client's `clientInfo.name` and app edits record `""`. Once the user has set
their name, each change also keeps the `person` it was made by or for: "Claude for Ama" in the apps.

## MCP

Add it to Claude Code with `claude mcp add mugen -- mugen mcp`. Tools: `set_project_repository`, `list_projects`, `dependencies`,
`list_tasks`, `next_task`, `get_task`, `search_tasks`, `quick_add` (one `line`), `create_task`, `create_tasks`, `create_label`, `create_module`,
`update_task`, `claim_task`, `release_task`, `log_time`, `start_timer`, `stop_timer`, `list_time`, `archive_task`, `restore_task`, `link_task`, `unlink_task`,
`list_comments`, `add_comment`, `edit_comment`, `remove_comment`, `list_attachments`, `add_attachment`, `remove_attachment`, `get_history`, `list_changes`, `restore_change`. `list_tasks` takes a saved `view` by name (`list_projects` has the names), alone and with or without a project.
They take the same fields as the command, in snake_case (`append_notes`,
`add_labels`, `include_done`, `archived`, `agent_session`, `blocked`). There is no delete tool: archive instead, which
the user can undo in the app. Export, import, connector links (`connect` and the rest), and creating or editing
projects, lanes, and people (and editing labels and modules) are on the command only;
`get_task` shows an item's `outside_links`. Use `brief: true` for a handoff without history.
When `notes_truncated` or `comments_truncated` is true, read the full item for earlier instructions. Brief links include
only `relation` and `target`. Follow `blocked_by` links as needed and use the full item for link IDs.

## Claiming work

When more than one agent works on a board, claim an item before you start, so no other agent takes
it. `claim_task` with your agent name (`claude`, `codex`; letters, digits, `.`, `-`, `_`) moves the
item to In Progress and marks it `working` for you; the board shows who holds it. The answer has a
`claim` key, given only to you: keep it for as long as you hold the item, and never use a key you
didn't get from your own claim. Another session with the same agent name has its own key, so it
can't take or change your claim. If another agent or session holds the item, the claim is refused:
pick another item. Set `agent_session` to `blocked` (with your `agent` and `claim`) when you're stuck
and keep the item; claiming it again with your `claim`, or setting `working`, goes on. When you
finish, move it to `done`, which ends the claim; to stop without finishing, `release_task` it with
your `agent` and `claim`. `force` takes over an item another agent or session left behind (a lost
key included); use it only when the user asks. To see what you hold, list your items with `agent`
and `session`.

## Good habits

- Read before you write: `show` the task, or `tasks` the lane, so you don't duplicate work.
- Keep titles short and put detail in notes. Add what you did with `append_notes`.
- Comments are for people to talk: ask or answer there (`add_comment`), and read them before you start. They are signed
  as you for the user, so write only what the user would want others to read.
- Claim a task (or move it to `doing`) when you start it and move it to `done` when it's finished.
- Finishing or archiving an item leaves its subtasks as they are. The answer's `open_subtasks` lists those still
  open: tell the user, and don't close them unless they ask.
- The data is the user's own. To get rid of a duplicate or dropped item, archive it; delete only
  when the user asks.

## Where the data is

`~/Library/Application Support/Mugen/Mugen.sqlite` on a Mac, `~/.local/share/Mugen/Mugen.sqlite`
on Linux, and `%APPDATA%\Mugen\Mugen.sqlite` on Windows. Pass `--store <path>` or set
`OPENBOARD_STORE` to use another file, for example a copy in `/tmp` for trying things out.

<!-- The app's built-in guide (`mugen help`, the MCP server's instructions) ends above this line. -->

# Working on Mugen's code

For agents and people changing Mugen itself. Mugen is a local project manager for one person.
The macOS, Windows, and Linux apps share a Rust core and SQLite file format.

Mugen is a fork of OpenBoard. People see the name Mugen, and the app ids, data folder, and download
names use it. Names inside the code stay OpenBoard's (`mac/Sources/OpenBoard/`, `OpenBoardCore`,
`openboard_core`, `OPENBOARD_*`, the `openboard` executable that Cargo builds, a connector's `.openboard/`), so upstream
changes keep merging: don't rename them, and give new text people read the name Mugen.

## Layout

- `core/` Rust crate `openboard-core`: models, rules, SQLite (`rusqlite`, bundled), JSON export and import. All logic and validation live here.
  - `src/store.rs` the `ProjectStore` object exported to Swift; task edits record a `TaskChange` each (the task's history). `src/db.rs` schema migrations and queries. `src/transfer.rs` export and import. `src/search.rs` the ⌘K search: every word must match somewhere (title, notes, id, labels, module, cycle, project), ranked, any script.
  - `src/ai/` handles providers for planning helpers. One system password item per key, no file fallback. Only the settings screens and user command manage providers. Test on loopback only.
  - `src/planning/` the five planning helpers. `Request::build` is the only place that decides what is sent, and it refuses shared and archived projects. The answer is checked like any other input and stays in memory as a preview; `add_plan` takes that preview once, in one transaction with the actor `planning`, and `undo_plan` archives what it added unless something changed since. Only Break it down and Draft get a token to add with; the other three can't write. No MCP tool and no connector may call any of it. The apps show it with ⌘7 (Ctrl 7); `windows/tests/planning/server.py` is the pretend provider of the UI tests.
  - `src/people.rs` who is in a project, who a task is assigned to, and who made a change. A person sets a name once (`profile`, this device only) and is a member of each project under a random id of its own; they join with their first change there (`author`, called where the feed and History are written) or when they set the name. Members and assignees are change lines of their own kinds, never fields of a task, so an older version refuses just those. `change_member` says who made a row of the feed or of History; names are looked up when shown (`TaskChange.who`). A removed person keeps their row. Lines of a kind this version doesn't know wait in `waiting_line` and are applied after an update.
  - `src/news.rs` what others changed since the person here last looked (`news`, by task and person: only what is still so, and never their own), and a project's activity by day. Both come from the change feed, in words made here so the apps show the same. How far someone looked is theirs alone: `news_seen` and `news_seen_task` never go into the feed or an export. The first look at a project sets the mark, so a board that was just joined has no news.
  - `src/comments.rs` comments on tasks, mentions, and the Inbox. A comment is a row and a kind of change of its own (`comment`), and only its author changes it, on every way in (`check_mine` here, `judge_comment` in `share/scope.rs`). A mention is stored as `<@member id>` and people only ever see `@Ben` (`to_stored`, `to_shown`; not inside code), so the apps insert a name and never an id. It belongs to the project it was written in and stays home when its task moves to another. The Inbox is worked out from the feed; `inbox` and `inbox_read` (what was read and told) are for this device only, never in the feed or an export. `inbox_to_tell` answers each entry once, for a notification.
  - `src/views.rs` filters and saved views. What a `TaskFilter` lets through is decided here only (`filter_tasks` answers the ids), so the apps never match items themselves and `mugen tasks --view` shows what a board does. A view belongs to a project, or to all of them (then without labels, modules, and people other than "me", which no two projects share). One whose label, module, or person is gone is `is_partial` and matches nothing in its place, never everything; the apps say so, and don't take a deleted label out of the filter while such a view is open. A deleted project's views are hidden, not deleted, so a restored backup has them again. For this device only: never in the feed or an export.
  - `src/canvas.rs` handles visible cards and lines, drag, pan, zoom and keyboard movement. `src/dependencies.rs` arranges a project with the flowchart layers, highlights the longest open chain and copies Mermaid. Dependencies opens with Ctrl 6 (⌘6 on Mac). Drag a dot to link or use Links to start, select the target with the arrows and choose Connect. Shift plus arrows moves a card. Tidy Up clears saved positions.
  - `src/repeat.rs` computes the next date and saves the new task with the move. Repeat settings live in `task_repeat`. Only the device finishing a task creates the next one. The first values use low field clocks so late copies cannot undo edits.
  - `src/reminders.rs` the notification each morning with what is due and late, and a time of its own for a single task. It counts in local days and minutes (`local_minutes` in `connector/schedule.rs`) and takes the time as an argument, so its tests set the clock. `reminders_to_tell` answers each once, whichever window asks, and marks what came too late to be of use, so nothing piles up. In a shared project the morning is only about items assigned to the person here, or to nobody and made by them. Its tables are for this device only: never in the feed or an export.
  - `src/share/` sharing one project. `scope.rs` is the privacy boundary: `going_out` (and `starting_copy`, for people who join) is the only way out, `coming_in` the only way in, and nothing else may read the change feed for sharing. It never trusts the project named on a line but looks the row up, and sends only the kinds and fields listed in `KINDS`: a new one stays home until it's added there, and a test fails until someone decides. `share_row` keeps what the others have, so a task that moves in goes out without its past and one that moves out goes as a plain delete. Who made a line is who signed it (`Circle`), a computer has another id in each project, and someone who joined is changed only by themselves. `files.rs` carries attachments beside the changes: each file is encrypted with a key of its own under a random name, and both travel in the `attachment` line with the file's hash, so what arrives is checked. That line is in the feed only once a project is shared (`feed::since` hides it from connectors). A file from someone else is never opened by an app when it could run as a program, and `attachment_notes` makes the words all three apps show below one. `crypto.rs` is the only file that touches encryption; `chain.rs` is the signed member list (who is in, and which key counts), `batch.rs` a signed and encrypted batch, `invite.rs` the link and the request to join, `keys.rs` this computer's keys, and `circle.rs` the calls on `ProjectStore` (`share_*`). An entry or batch is returned as text to be stored somewhere and counts once it comes back. `sync.rs` is the engine (`Engine::round`) over a `Route`, the few calls a way to travel has to offer; one runs at a time per store (`.sharing.lock`), a place is saved only once everything before it is in, and a batch waits for those its sender had seen. Changes arrive in another order on every computer, so nothing may depend on it: `meet_deletes`, `settle_numbers`, and `settle_orders` in `scope.rs` decide the same everywhere, and `sync_tests.rs` ends random edits with identical boards (after a change there, run `SEEDS=100-140 cargo test --lib more_seeds -- --ignored` too). `git.rs` is the first route: a bare copy of a private repository in `Sharing/` beside the store (never a working folder, so nothing in it can act on this computer; only files with the names it expects are read), a push that only goes through if nobody pushed since, and files that were taken away put back, but never a member list that was rewritten. `relay.rs` is the second route: the relay of someone's own (`relay/`), over HTTPS, each request signed as `wire.rs` says. Its password only makes projects there and is never kept. `relay_tests.rs` runs against the real relay (a dev-dependency), with a line in between that breaks and loses answers. `hub.rs` is what a person does with a shared project (`ShareHub`, over a `Way`), for the command and the apps, and `Pace` says when to sync next. `app.rs` (`SharingHub`) is what the apps' screens call, quick calls apart from those that run Git, and it shows each person only what they can answer; `watch.rs` syncs while an app is open, at once when a relay has news (`Listeners`, one waiting request for each project), and remembers who asks to join; `clash.rs` keeps, on this device only, what two people changed at the same time until someone here looked at both. `command.rs` is `mugen share …`; what changes who can see a project needs a terminal. `proposals/0001-sharing-keys.md` says why it's built this way: read it before changing any of this, keep it in step, and give every rule a test that fails without it. **No specialist has reviewed it yet**, so the apps must say so wherever people share. `sharing_warning()` is that text.
  - `src/updates.rs` whether a newer Mugen is out. Nothing asks the network before the person said yes (`allow_update_checks`); then once a day, tried or reached (`update_check_is_due`), one request that is the same for everyone. It never downloads or installs: the apps link to the release. Only a release has a version to compare (`OPENBOARD_VERSION`); a debug build pretends one with `OPENBOARD_PRETEND_VERSION=0.1.0`. For this device only, like reminders.
  - `src/command_setup.rs` makes the links of `mugen` and `openboard` in `~/.local/bin` from the app (Mac and Linux; Windows adds its `bin` folder to the PATH in `CommandPath`, `SettingsWindow.cs`). It looks before it links, never replaces a program or another program's link, and never edits a shell's files. Keep it in step with `mac/build.sh` and `linux/install.sh`.
  - `src/quick.rs` reads the one line of Quick Add (`mugen quick`, `quick_add`, and the Linux and Windows screens). A screen saves with the same line, day, and kept words it showed, so what is added is what was read.
  - `src/picture.rs` finds the diagrams, tables, and images in notes (`note_pictures`) and lays the first two out as boxes, lines, and words with places (`Drawing`), so both apps show the same picture and only draw: no web view, no Mermaid library, nothing from the network. `picture/flow/` reads and arranges flowcharts, `sequence.rs` sequence diagrams, `table.rs` tables; what it can't read comes back as a `Problem` in plain words, never an error or a panic (a test feeds it thousands of odd inputs). `snippet.rs` is what the Insert menus put in. The apps draw in `linux/src/markdown/pictures.rs` and `NotePictures.swift`: in place of the text, or below it while the caret is in it.
  - `src/agent.rs` what agents use: tools (`list_projects`, `dependencies`, `list_tasks`, `get_task`, `search_tasks`, `quick_add`, `create_task`, `update_task`, `claim_task`, `release_task`, `archive_task`, `restore_task`, `link_task`, `unlink_task`, the connector links for the command only (`connect_task`, `list_connections`, `set_connection_state`, `disconnect_task`, kept in `outside_link`; `get_task` shows them), `get_history`, `restore_change`, plus `delete_task` for the command only: agents archive instead) that take names people see (`WEB-12`, lane names, label names), the MCP handler, and the command-line parser. `src/bin/openboard.rs` is the command, installed as `mugen` (`mugen mcp` serves MCP on stdio). The first part of `AGENTS.md` (above its marker line) is the guide built into the binary (`mugen help`, MCP `instructions`), so keep it in step with the tools.
  - `src/agents/` the AI tools on this computer. A profile is plain data (program and arguments, one word each; never a shell line, never a flag that turns the tool's own questions off). `find.rs` looks in the PATH, the usual folders, then asks the login shell once, and runs `--version` with a time limit; it never opens a tool's sign-in files. `brief.rs` writes what an agent is told: task text stands in a marked block it can't end, and people read the brief before Start sends that same text. `launch.rs` opens the terminal, which runs `mugen agents open FILE` on a private file read once, so no shell line ever holds task text. An agent that is a script on Windows (`.cmd`, as npm installs them) gets the path of a file with its brief instead, since `cmd` would read quotes and `%PATH%` in it; the file goes when the agent ends. `windows.rs` puts the agent in a job there, so Stop ends everything it started. Only something the person did here may call `AgentHub::start`: never a synced change, a GitHub event, or an agent (the command needs a terminal). The apps still never claim; the agent does. `runs.rs` keeps each start in `agent_run`: the row holds what was written down, and the state people see is worked out when it's read, from that, the claim, and whether the wrapper (`mugen agents open`, `run_here`) still holds the lock on its file in `AgentRuns/` beside the store. The system lets go of that lock however the wrapper ends, so a killed terminal or a restart shows as Lost, and no process id is ever looked up again; Stop leaves a file the wrapper looks for. The claim key never leaves the row. `queue.rs` is the queue, a state machine that reaches the outside only through `Desk`: its tests put a pretend one there and let Mugen die around every call. Each step is written down before it's taken, whoever takes the queue over pauses it, and only a person fills it and lets it go. `worker.rs` is the real `Desk` and the thread that takes the steps, one per store under a lock (`serve_queue`, or `mugen agents serve`). A task that builds on one whose branch isn't merged starts on that branch (`start_on` in `worktree.rs`), `family.rs` ends what an agent left running, `computer.rs` looks at disk and battery, and `core/tests/agent_queue.rs` runs it all with real programs on Linux. `text.rs` keeps the title and notes an agent started with: an edit made while it works is never passed on, the review shows it (`task_changes`, without the agent's own notes), and Accept and Ask for Changes are refused until the person has seen it. `review.rs` lists what an agent changed and the lines of each file, `checks.rs` runs the project's checks (`project_check`, `agent_check`): the app starts them once when an agent finishes, under a lock so two windows don't, and holds them for the person when the agent changed a file they are made of (`made_of`). Accept, Ask for Changes, and Discard work only on a run in Review, and only by a person. These tables are for this device only: never add them to the change feed or the export, since a command that came from elsewhere must not run here.
- `relay/` the relay, crate `mugen-relay`: a small server that stores shared projects, encrypted, and hands them out. It has no key and reads nothing, but it knows the member list, so it refuses whoever isn't in it. It builds in five of the core's files by path (`src/share.rs`: `batch`, `chain`, `crypto`, `invite`, `wire`), so both judge by the same rules; those files may use nothing else of the core than what `src/lib.rs` stands in for. `server.rs` lists the requests at its top and settles who asks before anything large is read, `store.rs` is one SQLite file and every rule about what may be stored, `http.rs` just enough HTTP for a proxy in front (one request on each connection; what is unclear is refused), and `limits.rs` how much there may be of everything. Whoever isn't in a project gets the same answer as for one that doesn't exist, and nothing it prints has an address or a project's number. `tests.rs` asks it over real connections, and kills it at random moments; `tests/docker.sh` does what its README says. Check: `cd relay && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`, then the core's `cargo test --lib share::`.
- `mac/` the macOS app: `Package.swift`, `Info.plist.in`, `build.sh`, `Sources/`, `Tests/`, `tools/` (`snap.sh`, `stress.sh`, `make_icon.swift`). Run `swift build` and `swift test` from inside it. A `build.sh` at the repo root only calls `mac/build.sh`, and the DMG still goes to `dist/` at the root. Names below that don't start with `core/`, `relay/`, `linux/`, `windows/`, `samples/`, or `site/` (`Sources/`, `tools/`, `build.sh`) are inside `mac/`.
- `mac/Sources/OpenBoardCore/` and `mac/Sources/OpenBoardCoreFFI/include/` are generated by `mac/build.sh` (UniFFI). Never edit them; they are git-ignored.
- `mac/Sources/OpenBoard/` the SwiftUI app. `AppModel.swift` holds state and calls the store (projects, labels, modules, and lanes in `AppModel+Projects.swift`; work items, export, and import in `AppModel+Tasks.swift`); views stay thin. The loaded arrays are written only in `AppModel.swift` (`reload`, the `replaceLocally` helpers), and `attempt` wraps every store call so a failure shows as `errorMessage`. `Entry.swift` is `@main`: the app, or the agent command when started as `openboard`.
  - Window (`ContentView.swift`): no title bar and no split view. The sidebar and the page sit side by side on one background (sidebar material plus the project theme); the page is a rounded card inset by the page frame (Settings > Appearance, ⌥⌘F), so sidebar and frame read as one surface. The sidebar resizes by its edge (210 to 320 pt) and hides with ⌘S (`model.isSidebarVisible`); hidden, it takes the traffic lights with it and peeks in from the left edge. The selected work item opens in `TaskPanel` (`TaskDetailView.swift`) on the right, on the same background, with Details and History tabs. Title and notes save after a 2 s pause, on Return, on leaving the field, or with the ✓ that shows while they're unsaved; everything else saves at once. The store folds a title or notes change into the previous one to the same field within a minute (`record_text`), so History shows one entry per edit. Replacing the `.sidebar` command group drops groups placed `before: .sidebar`, so the View menu items all live in one `CommandGroup(replacing: .sidebar)`.
  - Navigation: the sidebar (`SidebarView.swift`) works like Arc's Spaces: one project page at a time (its tabs Overview, Board, Modules, Labels, then pins, modules, and labels), project icons along the bottom. `SpacePager.swift` slides pages on a two-finger swipe (a local scroll-event monitor, since SwiftUI has no trackpad swipe), the mouse's back and forward buttons over the sidebar (the same monitor, `.otherMouseDown`, buttons 3 and 4, one project per press), or icon click; pages trail the fingers on a short spring and give way past 45 %, release plays a set-length timing curve, the content switches at 80 % of a slide's duration, when the page has about 1 % left to travel, while the pages keep their own anchor until it ends (timers, not SwiftUI animation completions, which didn't fire reliably), and only the small pager views read the offset, so nothing heavy redraws mid-slide. `SpaceTheme.swift` holds each project's theme (up to three colors, Auto/Light/Dark sidebar, intensity, grain) and blends two themes by the pager's progress over sidebar and window. `ThemeEditor.swift` is the Arc-style editor popover; it previews live and saves on close. `NewProjectPage.swift` is the New Project form: a sidebar page after the last project (`SpacePager.draftID`, a "+" page on overscroll), backed by `model.projectDraft` and saved only by Create (`create_project_from`). Label rows have their own Delete Label… menu and prompt for the clicked label. `AppKit/SidebarMenuFallback.swift` routes Control-clicks through the same SwiftUI menus as right-clicks. If no menu opens, it uses `ProjectMenu.items` from `ProjectMenu.swift` without Archive Project or Delete Project… because it cannot identify the clicked row. The `LABELMENU` snapshot checks exercise both clicks. `SpaceBar.swift` is the bottom bar: the project list on the left, the projects in the middle as dots like Arc's (four show, more scroll; the current one shows its icon), New Project on the right; `IconPicker.swift` is Arc's space icon picker (Emoji with search and categories, Icon with filled symbols, trash to clear); project icons never sit on a color tile; a project without an icon (the picker's trash) shows a folder on pages and a dot in the bottom bar; `ProjectList.swift` is the list of all projects (⌘P, the list button in the bottom bar); `ManageProjectsView.swift` reorders, archives, and restores. `Pins.swift`: pinned tasks, cycles, and modules, and `SidebarSection` (folding titles). `PaletteCommand` (`PaletteCommands.swift`) lists the commands ⌘K can run. Liquid Glass goes through `Theme.swift`: `liquidGlass(in:)` for surfaces (cards, the task panel's groups), `glassButton()` and `glassMenu()` for buttons and menus (`GlassCapsuleButtonStyle`, a capsule of glass sized by the control size; prominent tints it with the accent; bordered on macOS 15). Every button and menu we style is glass (except the bottom bar's two end icons, bare like Arc's): icon-only ones round (`glassButton(circle: true)`, `glassMenu(circle: true)`), text ones capsules; tabs are `GlassTabs`, dates `GlassDatePicker`, the ⌘K panel and Home/Overview/Modules/Labels cards glass. No `.borderless`/link-style buttons, materials, or segmented pickers in the app's own UI. Native controls (forms, toggles, sliders, Settings, alerts) already draw in the macOS 26 style. Settings › Appearance › Interface style (`SettingKey.interfaceStyle`) turns all of that solid: `liquidGlass(in:)` then draws the control background and a hairline, like a solid board card, so nothing else calls `glassEffect`. Board cards keep their own setting and pass it as `style:`. `mac/tools/snap.sh` photographs its windows through the window server, glass included; a `SNAPSHOT without glass` line means it fell back to a cached image, where glass is missing and text on it has the wrong colors. Solid shots: `solid-*.png`, with `INTERFACE` lines that count each page's glass layers (0 as Solid), and `APP_SET=interfaceStyle=solid` takes every other shot solid too. Tab views live in `ProjectView.swift` and `PlanningViews.swift`. Cycles were removed from the app; Rust still stores and exports them so old data isn't lost. Work items show as Kanban (`BoardView`, backlog as the first column) or List. `TaskPanel` is the inspector, `NewTaskSheet` the create modal, `SearchPalette` the ⌘K search across all projects (projects, work items, modules) and command bar. Notes are Markdown, edited like Obsidian's Live Preview (`Markdown.swift`): `MarkdownEditor` is an AppKit text view (TextKit 1) where the line with the caret shows its Markdown and the other lines, or all of them once focus leaves, show formatted; `MarkdownStyler` sets the styles and marks characters to hide or draw as a bullet or box, and the layout manager delegate does the hiding. Headings, lists, checklists, quotes, fenced and inline code, rules, bold, italic, strikethrough, links; ⌘B and ⌘I wrap the selection. A fenced block (```` ```yaml ````) is one rounded panel drawn behind its lines (`drawBackground`), with a copy button, the language as its label, and colors from `SyntaxHighlighter` (keywords, strings, numbers, comments, keys, tags; per line, about 25 languages). The editor is as tall as its text (`sizeThatFits`) between `minHeight` and `maxHeight` (220 to 460 in the work item sheet, in the task panel from 150 down to the panel's bottom), then scrolls inside its box with a scroller; sizing the editor itself keeps it top aligned (a `.frame` around it would center it), and its text and placeholder colors resolve against the project theme appearance, not the system one. `NOTESFIT` lines and `edit-work-item-long-*.png` check it in the sheet, `NOTESFILL` lines and `task-panel-notes-*.png` in the panel. `MARKDOWN` lines and `notes-editing-*.png` check it. `NewTaskSheet` is the work item sheet (820 wide): it creates a new item (`TaskDraft`), or edits a selected one opened from the task panel's expand button or Task › Open… (⌘O) (`TaskDraft(editing:)`, saved by `AppModel.apply`). Return in the title creates or saves. Shared card parts and menus: `TaskParts.swift`; chips, type and priority icons, palette, and `FlowLayout`: `Theme.swift`.
  - Board dragging (`BoardDrag.swift`) is a plain `DragGesture`, not system drag and drop: the lifted card is a live overlay. On release the task moves at once (lanes reflow while the overlay glides, 0.17 s on a timing curve, not a spring, so it ends on time), the real card waits invisible in its slot, and it takes the overlay's place in the same frame. System drag and drop drops its image on mouse-up and the card reappears elsewhere, which reads as a jump. Lane items carry their own bottom gap instead of stack spacing, so a collapsed dragged card leaves no gap. `mac/tools/snap.sh` logs `DROP` lines; every gap must be 0.
  - The Dock icon (`DockIcon.swift`) is always set at run time (256 px in an 8-bit context, 256 KB), even when it matches the icon `mac/build.sh` baked in (`OAIconStyle`, `OAIconLook`), so it never shows in macOS 26's gray box for icons it can't use as they are. The bundle's `.icns` (`AppIconBundleArt`) stays out of that box too: full-color PNGs (macOS 26 boxes grayscale ones), the tile on the 824-in-1024 grid, no shadow or outline. Check with `NSWorkspace.shared.icon(forFile:)` on a fresh copy with its own bundle id (icons are cached).
  - App icons: Mugen's own mark (an m whose legs are lanes, with a card dropping into the last one), gold and green, and 10 styles in black and white from OpenBoard; each in a Light look (light tile) and a Dark look (dark tile, the default), in `AppIconArt.swift` (shared with `mac/tools/make_icon.swift`, so SwiftUI only, no SF Symbols: their license bars icon use). Settings › Icon picks style and look; the look is the user's choice and doesn't follow the system's dark mode. `DockIcon.swift` shows the choice in the Dock. `mac/build.sh` bakes the choice (or `APP_ICON=<style>`, `APP_ICON_LOOK=light|dark`) into the `.icns`.
  - Settings: keys, defaults, and option enums in `Settings.swift`; the window in `SettingsView.swift`, laid out like System Settings: the panes in a fixed 200 pt sidebar under a search field (⌘F), the pane on the right on one surface with its title (the toolbar background is hidden), in an 880 by 700 window that resizes down to 720 by about 400 (Esc clears a search, then closes it); a pane taller than that scrolls. The sidebar doesn't resize or fold: `navigationSplitViewColumnWidth` (min = max; it only takes effect as the sidebar's outermost modifier) fixes its width, and `FixedSidebar` (`AppKit/`) keeps the AppKit split view item from collapsing, which SwiftUI turns back on as it updates. `SettingsWindowSetup` (`AppKit/`) makes the window resizable. The search field (`SidebarSearchField`, an `NSSearchField` in `AppKit/`) sits above the panes' list, not in it: `.searchable(placement: .sidebar)` makes it the list's first row, which scrolls and bounces with the panes. `SettingsCatalog.swift` lists every control with its label, pane, and search keywords; the window takes its labels from it and each row carries `.settingAnchor` (an id to scroll to and the highlight). Typing in the sidebar lists the matches by pane, and picking one, or Return for the first, opens its pane, scrolls to the row, and highlights it; ⌘K finds settings too and hands one over through `model.revealedSetting`. `SETTINGS` lines check both; per-project name, key, icon, color, and labels in `ProjectSettingsView.swift`; its Save and Edit Theme… write the project, renamed labels, and a typed new label in one transaction (`save_project_settings`), so a refused key writes none of it and the typed text stays. Views read settings with `@AppStorage`; the model reads `model.defaults`. Test runs use their own cleared defaults suite. Connectors: Settings › Connectors (`ConnectorsSettings.swift`, the manifest-drawn fields in `ConnectorFields.swift`, per project in `ProjectConnectors.swift`) goes through `AppModel+Connectors.swift` to the core's `ConnectorHub` (`core/src/connector/app.rs`); connector secrets live in one shared item in the system's password store (`core/src/connector/secrets.rs`; one access prompt, changes under a lock file; in parts on Windows, whose entries are small, `parts.rs`), the app runs the scheduler while it's open unless `mugen connector serve` holds it, polls `generation()` in its 1 s loop, and adds each connector's fields to `SettingEntry.connectorEntries` for search and ⌘K.
  - GitHub: `GitHubModel.swift` holds what the window shows (the sign-in, linked projects, each task's issue, pull request, and branch) over the core's `GitHubHub` (`core/src/github/app.rs`), `AppModel+GitHub.swift` what a person does, `GitHubViews.swift` the screens: Settings › GitHub, the section in Project Settings, `GitHubSheet` (connect, choose a repository, import), `StartWorkSheet`, and the task panel's rows. Calls that reach GitHub or run Git go through `offMain` and open a store of their own. Reading the account opens the Keychain, so only screens that show it ask. Snapshot runs show made-up states (`GitHubModel.pretend`, `Testing/GitHubSnapshots.swift`) and save `github-*.png` and `settings-github-*.png`; `GITHUB` lines check ⇧⌘G.
  - People: `AppModel+People.swift` what a person does, `PeopleViews.swift` the picture, the Assign To menu, the name in Settings › General, and People in Project Settings. Nothing about people shows in a project with one person and nothing assigned (`showsPeople`). `PeopleSnapshots.swift` saves `people-*.png` and logs `PEOPLE` lines.
  - Sharing: `SharingModel.swift` holds the shared projects and those being joined over the core's `SharingHub`, `AppModel+Sharing.swift` what a person does, `SharingViews.swift` the screens: one `SharingSheet` at a time (Share Project, Invite, Let In, Join, Joining, Leave, View Both), the rows above and below the people in Project Settings › People, the faces in the header and the sidebar, and "Ben changed the title too" in the task panel. A project that isn't shared shows none of it. `mugen://` links come in through `openLink`, which only shows them. A shared project is left, not deleted (`requestDelete`). `SharingSnapshots.swift` saves `share-*.png` with made-up states and logs `SHARING` lines.
  - News: `NewsModel.swift` holds what others changed in the open project and its activity, `AppModel+News.swift` what a person does, `NewsViews.swift` the line above the page, the dot on cards and rows, and the Activity tab (⌘5), which only a shared project has. An item that opens counts as looked at. `news-*.png` and `NEWS` lines come from `SharingSnapshots.swift`, with made-up changes.
  - Subtasks: `Subtasks.swift` has the list in the task panel (⌘J), the Parent row, the count on cards, and what a person does; a parent is chosen in `AddLinkSheet` (⌃⌘P, "Part of"). Every way to finish or archive an item goes through `asksAboutSubtasks` first (`Closing` on Windows, `App::closing` on Linux), so a new one must too; `open_subtasks`, `close_subtasks`, and `parts_finished` in `store.rs` have the rules. While "Subtasks as cards" is off, a subtask keeps its card when its parent's could be out of sight (`isOnParentOnly`, `IsOnParentOnly`, `stands_for`: keep the three in step). `core/src/checklist.rs` turns a checklist line into a subtask; the panel saves typed notes first. `subtask*-*.png`, `set-parent-*.png`, `open-subtasks-*.png`, `parts-done-*.png`, and a `SUBTASKS` line check them.
  - Views: `AppModel+Views.swift` what a person does with saved views, `SavedViews.swift` the sidebar section, the page of a view of all projects (`Destination.view`), and the sheets (⇧⌘V saves, ⇧⌘F filters by words). `model.filter` is the one filter; `priorityFilter` and the like read and write parts of it, and `passingTaskIDs` comes from the core. `views-*.png` and a `VIEWS` line check them.
  - Reminders: `AppModel+Reminders.swift` what a person does and the look once a minute, `ReminderViews.swift` the row in the task panel, Task › Remind Me (⇧⌘D), and the switch in Settings; `Notices.swift` shows them with Open, Done, and Tomorrow. A `REMIND` line checks ⇧⌘D.
  - Updates: `AppModel+Updates.swift` and `UpdateViews.swift`: the card above the projects (the question, then the new version), What’s New, and Updates and Command in Settings › General (⇧⌘U). `updates-*.png` and an `UPDATES` line come from `UpdateSnapshots.swift`, with a made-up version. A local `mac/build.sh` stamps no version, so it neither asks nor looks.
  - Comments and the Inbox: `InboxModel.swift` holds the Inbox, what is typed and not sent, and the words of a notification; `AppModel+Inbox.swift` what a person does; `CommentsViews.swift` the comments below the notes with the list after "@" (`MarkdownEditor` hands it keys through `onKey`); `InboxViews.swift` the page (`Destination.inbox`, ⌥⌘N) and its button beside Home; `Notices.swift` the system notifications, which macOS asks about when the first one is due and test runs never send. What arrives about the open item counts as read only while Mugen is in front (`isInFront`), and a notification goes out only while it isn't: the same in all three apps. `inbox-*.png`, `comments-*.png`, and the `INBOX` line come from `SharingSnapshots.swift`, with made-up entries.
  - Agents: `AgentModel.swift` holds the AI tools found on this Mac over the core's `AgentHub`, `AgentViews.swift` Settings › Agents and the picker in Project Settings. Looking starts each program to ask its version, so it goes through `offMain`, and only screens that show it look. Snapshot runs show made-up tools (`settings-agents-*.png`). `StartAgentSheet` (⇧⌘B) shows the brief and starts the agent; `offerAgent` opens it after a move to In Progress when Settings says so (off by default), so every way a person moves an item calls it. `AgentRunsViews.swift`: the Agents page (`Destination.agents`, ⇧⌘J), the task panel's Runs tab, and the chip on cards; `AgentReviewViews.swift` the review sheet (⇧⌘Y, `runBeingReviewed`); `AgentQueueViews.swift` the queue on the Agents page (⌃⌘J adds, ⌥⇧⌘J starts or pauses), what is read before adding, and Stop All, which stays in the window while the queue's agents work (`AgentModel.hub` is the one hub that works on it); `AppModel` looks again each second only while a run is open or the queue goes. `AGENTS` lines, `agent-runs-*.png`, `agent-queue-*.png`, and `agent-review-*.png` check them with made-up runs.
  - Design: task ids like `WEB-12`, type icons, colored state icons, signal-bar priorities, bordered property chips, Filters and Display menus, cycles and modules. Keep it lean: no members, views, pages, or analytics dashboards.
- `linux/` the Linux app, crate `openboard-linux`: GTK 4 through `gtk4-rs`, no libadwaita, on the same core by path. One executable, `openboard`: the window without arguments, the agent command with them.
  - `main.rs` holds `State` and `App`. There is no widget state to keep in step: `App::refresh` reloads from the store and rebuilds sidebar, page, and task panel on the next idle (a board is a few hundred widgets). Scroll positions survive through named `Adjustment`s (`App::adjustment`); the task panel is rebuilt only when what it shows changes (`panel::Key`), so typing and focus survive, and its fields save by reading the task at that moment (`App::edit_task`), never a copy from when the widget was built.
  - `assets.rs` what the binary carries: the Inter font (`fonts/`, SIL OFL), loaded for this process only through fontconfig before GTK starts, and the app icons from `site/shared/icons` for Settings; the first run of a bare binary puts the icon where launchers look.
  - `ui.rs`: widget builders, the icons (drawn with Cairo on a 16 by 16 grid in the text color: no icon theme, no image files), colors, dates, and `stylesheet`, which mixes each project's theme into opaque named colors in front of `style.css`. CSS classes carry an `ob-` prefix because desktop themes style `.card`, `.sidebar`, and `.title`; the provider sits above the user's `gtk.css` for the same reason.
  - `pages.rs` Home, Overview, Kanban, List, Modules, Labels, archived items. `panel.rs` the task panel. `due.rs` the due date field of the panel and the form: a save as a field loses focus must never open an alert (clicking from there into a text view crashed GTK). `dialogs.rs` prompts, the work item and project forms, Settings, Ctrl K, export, import. `sidebar.rs`. `people.rs` the round pictures and when a project shows people, `dialogs/people.rs` Assign, People in a project, and You. `sharing.rs` the faces and few words of a shared project, `dialogs/share.rs` sharing, inviting, letting in, joining, leaving, and View Both (`work` runs what needs Git on another thread), `panel/changed.rs` its row in the panel; `main.rs` hands a `mugen:` link to the window that is open. `news.rs` what others changed: the line above a page, the dot on cards and rows, and the Activity page. `comments.rs` the comments of an item and the field with the list after "@", `inbox.rs` the Inbox page and its notifications, `reminders.rs` reminders for due dates. `views.rs` saved views in the sidebar and the page of one of all projects. `updates.rs` the line about a new version, and Updates and Command in Settings. `runs.rs` the Agents page, the panel's Runs tab, and the chip on cards. `queue.rs` the queue on that page, adding to it, and Stop All, which stays in the window while the queue's agents work; `App::agents` is the one hub that works on it. `dialogs/review.rs` the review of a finished run. `dialogs/agents.rs` the AI tools, which one projects use, and Start with Agent; moves by a person go through `App::act_move`, which offers it. `dialogs/github.rs` signing in, a project's repository, the import list, and Start Work; `panel/github.rs` the issue, pull request, and branch of an item. Everything there that talks to GitHub or Git goes through `github::work`: another thread, and a store of its own. A debug build with `OPENBOARD_GITHUB=http://127.0.0.1:PORT` talks to a stand-in there instead of GitHub, to look at each state.
  - It draws with Cairo unless `GSK_RENDERER` is set (the numbers are in `BUILDING.md` and beside the line in `main`). Below 1100 px wide (`State::compact`, half a screen when tiled) the sidebar gives way to an open task panel and Home stacks.
  - Check: `cd linux && cargo test && cargo clippy --all-targets`, then look at the window in light and dark with `OPENBOARD_STORE` on a copy in `/tmp`. `linux/install.sh` builds and installs for the user; in a release download it installs the binary beside it (`release.yml` packs it).
- `samples/sample-data.json` is an export file with test data (5 projects, cycles, modules, labels). A Rust test imports it, so keep it in step with the export format.
- Agent claims: a task's `agent` and `agent_session` (`working`, `blocked`, `idle`, or empty) change only through `claim_task`, `release_task`, and `set_agent_session` in `store.rs`, which take an expected owner (agent name and claim key) and check it inside the transaction. The claim key (`agent_claim`, made by `claim_task` and cleared when the claim ends) tells apart two sessions with one agent name; only the `claim_task` answer shows it, and it is never exported or sent over the C ABI. Every agent is its own process with its own connection, so the store opens its connection with `BEGIN IMMEDIATE` as the default: a write transaction takes the file's write lock before it reads, and a store method that changes tasks, lanes, or their order reads what it changes inside its transaction. `upsert_task` leaves both columns alone on an existing row, so a save from an older copy can't undo a claim. Every path that finishes or archives a task (moves, lane retypes and deletes, archive) ends its claim, and stops its timer, through `end_claim_if_finished`. A running timer (`task_time_entry` with no `ended_at`; an index allows one) stays on its device like a claim: the change feed (`time`) and exports have an entry once it has stopped. Import keeps a claim live in the store, brings a file's held claims in as `idle`, and drops invalid names. The apps show who holds an item and can release it (naming the agent they show); they never claim.
- Lanes: every project has one Backlog lane plus board lanes typed To Do, In Progress, or Done. A task's status is always its lane's type; Rust keeps them in sync.
- `site/` the website: one page (`index.html`, `styles.css`, `main.js`, `theme.js`), plain HTML/CSS/JS with no build step. The app's theme editor is in the opening screen and the whole page wears the theme set in it. A line the visitor writes there becomes a card that goes down the page with them (`trip.js`, with GSAP from `site/shared/vendor/`); every place it stops at holds a card of its own, so the page is whole without it. What isn't released yet carries a `.soon` note. It sends nothing to third parties, fonts included. `site/shared/` holds `facts.js` (the release version and links), `clips/` (videos), `shots/` (for the README and the page), and `icons/`. Downloads link to `releases/latest/download/Mugen.dmg` and the like. It publishes from `dev`.

## Toolchain

- Command Line Tools only, no Xcode. Rust via Homebrew `rustup` (keg-only: `/opt/homebrew/opt/rustup/bin`; `mac/build.sh` adds it to PATH).
- Use `@ViewState`, not `@State`: the `@State` macro needs Xcode's SwiftUIMacros plugin. See `ViewState.swift`.
  For the same reason write an `EnvironmentKey` out instead of `@Entry`. CI has Xcode, so it doesn't catch either.
- Run cargo from inside `core/` so `core/.cargo/config.toml` (macOS 15 deployment target) and `core/uniffi.toml` apply.
- Minimum macOS 15: keep `mac/Package.swift`, `mac/Info.plist.in`, and `core/.cargo/config.toml` in sync.

## Build and check

- Rust tests: `cd core && cargo test`. Every rule gets a test here first. The core is formatted with `cargo fmt` (`core/rustfmt.toml`) and has no clippy warnings; CI checks both (`cargo clippy --all-targets -- -D warnings`).
- Checks that aren't part of an app's build: `quality.yml` runs on every pull request (actionlint and zizmor on the workflows, shellcheck, ruff and mypy on the samples, typos, whitespace, `dotnet format whitespace`, new packages with known vulnerabilities, and the site: HTML, Biome, types, and `site/tests/page.js` in a browser); `dependencies.yml` checks the Rust packages' advisories, licenses, and sources (`deny.toml`) when they change and weekly; `codeql.yml` is GitHub's security scan of everything but Swift. Tools are locked to exact versions and actions to commits; Dependabot opens the updates to actions and packages, and the tool versions at the top of `quality.yml` are raised by hand.
- CI is one workflow per part, each started only by the paths it builds from (`paths:` on push to `main` and on pull requests; any of them can also be run by hand), so a Windows-only or Linux-only change doesn't wait for a Mac runner. `core.yml` (Core: fmt, clippy, tests on Linux) runs for `core/**`, `samples/**`, and `AGENTS.md`, which the core reads with `include_str!`; `mac.yml` (Mac: `SIGN_IDENTITY=- mac/build.sh`, then `swift test`, on `macos-26` with the newest Xcode) adds `mac/**`; `relay.yml` (Relay: fmt, clippy, tests, and its image with Docker) runs for `relay/**` and the core's files it builds in, and Core for `relay/**` too; `linux.yml` (Linux: fmt, clippy, tests with GTK 4) adds `linux/**` and `site/shared/icons/**`, which the binary carries; `windows.yml` adds `windows/**` and `LICENSE`, which the app ships. Each also runs when its own file changes, and a newer push to the same branch cancels its older run. When a build starts reading a file outside these paths (an `include_bytes!`, a `../` in a project file), add that path to its workflow, or a change there ships untested. `release.yml` ignores all of this: `next-release.yml` tags `dev` every Monday when an app changed (or when run by hand), with a number from the merged pull requests' labels (`.github/scripts/release/next-version.sh`), and `release.yml` builds that tag into a draft release and publishes it once every platform is attached. Mac runners can be short: a job GitHub never starts fails with "not acquired by Runner"; re-run it, or start `mac.yml` by hand with `intel` on, which checks the same code on an Intel Mac.
- Agents: the command is the app's own executable started under the name `mugen`, or `openboard`, its first name (`Entry.swift` checks the name and calls `run_command_line`, which is `core/src/cli.rs`; `src/bin/openboard.rs` is the same for `cargo run` and CI). `mac/build.sh` makes `Mugen.app/Contents/Helpers/mugen` and `openboard` links to `MacOS/Mugen` (not in `MacOS/`: the disk ignores case) and links both into `~/.local/bin` (an `openboard` there that isn't Mugen's is left alone). As an MCP server it rests at about 2 MB. It writes the real store by default; test it with `--store` on a copy in `/tmp` (copy the `-wal` file too). The app polls `PRAGMA data_version` once a second and reloads when another connection wrote; `mac/tools/snap.sh` checks this and logs `AGENT` and `ARCHIVE` lines. Archived tasks (`archived_at`) are left out of `tasks`, search, and the board; `archived_tasks` lists them.
- Build and install: `mac/build.sh` (`--open` restarts the app, `--dmg` writes `dist/Mugen-<version>.dmg`, `--clean` removes all build output and stops). `VERSION=x.y.z` stamps a version (the release workflow passes the tag). Local builds sign with the Mac's Apple Development certificate when it has one, so the Keychain's "Always Allow" for connector secrets lasts from build to build (an ad hoc signature changes with every build); `--dmg` and CI stay ad hoc unless `SIGN_IDENTITY` names a certificate (`SIGN_IDENTITY=-` forces ad hoc). The release job signs with the project's own self-signed certificate ("Mugen Release Signing", from the `MACOS_CERT_P12` and `MACOS_CERT_PASSWORD` secrets) so the signature, and with it the Keychain's "Always Allow", stays the same from release to release; it is not a Developer ID, so macOS still asks to Open Anyway once. Without those secrets the release is signed ad hoc. Release builds stay small: symbols stripped (`strip`), the snapshot and stress runners and sample data left out of shipped builds (`--dmg`; plain `mac/build.sh` keeps them for `tools/`), Rust at `opt-level = "s"` (10 % slower than 3 on a 4,000-task search, `"z"` was 60 %), Swift at `-Osize`, and the system SQLite instead of a bundled copy (macOS only; Linux CI bundles it). The shipped app is 5.9 MB (`mac/build.sh --dmg`; a local build with test tools is 6.4 MB). After changes that could move the size or idle CPU and memory, measure again and update the numbers here and the download sizes in the README.
- Memory: `mac/tools/stress.sh [rounds] [actions] [store]` repeats everyday actions (`Testing/StressRunner.swift`; `APP_STRESS_VIEWS=1` counts the window's AppKit views and layers) and prints footprint and malloc per round; it must level off, not climb. The opt-in actions `theme`, `icon`, `plist`, `sheets`, and `sidebar` open and close those (`popovers alive` should stay 0 or 1); `menu`, `swipe`, and `overlays` scan the sidebar with right-clicks (`RIGHTCLICK` lines) after slides, swipes, popovers, and sheets. SwiftUI's `TextField` leaks a few observers each time it joins the window, so fields shown often use `PlainTextField` (`AppKit/`), and views that show one item after another keep their identity instead of `.id(item)`. SwiftUI's `.popover` keeps every popover it showed alive (1 to 3 MB each), so popovers use `appKitPopover` (`AppKit/AppKitPopover.swift`). Board lanes stack their cards lazily. Sidebar rows are tap targets, not `Button`s (a button adds a focus view and focus ring per row). What memory measurement showed, so it isn't redone: an empty window is about 26 MB, the sidebar adds 7 to 9, Home 6 to 7, a board 13 to 15; Liquid Glass costs 0 to 3 MB, SwiftUI `Menu`s 0.4 MB on a board, and allocator settings (`MallocNanoZone`, `malloc_zone_pressure_relief`) nothing. The traffic lights sit at the roomier toolbar position (`TrafficLights` in `AppKit/MainWindow.swift` moves them, since SwiftUI drops a toolbar from a hidden title bar; `WINDOW` lines). The window opts out of Resume (`ApplePersistenceIgnoreState`, `isRestorable = false`): AppKit photographed the whole window after each change (38 MB at a time); `MainWindowSetup` saves the frame by name.
- After every UI change: `mac/tools/snap.sh`, then look at `/tmp/Mugen-shots/*-light.png` and `*-dark.png`.
- Tests, seed data (`APP_SEED=1`), and snapshots run only against `APP_STORE` in `/tmp`. Their code lives in `mac/Sources/OpenBoard/Testing/`, compiled only with `TEST_TOOLS` (`TestTools.swift`); `APP_SET=key=value,…` starts a test run with other settings. Never touch the real store in `~/Library/Application Support/Mugen/`.
- A change is done when `cargo test` passes, `mac/build.sh` shows no warnings, and you looked at the light and dark snapshots.

## Rules

- New fields of this fork get a migration appended to `FORK_MIGRATIONS` in `db.rs`, in tables of our own, with a default value, so existing data keeps loading. `MIGRATIONS` is upstream's: it is numbered by position, so never add to it here. Bump the export `VERSION` in `transfer.rs` when the file shape changes, and keep importing older versions.
- System controls and colors only; the accent is the system accent. SF Symbols for icons inside the app, never in the app icon. `ContentUnavailableView` for empty states.
- Every action has a menu item and a keyboard shortcut (`AppCommands.swift`). ⌘S is our own Hide Sidebar item (no `SidebarCommands()`: there is no split view). SwiftUI re-reads `Commands` only when AppKit updates the menus (before a real key press or when a menu opens); `mac/tools/snap.sh` presses shortcuts through the menu after forcing that update and logs `SHORTCUT`, `SEARCH`, `NEWPROJECT`, `PROJECTMENU`, `PROJECTLIST`, `PINS`, `COMMAND`, `RENAME`, `HISTORY`, `MODAL`, `CREATE`, `MARKDOWN`, `EDIT`, `NOTESFIT`, `MOUSE`, `LABELS`, `BACKUP`, and `TIP` lines to check; a `FAIL` line makes the run exit with status 1.
- One thing open over the window at a time: the search bar, every sheet, the theme and icon popovers, and the prompts are model state whose `didSet` calls `opened(_:)` (`AppModel.swift`), which closes the rest. A new one of these gets a `Presentation` case there. `MODAL` lines show ⌘K, ⌘N, and ⌥⌘P swapping, sheets included.
- Avoid `⌘⌫` and other text-editing shortcuts for destructive menu items: they fire while typing in a field.
- `FEATURE_PARITY.md` is the feature matrix of the three apps (✅ done, ◐ partly done, with what differs or is missing in the cell, ❌ missing, `CLI` when only the command has it). When you add, finish, or remove a feature in any app, update its cell in the same change: ✅ when it matches the others, ◐ with the gap named when part of it is there. Add a row for a new feature, with every platform's cell filled in, then recount the Summary table (a cell's first symbol decides it) and fix "Headline gaps" and Appendix A if the change touches them. Judge the GUI: a call the bridge offers but no screen uses is still ❌.

# The Windows app

`windows/` is the native Windows port: WinUI 3 on the Windows App SDK, in C# (.NET 8), on the same Rust
core and the same SQLite file format. Compare all three apps in [FEATURE_PARITY.md](FEATURE_PARITY.md).

- `core/src/ffi.rs` is a small C ABI over `ProjectStore`: `ob_store_open`, `ob_store_call(handle, method, args_json)`, `ob_string_free`, `ob_store_close`, plus `ob_default_store_path`, `ob_guide`. Every call takes and returns JSON (`{"ok":…}` or `{"error":{"kind","message"}}`), so the bridge is one function and the rules stay in Rust. A new store method gets a case there and a Rust test. `hub_list`, `hub_set`, and the like go to the same `ConnectorHub` as on the Mac (`hub_call`), `github_account`, `github_link`, and the like to its `GitHubHub` (`github_call`), `agent_find`, `agent_start`, and the like to the `AgentHub` (`agent_call`), `share_projects`, `share_invite`, and the like to the `SharingHub` (`share_call`), and `quick_read` and `quick_add` to Quick Add (`quick_call`). A call that can take a while (a connector's program, the network, Git) must not run on the window's thread: `job_start` with its method and args answers a number, `job_state` says how it's going until it hands over the answer once, and `job_cancel` stops it (`core/src/ffi/jobs.rs`). `ProjectStore.RunAsync` awaits one of those; new features use it instead of a thread or a poll of their own, and pass `Job.stop` and `Job.saw` on to the work.
- `windows/src/OpenBoard.Core/` (net8.0, no UI): `Native.cs` (LibraryImport and a SafeHandle), `ProjectStore.cs` (typed calls), `Models.cs`, and the ports of the Swift app's logic: `AppModel.cs` (state, presentations, every action), `Settings.cs` (a JSON file beside the store), `Markdown.cs` (the Live Preview styler and syntax colors), `PaletteCommands.cs`, `Backups.cs`, `SeedData.cs`, `AppIconArt.cs` (the 10 icon styles, drawn without SF Symbols), `Connectors.cs` (the installed connectors, their runs, and what was asked of them), `GitHub.cs` (the sign-in, linked projects, and each item's issue, pull request, and branch) with `AppModelGitHub.cs` (what a person does with them), `Agents.cs` (the AI tools on this computer and every start of one) and `AgentQueue.cs` (the queue, which the store's one `AgentHub` works on) with `AppModelAgents.cs`, `People.cs` (who is in a project and who an item is assigned to), `Sharing.cs` (shared projects, and what a person does with them), `News.cs` (what others changed, and the Activity page), `Comments.cs` (comments, the Inbox, and the words of a notification), `Reminders.cs` (reminders for due dates), `Views.cs` (the filter and saved views), `Updates.cs` (whether a newer Mugen is out), `LinkDoor.cs` (a named pipe for each store, over which a Mugen started with a `mugen://` link hands it to the window that is open). `windows/tests/OpenBoard.Core.Tests` (xunit) runs it against the real Rust DLL; it also runs on Linux.
- `windows/src/OpenBoard.App/` is the WinUI app, built in C# with no XAML files, so it type-checks anywhere (`cd windows && dotnet build -p:Platform=x64 -p:WindowsAppSDKSelfContained=false -p:RuntimeIdentifier=win-x64` fails only at the Windows-only packaging steps on Linux). Run every `dotnet` command from `windows/`: `windows/global.json` pins the SDK, and dotnet looks for it only in the current folder and its parents. It is unpackaged and self-contained. `MainWindow.cs` (Mica, a tall title bar with the menu bar and search box, the sidebar, the page card, the task panel) rebuilds views from the model a frame at a time; views that hold a focused text field don't rebuild under it. `Commands.cs` is the one table of commands: the menu bar and the keyboard accelerators come from it (macOS ⌘ is Ctrl, ⌥⌘ is Ctrl+Alt, ⌃1–9 is Alt+1–9). `Presenter.cs` shows the model's one open dialog. `ConnectorsPage.cs` is Settings › Connectors and the part in Project Settings, `ConnectorFieldRow.cs` one setting drawn from the manifest; rows update in place, so a status line never takes the focus. `GitHubDialogs.cs` is a project's GitHub dialog (connect, choose a repository, pick issues), Start Work, and the other questions; `GitHubViews.cs` its parts in Settings, Project Settings, the task panel, and on cards. `AgentViews.cs` is Settings › Agents, the agent part of Project Settings, and the chip on cards, `AgentDialogs.cs` Start with Agent, Stop, and Add Command, `AgentRunsView.cs` the Agents page and the panel's Runs tab, `AgentReviewDialog.cs` the review of a finished run, `AgentQueueViews.cs` the queue on the Agents page, adding to it, and Stop All, which stays in the window while the queue's agents work. `PeopleViews.cs` is the round pictures, Assign To, and your name in Settings, `PeopleDialog.cs` the people of a project and how sharing is doing, `SharingDialogs.cs` Share, Invite, Let In, Join, Joining, Leave, and View Both (one `SharingSheet` at a time, each a `SharingFrame` that stays open while something runs). `NewsViews.cs` is what others changed: the line above the page, the dot on cards and rows, and the Activity page. `CommentsView.cs` is the comments of an item, `InboxView.cs` the Inbox page, and `Notices.cs` the notifications, those for due dates too. `UpdateViews.cs` is the card about a new version, What’s new, and its part in Settings. `SavedViews.cs` is the page of a view of all projects, and the menu and dialogs of views. `QuickAddWindow.cs` is Quick Add, a small window of its own over whatever is in front (what it says and keeps as text is `Quick.cs` in Core, which turns the core's UTF-8 offsets into places in the line), and `GlobalShortcut.cs` the shortcut from any app: off until the person picks one, and Settings says when another program has it. `LinkScheme.cs` registers `mugen://` for this person when the app starts, unless Settings › General turned it off; a test run never does by itself. Colors are Fluent tokens per theme in `Ui.cs`; follow Windows controls and the system accent, never a macOS look.
- AutomationIds (`.Id("…")`) name everything the UI tests touch. `windows/tests/ui/run.ps1` drives the published app with the WinApp CLI (`winapp ui …`) in a light and a dark run against a seeded store in `%TEMP%` (`APP_STORE`, `APP_SEED=1`, `APP_SET=key=value,…`, `APP_PICK_FILE` and `APP_PICK_FOLDER` instead of the pickers), sets up and runs S3 Sync against the small server of its own test (`test.py --serve`), checks the store through `mugen.exe`, and saves a screenshot of every screen. `github.ps1` beside it does the same for the GitHub screens, with a debug build of the core against the pretend GitHub in `windows/tests/github/server.py`, and `agents.ps1` for the agents' screens with the pretend agent in `windows/tests/agents/`, once as a script and once as a program, and `sharing.ps1` shares a project between two boards through a local repository; `common.ps1` is what they share.
- CI (`.github/workflows/windows.yml`) builds the core for x64 and ARM64, runs the Rust and C# tests, publishes `Mugen-windows-x64` and `-arm64`, runs the UI tests, and uploads the screenshots and zips; `.github/workflows/release.yml` attaches the zips to a `v*` tag's release after the DMG job creates it.
- WSL: do not install the Linux `mugen` binary inside WSL when using the Windows app — it writes to a separate `~/.local/share/Mugen/` store, and SQLite WAL mode is not safe across `/mnt/c/...`. Invoke the Windows `bin\mugen.exe` directly via WSL interop (e.g. `claude mcp add openboard -- /mnt/c/path/to/Mugen/bin/mugen.exe mcp`).

