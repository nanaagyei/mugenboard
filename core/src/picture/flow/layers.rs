//! Layered layout of one group: each item gets a layer after those that point to it, crossings are
//! cut down by reordering, and lines are straightened by moving items along their layer. "Main" runs
//! from layer to layer, "cross" along one.

/// Between two layers, and between two items of one.
const LAYER_GAP: f64 = 46.0;
const ITEM_GAP: f64 = 26.0;
/// Items and the places where edges pass a layer. More would be slow to draw while typing.
const MAX_CELLS: usize = 2_000;

pub(crate) struct Edge {
    pub from: usize,
    pub to: usize,
    /// The main and cross size of its words.
    pub words: (f64, f64),
}

/// Where an edge bends, from its start, and the middle of its words.
pub(crate) type Bends = (Vec<(f64, f64)>, Option<(f64, f64)>);

pub(crate) struct Layers {
    pub size: (f64, f64),
    pub middles: Vec<(f64, f64)>,
    pub bends: Vec<Bends>,
}

/// An item, or an edge passing a layer.
struct Cell {
    layer: usize,
    main: f64,
    cross: f64,
    middle: f64,
    before: Vec<usize>,
    after: Vec<usize>,
}

pub(crate) fn layers(sizes: &[(f64, f64)], edges: &[Edge]) -> Result<Layers, String> {
    let count = sizes.len();
    let is_back = back_edges(count, edges);
    let ends = |at: usize| {
        let edge = &edges[at];
        if is_back[at] { (edge.to, edge.from) } else { (edge.from, edge.to) }
    };
    let mut layer = layer_of(count, (0..edges.len()).map(ends).collect());
    // Words get a layer between two others to stand in, and so do two edges between the same items,
    // which would lie on each other.
    let is_twin = |at: usize| (0..at).any(|other| ends(other) == ends(at));
    let needs_room = (0..edges.len()).any(|at| edges[at].words.0 > 0.0 || is_twin(at));
    let gap = if needs_room { LAYER_GAP / 2.0 - 4.0 } else { LAYER_GAP };
    if needs_room {
        layer.iter_mut().for_each(|layer| *layer *= 2);
    }

    let mut cells: Vec<Cell> = (0..count)
        .map(|at| Cell {
            layer: layer[at],
            main: sizes[at].0,
            cross: sizes[at].1,
            middle: 0.0,
            before: vec![],
            after: vec![],
        })
        .collect();
    let mut paths = Vec::new();
    for (at, edge) in edges.iter().enumerate() {
        let (from, to) = ends(at);
        let (first, last) = (layer[from], layer[to]);
        let (mut previous, mut path) = (from, Vec::new());
        for passed in first + 1..last {
            let has_words = edge.words.0 > 0.0 && passed == (first + last) / 2;
            let (main, cross) = if has_words { (edge.words.0, edge.words.1 + 8.0) } else { (0.0, 0.0) };
            cells.push(Cell { layer: passed, main, cross, middle: 0.0, before: vec![], after: vec![] });
            if cells.len() > MAX_CELLS {
                return Err("This diagram is too large to draw.".into());
            }
            let cell = cells.len() - 1;
            join(&mut cells, previous, cell);
            path.push((cell, has_words));
            previous = cell;
        }
        join(&mut cells, previous, to);
        paths.push(path);
    }

    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); cells.iter().map(|cell| cell.layer + 1).max().unwrap_or(0)];
    for (at, cell) in cells.iter().enumerate() {
        rows[cell.layer].push(at);
    }
    reorder(&cells, &mut rows);
    straighten(&mut cells, &rows);

    let least = cells.iter().map(|cell| cell.middle - cell.cross / 2.0).fold(f64::INFINITY, f64::min);
    let most = cells.iter().map(|cell| cell.middle + cell.cross / 2.0).fold(f64::NEG_INFINITY, f64::max);
    let mut mains = Vec::new();
    let mut main = 0.0;
    for (at, row) in rows.iter().enumerate() {
        let size = row.iter().map(|cell| cells[*cell].main).fold(0.0, f64::max);
        main += if at == 0 { 0.0 } else { gap };
        mains.push(main + size / 2.0);
        main += size;
    }
    let place = |at: usize| (mains[cells[at].layer], cells[at].middle - least);
    let bends = paths.iter().enumerate().map(|(at, path)| {
        let words = path.iter().find(|(_, has_words)| *has_words).map(|(cell, _)| place(*cell));
        let mut bends: Vec<_> = path.iter().map(|(cell, _)| place(*cell)).collect();
        if is_back[at] {
            bends.reverse();
        }
        (bends, words)
    });
    Ok(Layers {
        size: (main, (most - least).max(0.0)),
        middles: (0..count).map(place).collect(),
        bends: bends.collect(),
    })
}

fn join(cells: &mut [Cell], from: usize, to: usize) {
    cells[from].after.push(to);
    cells[to].before.push(from);
}

/// The edges that lead back to where a walk came from. Turned around, no circle is left.
fn back_edges(count: usize, edges: &[Edge]) -> Vec<bool> {
    let mut outgoing = vec![Vec::new(); count];
    for (at, edge) in edges.iter().enumerate() {
        outgoing[edge.from].push(at);
    }
    let mut is_back = vec![false; edges.len()];
    // 0 not seen, 1 on the walk, 2 done.
    let mut seen = vec![0_u8; count];
    for start in 0..count {
        if seen[start] != 0 {
            continue;
        }
        seen[start] = 1;
        let mut walk = vec![(start, 0)];
        while let Some((item, next)) = walk.last_mut() {
            let Some(edge) = outgoing[*item].get(*next).copied() else {
                seen[*item] = 2;
                walk.pop();
                continue;
            };
            *next += 1;
            let to = edges[edge].to;
            match seen[to] {
                0 => {
                    seen[to] = 1;
                    walk.push((to, 0));
                }
                1 => is_back[edge] = true,
                _ => {}
            }
        }
    }
    is_back
}

/// One layer after the last item that points to it.
fn layer_of(count: usize, edges: Vec<(usize, usize)>) -> Vec<usize> {
    let mut layer = vec![0; count];
    // Without circles this settles after at most `count` rounds.
    for _ in 0..count {
        let mut changed = false;
        for (from, to) in &edges {
            if layer[*to] <= layer[*from] {
                layer[*to] = layer[*from] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    layer
}

/// Puts each cell near the middle of its neighbors, a few times both ways, and keeps the best.
fn reorder(cells: &[Cell], rows: &mut Vec<Vec<usize>>) {
    let mut place = vec![0; cells.len()];
    let number = |rows: &[Vec<usize>], place: &mut Vec<usize>| {
        for row in rows {
            row.iter().enumerate().for_each(|(at, cell)| place[*cell] = at);
        }
    };
    number(rows, &mut place);
    let mut best = (crossings(cells, rows, &place), rows.clone());
    for round in 0..12 {
        if best.0 == 0 {
            break;
        }
        let is_down = round % 2 == 0;
        for step in 0..rows.len() {
            let at = if is_down { step } else { rows.len() - 1 - step };
            let key = |cell: usize| {
                let near = if is_down { &cells[cell].before } else { &cells[cell].after };
                if near.is_empty() {
                    return place[cell] as f64;
                }
                near.iter().map(|other| place[*other] as f64).sum::<f64>() / near.len() as f64
            };
            let mut keyed: Vec<(f64, usize)> = rows[at].iter().map(|cell| (key(*cell), *cell)).collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
            rows[at] = keyed.into_iter().map(|(_, cell)| cell).collect();
            rows[at].iter().enumerate().for_each(|(at, cell)| place[*cell] = at);
        }
        let now = crossings(cells, rows, &place);
        if now < best.0 {
            best = (now, rows.clone());
        }
    }
    *rows = best.1;
}

fn crossings(cells: &[Cell], rows: &[Vec<usize>], place: &[usize]) -> usize {
    let mut count = 0;
    for row in rows {
        let lines: Vec<(usize, usize)> =
            row.iter().flat_map(|cell| cells[*cell].after.iter().map(|to| (place[*cell], place[*to]))).collect();
        for (at, a) in lines.iter().enumerate() {
            count += lines[at + 1..].iter().filter(|b| (a.0 < b.0 && a.1 > b.1) || (a.0 > b.0 && a.1 < b.1)).count();
        }
    }
    count
}

/// Moves each cell towards the middle of its neighbors as far as the others in its layer let it.
fn straighten(cells: &mut [Cell], rows: &[Vec<usize>]) {
    for row in rows {
        let wanted: Vec<f64> = vec![0.0; row.len()];
        settle(cells, row, &wanted);
    }
    for round in 0..14 {
        let is_down = round % 2 == 0;
        for step in 0..rows.len() {
            let row = &rows[if is_down { step } else { rows.len() - 1 - step }];
            let wanted: Vec<f64> = row
                .iter()
                .map(|cell| {
                    let cell = &cells[*cell];
                    let near = if is_down { &cell.before } else { &cell.after };
                    if near.is_empty() {
                        return cell.middle;
                    }
                    near.iter().map(|other| cells[*other].middle).sum::<f64>() / near.len() as f64
                })
                .collect();
            settle(cells, row, &wanted);
        }
    }
}

/// The places nearest to `wanted` that keep the order and the gaps: those that would overlap stand
/// together around the middle of what they want.
fn settle(cells: &mut [Cell], row: &[usize], wanted: &[f64]) {
    let mut offsets = Vec::with_capacity(row.len());
    let mut offset = 0.0;
    for (at, cell) in row.iter().enumerate() {
        if at > 0 {
            offset += (cells[row[at - 1]].cross + cells[*cell].cross) / 2.0 + ITEM_GAP;
        }
        offsets.push(offset);
    }
    // Blocks of cells that touch: the sum of their wishes, and how many they are.
    let mut blocks: Vec<(f64, usize)> = Vec::new();
    for (at, wish) in wanted.iter().enumerate() {
        blocks.push((wish - offsets[at], 1));
        while let [.., (a, m), (b, n)] = blocks[..]
            && a / m as f64 > b / n as f64
        {
            blocks.truncate(blocks.len() - 2);
            blocks.push((a + b, m + n));
        }
    }
    let starts = blocks.iter().flat_map(|(sum, count)| std::iter::repeat_n(sum / *count as f64, *count));
    for ((cell, start), offset) in row.iter().zip(starts).zip(&offsets) {
        cells[*cell].middle = start + offset;
    }
}
