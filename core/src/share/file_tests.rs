use std::path::PathBuf;

use serde_json::json;

use super::super::scope::tests::move_task;
use super::super::sync::tests::{Folder, Memory, add_task, attach, engine, join, key, three};
use super::*;
use crate::apply::Unreadable;

fn round(folder: &Folder, route: &Memory, number: &str, names: &[&str]) {
    let key = key();
    for name in names {
        let store = folder.open(name);
        let report = engine(&store, &key, route, number).round().unwrap();
        assert_eq!((&*report.trouble, &*report.refused), ("", &[][..]), "{name}");
    }
}

fn first(store: &ProjectStore, project: &str) -> String {
    store.tasks(project.into()).unwrap()[0].id.clone()
}

fn path(store: &ProjectStore, id: &str) -> PathBuf {
    store.attachment_path(id.into()).unwrap().into()
}

fn note(store: &ProjectStore, task: &str) -> AttachmentNote {
    store.attachment_notes(task.into()).unwrap().remove(0)
}

#[test]
fn a_file_follows_its_change_and_goes_with_it() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let (ama, ben) = (folder.open("Ama"), folder.open("Ben"));
    let task = first(&ama, &project);
    let made = attach(&ama, &task, "plan.txt", "The plan");
    assert_eq!(note(&ama, &task).note, "Waits to be sent.");
    assert_eq!(ama.share_status(&project).unwrap().unwrap().waiting, 2, "the change, and the file");
    round(&folder, &route, &number, &["Ama"]);
    assert_eq!(note(&ama, &task).note, "");
    assert!(ama.share_status(&project).unwrap().unwrap().up_to_date());

    // The change is there and the file isn't yet.
    let sealed = route.files.take();
    round(&folder, &route, &number, &["Ben"]);
    let there = ben.attachments(task.clone()).unwrap();
    assert_eq!(there, std::slice::from_ref(&made), "the same attachment, file name in notes included");
    assert_eq!(note(&ben, &task).note, "On its way.");
    assert!(!path(&ben, &made.id).exists());
    route.files.replace(sealed);
    round(&folder, &route, &number, &["Ben"]);
    assert_eq!(std::fs::read_to_string(path(&ben, &made.id)).unwrap(), "The plan");
    assert_eq!(note(&ben, &task), AttachmentNote { id: made.id.clone(), note: String::new(), opens: true });
    let told = ben.task_history(task.clone()).unwrap();
    assert!(told.iter().any(|one| one.field == "attachments" && one.new_value == "plan.txt"));

    // Anyone may remove it, and then it's gone everywhere.
    let (hers, his) = (path(&ama, &made.id), path(&ben, &made.id));
    ben.remove_attachment(made.id).unwrap();
    assert!(!his.exists());
    round(&folder, &route, &number, &["Ben", "Ama"]);
    assert_eq!(ama.attachments(task).unwrap(), []);
    assert!(!hers.exists());
}

#[test]
fn where_it_is_stored_nothing_can_be_read_or_recognized() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let ama = folder.open("Ama");
    let task = first(&ama, &project);
    attach(&ama, &task, "one.txt", "the very same content");
    attach(&ama, &task, "two.txt", "the very same content");
    round(&folder, &route, &number, &["Ama"]);
    let files = route.files.borrow();
    assert_eq!(files.len(), 2);
    let sealed: Vec<_> = files.values().collect();
    assert_ne!(sealed[0], sealed[1], "the same file twice looks like two");
    for (name, sealed) in files.iter() {
        assert!(is_name(name));
        assert!(!sealed.windows(9).any(|part| part == b"very same"));
    }
}

#[test]
fn files_from_before_come_too_and_reach_who_joins_later() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let ama = folder.open("Ama");
    let project = ama.create_project("Launch".into()).unwrap();
    let task = add_task(&ama, &project.id, "First");
    attach(&ama, &task.id, "plan.txt", "The plan");
    let number = ama.share_start(&project.id, &key).unwrap().number;
    let owner = engine(&ama, &key, &route, &number);
    let ben = folder.open("Ben");
    join(&owner, &ben, &key, &route);
    // Another key is in use by now.
    let person = ama.sharing(&project.id).unwrap().unwrap().people;
    let ben_id = person.iter().find(|one| !one.owner).unwrap().id.clone();
    owner.remove_person(&ben_id).unwrap();
    let eve = folder.open("Eve");
    join(&owner, &eve, &key, &route);
    round(&folder, &route, &number, &["Eve"]);
    for store in [&ben, &eve] {
        let one = store.attachments(task.id.clone()).unwrap().remove(0);
        assert_eq!(std::fs::read_to_string(path(store, &one.id)).unwrap(), "The plan");
    }
}

#[test]
fn a_file_comes_along_when_its_task_moves_in() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let ama = folder.open("Ama");
    let private = ama.create_project("Private".into()).unwrap();
    let (stays, moves) = (add_task(&ama, &private.id, "Stays"), add_task(&ama, &private.id, "Moves"));
    attach(&ama, &stays.id, "secret.txt", "secret");
    attach(&ama, &moves.id, "map.txt", "map");
    round(&folder, &route, &number, &["Ama"]);
    assert_eq!(route.files.borrow().len(), 0, "nothing of another project goes out");
    move_task(&ama, &moves.id, &project);
    round(&folder, &route, &number, &["Ama", "Ben"]);
    assert_eq!(route.files.borrow().len(), 1);
    let ben = folder.open("Ben");
    let one = ben.attachments(moves.id).unwrap().remove(0);
    assert_eq!(std::fs::read_to_string(path(&ben, &one.id)).unwrap(), "map");
}

#[test]
fn a_large_file_stays_and_says_so() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let ama = folder.open("Ama");
    let task = first(&ama, &project);
    let from = std::path::Path::new(ama.connection().path().unwrap()).with_file_name("film");
    std::fs::File::create(&from).unwrap().set_len(MAX_SHARED_FILE as u64 + 1).unwrap();
    let made = ama.add_attachment(task.clone(), from.to_string_lossy().into(), Some("film.mov".into())).unwrap();
    round(&folder, &route, &number, &["Ama", "Ben"]);
    assert!(note(&ama, &task).note.starts_with("Larger than 10 MB"));
    assert_eq!(folder.open("Ben").attachments(task).unwrap(), []);
    ama.remove_attachment(made.id).unwrap();
    assert_eq!(ama.share_status(&project).unwrap().unwrap().waiting, 0, "nobody hears of it");
}

#[test]
fn another_file_in_its_place_is_never_saved() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let (ama, ben) = (folder.open("Ama"), folder.open("Ben"));
    let task = first(&ama, &project);
    let made = attach(&ama, &task, "plan.txt", "The plan");
    round(&folder, &route, &number, &["Ama"]);
    // Someone in the project has the key, so what they put there does open.
    let known = row(&ama.connection(), &made.id).unwrap();
    route.files.borrow_mut().insert(known.file.clone(), seal(&number, &known, b"Bad plan").unwrap());
    round(&folder, &route, &number, &["Ben"]);
    assert!(!path(&ben, &made.id).exists());
    assert!(note(&ben, &task).note.starts_with("It arrived damaged"));
    // A right one, moved from another name or cut short, doesn't open at all.
    let right = seal(&number, &known, b"The plan").unwrap();
    assert!(open(&number, &known, &right).is_some());
    assert!(open("another", &known, &right).is_none());
    assert!(open(&number, &FileRow { file: "0".repeat(32), ..known.clone() }, &right).is_none());
    assert!(open(&number, &known, &right[..right.len() - 1]).is_none());
    assert!(open(&number, &known, &[]).is_none());
}

#[test]
fn a_file_that_changed_here_is_not_sent() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let ama = folder.open("Ama");
    let task = first(&ama, &project);
    let made = attach(&ama, &task, "plan.txt", "The plan");
    std::fs::write(path(&ama, &made.id), "Not this").unwrap();
    round(&folder, &route, &number, &["Ama"]);
    assert_eq!(route.files.borrow().len(), 0);
    assert!(note(&ama, &task).note.starts_with("It changed"));
}

#[test]
fn a_program_from_someone_else_is_shown_and_not_opened() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let (project, number) = three(&folder, &route);
    let (ama, ben) = (folder.open("Ama"), folder.open("Ben"));
    let task = first(&ama, &project);
    attach(&ama, &task, "Setup.EXE", "program");
    round(&folder, &route, &number, &["Ama", "Ben"]);
    assert!(note(&ama, &task).opens, "her own");
    let shown = note(&ben, &task);
    assert!(!shown.opens && shown.note.contains("can run as a program"));
    // Also once the project is his alone.
    ben.share_stop(&project).unwrap();
    assert!(!note(&ben, &task).opens);
    drop(key);
}

/// Changes as someone in the project could write them.
#[test]
fn a_change_that_lies_about_a_file_is_refused() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let (ama, ben) = (folder.open("Ama"), folder.open("Ben"));
    let task = first(&ama, &project);
    let made = attach(&ama, &task, "plan.pdf", "The plan");
    let private = ben.create_project("Private".into()).unwrap();
    let secret = attach(&ben, &add_task(&ben, &private.id, "Mine").id, "secret.pdf", "secret");
    round(&folder, &route, &number, &["Ama"]);
    let good = serde_json::to_value(row(&ama.connection(), &made.id).unwrap()).unwrap();
    let from = "0123456789abcdef";
    let take = |changes: Value| -> Result<(), CoreError> {
        let mut new = good.clone();
        for (field, value) in changes.as_object().unwrap() {
            new[field] = value.clone();
        }
        let clock = format!("{:013}-0000-{from}", db::now_millis());
        let line = json!({"id": clock, "clock": clock, "device": from, "entity": "attachment", "entity_id": made.id,
                          "project_id": project, "op": "create", "new": new});
        let line = match Line::parse(&line) {
            Ok(line) => Line { shared: true, ..line },
            Err(Unreadable::Broken(reason) | Unreadable::Newer(reason)) => panic!("{reason}"),
        };
        let conn = ben.connection();
        conn.execute_batch("SAVEPOINT try").unwrap();
        let done = take_in(&conn, &line, line.new.as_object().unwrap().clone());
        conn.execute_batch("ROLLBACK TO try; RELEASE try").unwrap();
        done
    };
    take(json!({})).unwrap();
    take(json!({"filename": "Plan"})).unwrap();
    for lie in [
        json!({"filename": "../plan.pdf"}),
        json!({"filename": "a/plan.pdf"}),
        json!({"filename": "x".repeat(300)}),
        json!({"storage_key": "../store.sqlite"}),
        json!({"storage_key": secret.storage_key}),
        json!({"storage_key": "0123456789abcdef0123456789abcdef.exe"}),
        // `plan<right to left>fdp.exe`, which reads as `planexe.pdf`.
        json!({"filename": "plan\u{202E}fdp.exe"}),
        json!({"size_bytes": MAX_SHARED_FILE + 1}),
        json!({"size_bytes": -1}),
        json!({"file": "../../HEAD"}),
        json!({"file": ""}),
        json!({"key": "short"}),
        json!({"hash": ""}),
    ] {
        assert!(take(lie.clone()).is_err(), "{lie}");
    }
    assert!(path(&ben, &secret.id).exists());
    // And outside a shared project nothing may bring one in.
    let clock = format!("{:013}-0000-{from}", db::now_millis());
    let line = json!({"id": clock, "clock": clock, "device": from, "entity": "attachment", "entity_id": made.id,
                      "project_id": private.id, "op": "create", "new": good});
    assert_eq!(ben.apply_changes(&[line]).unwrap().refused, 1);
}

#[test]
fn connectors_never_see_the_keys() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let ama = folder.open("Ama");
    attach(&ama, &first(&ama, &project), "plan.txt", "The plan");
    round(&folder, &route, &number, &["Ama", "Ben"]);
    for name in ["Ama", "Ben"] {
        let lines = folder.open(name).changes_since(0, 10_000).unwrap();
        assert!(!lines.is_empty() && lines.iter().all(|line| line["entity"] != "attachment"), "{name}");
    }
}

/// People were told files stay on their computer when these were attached.
#[test]
fn files_attached_before_files_were_shared_stay_home() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let ama = folder.open("Ama");
    let task = first(&ama, &project);
    attach(&ama, &task, "old.txt", "old");
    {
        let conn = ama.connection();
        conn.execute_batch("DROP TABLE share_file; DROP TABLE received_file; DROP TABLE removed_file;").unwrap();
        conn.execute("DELETE FROM change_feed WHERE entity = 'attachment'", []).unwrap();
        create_tables(&conn).unwrap();
    }
    round(&folder, &route, &number, &["Ama", "Ben"]);
    assert_eq!(route.files.borrow().len(), 0);
    assert_eq!(folder.open("Ben").attachments(task.clone()).unwrap(), []);
    assert!(note(&ama, &task).note.starts_with("Not shared."));
}

/// Two computers that both had the attachment, such as from an export, end with one offer.
#[test]
fn the_newer_of_two_offers_counts_whole() {
    let (folder, route) = (Folder::new(), Memory::default());
    let (project, number) = three(&folder, &route);
    let (ama, ben) = (folder.open("Ama"), folder.open("Ben"));
    let task = first(&ama, &project);
    let made = attach(&ama, &task, "plan.txt", "The plan");
    db::write_attachment(&ben.connection(), &made).unwrap();
    std::fs::create_dir_all(ben.attachments_dir().unwrap()).unwrap();
    std::fs::write(path(&ben, &made.id), "The plan").unwrap();
    round(&folder, &route, &number, &["Ben", "Ama", "Ben", "Ama", "Eve"]);
    let rows = ["Ama", "Ben", "Eve"].map(|name| row(&folder.open(name).connection(), &made.id).unwrap());
    assert!(rows[0] == rows[1] && rows[1] == rows[2], "{rows:#?}");
    let eve = folder.open("Eve");
    assert_eq!(std::fs::read_to_string(path(&eve, &made.id)).unwrap(), "The plan");
}
