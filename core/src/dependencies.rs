//! Project tasks on the shared canvas. Positions are one field, so concurrent
//! moves can never leave x from one person and y from another.
use crate::{
    CoreError, LinkKind, ProjectStore, TaskItem, TaskStatus,
    canvas::{Action, Canvas, CanvasBox, CanvasFrame, Edge, H, W},
    db,
    picture::flow::layers,
};
use rusqlite::{Connection, params};
use std::collections::{HashMap, VecDeque};

pub(crate) fn create_table(c: &Connection) -> Result<(), CoreError> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS map_position(task_id TEXT PRIMARY KEY REFERENCES task(id) ON DELETE CASCADE,x INTEGER NOT NULL,y INTEGER NOT NULL)")?;
    Ok(())
}
pub(crate) fn write_position(c: &Connection, t: &TaskItem) -> Result<(), CoreError> {
    if let Some(p) = t.map_position {
        if p.x.unsigned_abs() > 1_000_000 || p.y.unsigned_abs() > 1_000_000 {
            return Err(CoreError::invalid("Move the card closer to the board."));
        }
        c.prepare_cached(
            "INSERT INTO map_position VALUES(?1,?2,?3) ON CONFLICT(task_id) DO UPDATE SET x=excluded.x,y=excluded.y",
        )?
        .execute(params![t.id, p.x, p.y])?;
    } else {
        c.prepare_cached("DELETE FROM map_position WHERE task_id=?1")?.execute([&t.id])?;
    }
    Ok(())
}

fn load(c: &Connection, pid: &str, map: &mut Canvas) -> Result<(), CoreError> {
    let project = db::project(c, pid)?;
    let mut tasks = db::tasks_in_project(c, pid)?;
    tasks.sort_by_key(|t| t.number);
    let indices: HashMap<_, _> = tasks.iter().enumerate().map(|(i, t)| (&t.id, i)).collect();
    let mut edges = Vec::new();
    for link in db::item_links(c, None)? {
        let Some(&from) = indices.get(&link.source_item) else { continue };
        let Some(&to) = link.target_item.as_ref().and_then(|id| indices.get(id)) else { continue };
        edges.push(Edge { from, to, directed: link.kind == LinkKind::Blocks, highlighted: false, id: link.id });
    }
    let mut nodes = tasks
        .iter()
        .map(|t| CanvasBox {
            id: t.id.clone(),
            title: t.title.clone(),
            caption: format!("{}-{} · {}", project.key, t.number, t.status.label()),
            dim: t.status == TaskStatus::Done,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    layout(&mut nodes, &mut edges);
    for (node, t) in nodes.iter_mut().zip(tasks) {
        if let Some(p) = t.map_position {
            node.x = p.x.into();
            node.y = p.y.into();
        }
    }
    if map.key != pid {
        *map = Canvas::default();
        map.zoom = 1.;
        map.key = pid.into();
    }
    let index = |i: usize| map.nodes.get(i).and_then(|old| nodes.iter().position(|n| n.id == old.id));
    let source = map.source.and_then(index);
    map.selected = index(map.selected).unwrap_or_default();
    map.source = source;
    map.nodes = nodes;
    map.edges = edges;
    Ok(())
}

fn layout(nodes: &mut [CanvasBox], edges: &mut [Edge]) {
    let n = nodes.len();
    if n == 0 {
        return;
    }
    let mut outgoing = vec![Vec::new(); n];
    let mut incoming = vec![0; n];
    let mut arrows = Vec::new();
    for (i, e) in edges.iter().enumerate().filter(|(_, e)| e.directed) {
        arrows.push(layers::Edge { from: e.from, to: e.to, words: (0., 0.) });
        outgoing[e.from].push(i);
        incoming[e.to] += 1;
    }
    let mut ready = (0..n).filter(|&i| incoming[i] == 0).collect::<VecDeque<_>>();
    let mut length = vec![0; n];
    let mut layer = vec![0usize; n];
    let mut previous = vec![None; n];
    while let Some(i) = ready.pop_front() {
        for &id in &outgoing[i] {
            let j = edges[id].to;
            layer[j] = layer[j].max(layer[i] + 1);
            if !nodes[i].dim && !nodes[j].dim && length[i] + 1 > length[j] {
                length[j] = length[i] + 1;
                previous[j] = Some(id);
            }
            incoming[j] -= 1;
            if incoming[j] == 0 {
                ready.push_back(j);
            }
        }
    }
    if let Some(mut i) = (0..n).max_by_key(|&i| length[i]) {
        while let Some(id) = previous[i] {
            nodes[i].highlighted = true;
            edges[id].highlighted = true;
            i = edges[id].from;
            nodes[i].highlighted = true;
        }
    }
    // Large or very dense boards can exceed the note renderer's cell budget.
    let arranged =
        if n <= 1500 && arrows.len() <= 2000 { layers::layers(&vec![(W, H); n], &arrows).ok() } else { None };
    let mut rows = vec![0; n];
    for (i, node) in nodes.iter_mut().enumerate() {
        let col = layer[i];
        let (x, y) = arranged
            .as_ref()
            .map(|l| l.middles[i])
            .unwrap_or((col as f64 * (W + 46.) + W / 2., rows[col] as f64 * (H + 26.) + H / 2.));
        rows[col] += 1;
        node.x = (x - W / 2. + 30.).round();
        node.y = (y - H / 2. + 30.).round();
    }
}

fn mermaid(map: &Canvas) -> String {
    use std::fmt::Write;
    let mut out = String::from("flowchart LR\n");
    for (i, n) in map.nodes.iter().enumerate() {
        let text = format!("{} · {}", n.caption, n.title)
            .chars()
            .map(|c| match c {
                '"' | '#' | '<' | '>' | '&' | '[' | ']' | '\\' | '`' | '%' => format!("#{};", c as u32),
                c if c.is_control() => " ".into(),
                _ => c.to_string(),
            })
            .collect::<String>();
        let _ = writeln!(out, "  n{i}[\"{text}\"]");
    }
    for e in &map.edges {
        let _ = writeln!(out, "  n{} {} n{}", e.from, if e.directed { "-->" } else { "---" }, e.to);
    }
    out
}

pub(crate) fn report(store: &ProjectStore, pid: &str) -> Result<serde_json::Value, CoreError> {
    let mut map = Canvas::default();
    load(&store.connection(), pid, &mut map)?;
    let mut chain = Vec::new();
    let mut at = map
        .nodes
        .iter()
        .enumerate()
        .position(|(i, n)| n.highlighted && !map.edges.iter().any(|e| e.highlighted && e.to == i));
    while let Some(i) = at {
        chain.push(map.nodes[i].caption.split_whitespace().next().unwrap_or_default());
        at = map.edges.iter().find(|e| e.highlighted && e.from == i).map(|e| e.to);
    }
    Ok(serde_json::json!({"mermaid":mermaid(&map),"longest_chain":chain}))
}

#[uniffi::export]
impl ProjectStore {
    /// Reload on board changes. During a gesture only the visible frame crosses the bridge.
    pub fn dependencies(
        &self,
        project_id: String,
        action: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<CanvasFrame, CoreError> {
        let mut map = self.canvas.lock().unwrap_or_else(|e| e.into_inner());
        if map.key != project_id || action == "load" {
            load(&self.connection(), &project_id, &mut map)?;
        }
        let mut changed = false;
        if action == "tidy" {
            let mut c = self.connection();
            let tx = db::write(&mut c)?;
            for mut t in db::tasks_in_project(&tx, &project_id)? {
                if t.map_position.take().is_some() {
                    db::upsert_task(&tx, &t)?;
                }
            }
            tx.commit()?;
            *map = Canvas::default();
            changed = true;
        } else if let Some(num) = action.strip_prefix("remove-").and_then(|s| s.parse::<usize>().ok()) {
            let e = map
                .edges
                .iter()
                .filter(|e| e.from == map.selected || e.to == map.selected)
                .nth(num)
                .ok_or_else(|| CoreError::invalid("Select a link."))?;
            self.delete_item_link(e.id.clone())?;
            changed = true;
        } else {
            match map.navigate(&action, x, y, width, height) {
                Action::Connect(from, to) => {
                    self.create_item_link(
                        map.nodes[from].id.clone(),
                        LinkKind::Blocks,
                        Some(map.nodes[to].id.clone()),
                        None,
                    )?;
                    changed = true;
                }
                Action::Place(i, p) => {
                    let mut c = self.connection();
                    let tx = db::write(&mut c)?;
                    let mut task = db::task(&tx, &map.nodes[i].id)?;
                    if task.project_id != project_id {
                        return Err(CoreError::invalid("This task moved."));
                    }
                    task.map_position = Some(p);
                    db::upsert_task(&tx, &task)?;
                    tx.commit()?;
                    map.nodes[i].x = p.x.into();
                    map.nodes[i].y = p.y.into();
                }
                Action::None => {}
            }
        }
        if changed {
            load(&self.connection(), &project_id, &mut map)?;
        }
        let mut frame = map.frame(width, height);
        if action == "copy" {
            frame.text = mermaid(&map);
        }
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Position;
    use std::time::Instant;
    fn frame(s: &ProjectStore, p: &str, op: &str, x: f64, y: f64) -> CanvasFrame {
        s.dependencies(p.into(), op.into(), x, y, 1000., 700.).unwrap()
    }
    #[test]
    fn canvas_actions_and_mermaid() {
        let s = ProjectStore::open(":memory:".into()).unwrap();
        let p = s.create_project("Web".into()).unwrap().id;
        let lane = s.lanes(p.clone()).unwrap()[1].id.clone();
        for title in ["Design", "Build", "Launch\"]\nclick n1"] {
            s.create_task(lane.clone(), title.into(), false).unwrap();
        }
        let run = |op| frame(&s, &p, op, 0., 0.);
        let a = run("load").boxes[0].clone();
        frame(&s, &p, "press", a.x + 2., a.y + 2.);
        frame(&s, &p, "drag", 72., 82.);
        frame(&s, &p, "release", 72., 82.);
        assert_eq!(s.task(a.id.clone()).unwrap().unwrap().map_position, Some(Position { x: 70, y: 80 }));
        assert_eq!(run("load").boxes[0].x, 70.);
        run("tidy");
        assert_eq!(s.task(a.id).unwrap().unwrap().map_position, None);
        let nodes = run("load").boxes;
        frame(&s, &p, "press", nodes[0].x + 185., nodes[0].y + 25.);
        frame(&s, &p, "release", nodes[1].x + 4., nodes[1].y + 15.);
        run("next");
        run("link");
        run("next");
        run("connect");
        let f = run("copy");
        let report = crate::agent::call(&s, "dependencies", &serde_json::json!({"project":"WEB"})).unwrap();
        assert_eq!(report["longest_chain"], serde_json::json!(["WEB-1", "WEB-2", "WEB-3"]));
        assert_eq!(report["mermaid"], f.text);
        assert_eq!(f.lines.iter().filter(|l| l.highlighted).count(), 2);
        assert!(f.text.contains("n0 --> n1") && !f.text.contains("\nclick"));
        assert!(f.boxes.windows(2).all(|w| w[0].x < w[1].x));
        s.set_task_status(nodes[1].id.clone(), TaskStatus::Done).unwrap();
        assert!(run("load").lines.iter().all(|l| !l.highlighted));
        assert_eq!(run("remove-0").lines.len(), 1);
        assert!(run("in").zoom > 1.);
        assert_eq!(run("out").zoom, 1.);
    }
    #[test]
    fn five_hundred_cards() {
        let mut nodes = (0..500)
            .map(|i| CanvasBox {
                caption: format!("WEB-{i}"),
                title: "A task on the board".into(),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let mut edges = (1..500)
            .map(|i| Edge { from: i - 1, to: i, directed: true, highlighted: false, id: i.to_string() })
            .collect::<Vec<_>>();
        let start = Instant::now();
        layout(&mut nodes, &mut edges);
        let mut map = Canvas { nodes, edges, zoom: 1., ..Default::default() };
        let build = start.elapsed();
        let start = Instant::now();
        let mut max = 0;
        for i in 0..1000 {
            map.left = i as f64 * 100.;
            let frame = map.frame(1280., 800.);
            max = max.max(frame.boxes.len());
            std::hint::black_box(serde_json::to_vec(&frame).unwrap());
        }
        eprintln!("500 cards: layout {build:?}, 1000 frames including JSON {:?}, max visible {max}", start.elapsed());
        assert!((5..=7).contains(&max));
        assert!(map.edges.iter().all(|l| l.highlighted));
    }
}
