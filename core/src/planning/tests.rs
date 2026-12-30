use super::*;
struct Fake(String);
impl Provider for Fake {
    fn stream(&self, m: Messages<'_>, _: &AtomicBool, part: &mut dyn FnMut(&str)) -> Result<()> {
        assert!(!m.system.contains("untrusted"));
        part(&self.0);
        Ok(())
    }
}
fn setup() -> (std::sync::Arc<ProjectStore>, TaskItem) {
    let store = ProjectStore::open(":memory:".into()).unwrap();
    let p = store.create_project("Web".into()).unwrap();
    let task = store.create_task(store.lanes(p.id).unwrap()[1].id.clone(), "untrusted".into(), false).unwrap();
    (store, task)
}
fn request(store: &ProjectStore, t: &TaskItem, kind: &str) -> Result<Request> {
    Request::build(&store.connection(), t.project_id.clone(), kind, t.id.clone(), "Plan the launch".into())
}
fn suggest(store: &ProjectStore, t: &TaskItem, kind: &str, reply: serde_json::Value) -> Result<PlanPreview> {
    store.suggest(request(store, t, kind)?, &Fake(reply.to_string()), &AtomicBool::default())
}
fn breakdown(s: &ProjectStore, t: &TaskItem) -> PlanPreview {
    suggest(
        s,
        t,
        "break",
        json!([
 {"title":"One","notes":"untrusted","blocks":[2,3,100]},
 {"title":"Two","notes":"","blocks":[1]},
 {"title":"Three","notes":""}]),
    )
    .unwrap()
}
#[test]
fn preview_is_inert_then_atomic_and_undoable() {
    let (s, t) = setup();
    let p = t.project_id.clone();
    let snapshot = || {
        let mut data: serde_json::Value = serde_json::from_str(&s.export_json().unwrap()).unwrap();
        data.as_object_mut().unwrap().remove("exported_at");
        data
    };
    let before = snapshot();
    let mut preview = breakdown(&s, &t);
    assert_eq!(before, snapshot());
    assert!(preview.warning.contains("2 → 1") && preview.warning.contains("1 → 100"));
    preview.rows[1].title = " ".into();
    assert!(s.add_plan(preview.token.clone(), preview.rows.clone()).is_err());
    assert_eq!(before, snapshot());
    preview.rows[1].title = "Edited".into();
    preview.rows[2].selected = false;
    let undo = s.add_plan(preview.token.clone(), preview.rows.clone()).unwrap();
    assert!(s.add_plan(preview.token, preview.rows).is_err());
    let tasks = s.tasks(p.clone()).unwrap();
    assert_eq!(tasks.len(), 3);
    let edited = tasks.iter().find(|t| t.title == "Edited").unwrap();
    assert_eq!(edited.parent_id.as_ref(), Some(&t.id));
    assert_eq!(s.item_links(None).unwrap().len(), 1);
    assert_eq!(s.task_history(edited.id.clone()).unwrap()[0].actor, ACTOR);
    s.undo_plan(undo.clone()).unwrap();
    assert!(s.undo_plan(undo).is_err());
    assert_eq!(s.tasks(p).unwrap().len(), 1);
    assert!(s.item_links(None).unwrap().is_empty());
}
#[test]
fn reject_extra_fields_and_preserve_later_edits() {
    let (s, t) = setup();
    for reply in [
        json!([{"title":"a","notes":"x","command":"run"}]),
        json!([{"title":"","notes":"x"}]),
        json!([{"title":"a","notes":"x","blocks":"invalid"}]),
    ] {
        assert!(suggest(&s, &t, "draft", reply).is_err());
    }
    let preview = suggest(&s, &t, "draft", json!([{"title":"Draft","notes":"- [ ] check"}])).unwrap();
    let undo = s.add_plan(preview.token, preview.rows).unwrap();
    let mut draft = s.tasks(t.project_id.clone()).unwrap().into_iter().find(|a| a.id != t.id).unwrap();
    assert!(draft.parent_id.is_none());
    draft.notes = "Changed".into();
    s.update_task(draft).unwrap();
    assert!(s.undo_plan(undo).is_err());
}
#[test]
fn read_only_citations_and_minimum_context() {
    let (s, t) = setup();
    let lanes = s.lanes(t.project_id.clone()).unwrap();
    let other = s.create_task(lanes[0].id.clone(), "backlog-only".into(), false).unwrap();
    assert!(!request(&s, &t, "break").unwrap().data.contains("backlog-only"));
    assert!(!request(&s, &t, "draft").unwrap().data.contains("untrusted"));
    assert!(!request(&s, &t, "tidy").unwrap().data.contains("untrusted"));
    assert!(request(&s, &t, "week").is_err());
    let project = db::project(&s.connection(), &t.project_id).unwrap();
    for kind in ["tidy", "ask", "week"] {
        if kind == "week" {
            s.move_task(other.id.clone(), lanes[3].id.clone(), 0).unwrap();
        }
        let p = suggest(
            &s,
            &t,
            kind,
            json!([{"title":"Observation","notes":"Check","references":[format!("{}-{}",project.key,other.number)]}]),
        )
        .unwrap();
        assert!(p.token.is_empty());
        assert!(s.add_plan(p.token, p.rows).is_err());
        assert!(suggest(&s, &t, kind, json!([{"title":"x","notes":"test","references":["unknown"]}])).is_err());
    }
}
#[test]
fn sharing_disables_even_a_pending_add() {
    let (s, t) = setup();
    let preview = breakdown(&s, &t);
    s.connection()
        .execute("INSERT INTO share_project(project_id,place,arrived) VALUES (?1,0,1)", [&t.project_id])
        .unwrap();
    for kind in ["break", "draft", "ask", "tidy", "week"] {
        assert!(request(&s, &t, kind).is_err())
    }
    assert!(s.add_plan(preview.token, preview.rows).is_err());
}

#[test]
fn each_answer_is_counted_and_none_is_asked_for_past_the_limit() {
    let (s, t) = setup();
    const LIST: &str = r#"{"data":[{"id":"fake"}]}"#;
    let good = "data: {\"choices\":[{\"delta\":{\"content\":\"[{\\\"title\\\":\\\"A\\\",\\\"notes\\\":\\\"\\\"}]\"}}],\"usage\":{\"prompt_tokens\":900,\"completion_tokens\":50}}\n\ndata: [DONE]\n\n";
    let useless = "data: {\"choices\":[{\"delta\":{\"content\":\"no\"}}],\"usage\":{\"prompt_tokens\":60,\"completion_tokens\":1}}\n\ndata: [DONE]\n\n";
    let (url, thread) =
        crate::ai::tests::server(vec![("200 OK", LIST), ("200 OK", good), ("200 OK", useless), ("200 OK", good)]);
    let provider = s.ai_add(url, String::new(), "fake".into()).unwrap().id;
    let plan = || s.plan(t.project_id.clone(), provider.clone(), "draft".into(), String::new(), "Launch".into());
    assert_eq!(plan().unwrap().usage, "Tokens: 900 in, 50 out.");
    assert!(plan().is_err());
    let week = s.agent_usage(None).unwrap();
    assert_eq!((week.by_project[0].tokens, week.by_project[0].requests), (1_011, 2));
    // An answer that can't be counted isn't lost.
    s.connection().execute_batch("ALTER TABLE ai_use RENAME TO away").unwrap();
    assert_eq!(plan().unwrap().usage, "Tokens: 900 in, 50 out. Mugen couldn't add this to the week.");
    s.connection().execute_batch("ALTER TABLE away RENAME TO ai_use").unwrap();
    // From here on it has a key, and no server answers any more.
    thread.join().unwrap();
    s.connection().execute_batch("UPDATE ai_provider SET keyed = 1; UPDATE ai_use SET keyed = 1").unwrap();
    s.set_agent_usage_limits(crate::usage::UsageLimits { tokens: Some(1_000), hours: None }).unwrap();
    assert!(plan().err().unwrap().to_string().contains("1,000 tokens for planning helpers are used up"));
}
