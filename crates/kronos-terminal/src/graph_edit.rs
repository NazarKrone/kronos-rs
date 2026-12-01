// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Editing a preset's graph from the canvas: wiring, unwiring, adding, deleting,
//! tidy layout, and pruning half-wired nodes so the rest still evaluates.
//!
//! Every strategy ends in three fixed cards that are not graph nodes:
//! "All met?" (its inputs are the preset's conditions), "Risk" and "Entry".

use std::collections::{HashMap, HashSet};

use kronos_core::{
    Preset,
    graph::{Node, Op},
};

use crate::nodes::is_bool;

pub const ALL: &str = "__all";
pub const RISK: &str = "__risk";
pub const ENTRY: &str = "__entry";

/// An input port: slot `k` on a graph node, or slot `k` of "All met?".
#[derive(Clone, Debug, PartialEq)]
pub enum Port {
    Node(String, usize),
    All(usize),
}

/// How many input ports a node shows. AND / OR always keep one free slot.
pub fn input_ports(n: &Node) -> usize {
    match n.op.arity() {
        (_, 0) => 0,
        (_, usize::MAX) => n.inputs.iter().filter(|s| !s.is_empty()).count() + 1,
        (_, max) => max,
    }
}

fn find<'a>(p: &'a Preset, id: &str) -> Option<&'a Node> {
    p.graph.nodes.iter().find(|n| n.id == id)
}

/// True when `from` reads `target`, directly or through other nodes.
pub fn depends_on(p: &Preset, from: &str, target: &str) -> bool {
    let mut stack = vec![from.to_string()];
    let mut seen = HashSet::new();
    while let Some(id) = stack.pop() {
        if id == target {
            return true;
        }
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(n) = find(p, &id) {
            stack.extend(n.inputs.iter().filter(|s| !s.is_empty()).cloned());
        }
    }
    false
}

/// Wires the output of `from` into `to`. Refuses cycles and non-boolean conditions.
pub fn connect(p: &mut Preset, from: &str, to: &Port) -> Result<(), String> {
    let src = find(p, from).ok_or("source node is gone")?;
    match to {
        Port::All(k) => {
            if !is_bool(&src.op) {
                return Err("only true / false nodes can feed All met?".into());
            }
            if p.conditions.iter().any(|c| c == from) {
                return Err("already a condition".into());
            }
            let k = (*k).min(p.conditions.len());
            p.conditions.insert(k, from.to_string());
            Ok(())
        }
        Port::Node(id, k) => {
            if id == from || depends_on(p, from, id) {
                return Err("that wire would make a loop".into());
            }
            let n = p
                .graph
                .nodes
                .iter_mut()
                .find(|n| &n.id == id)
                .ok_or("target node is gone")?;
            let (_, max) = n.op.arity();
            if max == usize::MAX {
                n.inputs.retain(|s| !s.is_empty());
                if *k < n.inputs.len() {
                    n.inputs[*k] = from.to_string();
                } else {
                    n.inputs.push(from.to_string());
                }
            } else {
                if *k >= max {
                    return Err("no such input".into());
                }
                n.inputs.resize(max, String::new());
                n.inputs[*k] = from.to_string();
            }
            Ok(())
        }
    }
}

/// Removes the wire going into `to` and returns where it came from.
pub fn detach(p: &mut Preset, to: &Port) -> Option<String> {
    match to {
        Port::All(k) => (*k < p.conditions.len()).then(|| p.conditions.remove(*k)),
        Port::Node(id, k) => {
            let n = p.graph.nodes.iter_mut().find(|n| &n.id == id)?;
            let (_, max) = n.op.arity();
            let src = n.inputs.get(*k).filter(|s| !s.is_empty())?.clone();
            if max == usize::MAX {
                n.inputs.remove(*k);
            } else {
                n.inputs[*k] = String::new();
            }
            Some(src)
        }
    }
}

/// Deletes a node and every wire that touched it.
pub fn delete(p: &mut Preset, id: &str) {
    p.graph.nodes.retain(|n| n.id != id);
    p.conditions.retain(|c| c != id);
    for n in &mut p.graph.nodes {
        let variadic = n.op.arity().1 == usize::MAX;
        if variadic {
            n.inputs.retain(|s| s != id);
        } else {
            for s in n.inputs.iter_mut().filter(|s| *s == id) {
                s.clear();
            }
        }
    }
}

/// An id no node in `p` uses yet, named after the op.
fn fresh_id(p: &Preset, op: &Op) -> String {
    let base = serde_json::to_value(op)
        .ok()
        .and_then(|v| v["op"].as_str().map(str::to_string))
        .unwrap_or_else(|| "node".into());
    (1..)
        .map(|k| format!("{base}_{k}"))
        .find(|c| find(p, c).is_none())
        .expect("unbounded range")
}

/// Adds a node with empty inputs and returns its new id.
pub fn add(p: &mut Preset, op: Op, pos: [f32; 2]) -> String {
    let id = fresh_id(p, &op);
    let (min, max) = op.arity();
    let slots = if max == usize::MAX { 0 } else { min };
    p.graph.nodes.push(Node {
        id: id.clone(),
        op,
        inputs: vec![String::new(); slots],
        label: String::new(),
        pos,
    });
    id
}

/// A copy holding only fully wired nodes, plus the conditions that were cut.
/// Lets every complete node show a live value while one card is half-wired.
pub fn runnable(p: &Preset) -> (Preset, Vec<String>) {
    let mut ok: HashSet<&str> = HashSet::new();
    loop {
        let before = ok.len();
        for n in &p.graph.nodes {
            let (min, max) = n.op.arity();
            let wired = n.inputs.iter().all(|s| !s.is_empty())
                && (min..=max).contains(&n.inputs.len())
                && n.inputs.iter().all(|s| ok.contains(s.as_str()));
            if wired {
                ok.insert(n.id.as_str());
            }
        }
        if ok.len() == before {
            break;
        }
    }
    let mut out = p.clone();
    out.graph.nodes.retain(|n| ok.contains(n.id.as_str()));
    let (kept, cut): (Vec<String>, Vec<String>) = p
        .conditions
        .iter()
        .cloned()
        .partition(|c| ok.contains(c.as_str()));
    out.conditions = kept;
    (out, cut)
}

/// Ids of every node that can influence the entry: reachable backwards from
/// the preset's conditions.
pub fn used_ids(p: &Preset) -> HashSet<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack: Vec<String> = p.conditions.clone();
    while let Some(id) = stack.pop() {
        let Some(n) = find(p, &id) else { continue };
        if seen.insert(id) {
            stack.extend(n.inputs.iter().filter(|s| !s.is_empty()).cloned());
        }
    }
    seen
}

/// How many nodes feed nothing that matters.
pub fn unused_count(p: &Preset) -> usize {
    let used = used_ids(p);
    p.graph
        .nodes
        .iter()
        .filter(|n| !used.contains(&n.id))
        .count()
}

/// Deletes every node that is not reachable from the conditions. Returns how many.
/// Does nothing when no condition is wired, since then every node looks unused.
pub fn remove_unused(p: &mut Preset) -> usize {
    if p.conditions.is_empty() {
        return 0;
    }
    let used = used_ids(p);
    let before = p.graph.nodes.len();
    p.graph.nodes.retain(|n| used.contains(&n.id));
    before - p.graph.nodes.len()
}

/// Copies a node (same op, inputs and label) 30 px down and right.
/// Returns the new id, or `None` when `id` is not a graph node.
pub fn duplicate(p: &mut Preset, id: &str) -> Option<String> {
    let src = find(p, id)?.clone();
    let new_id = fresh_id(p, &src.op);
    p.graph.nodes.push(Node {
        id: new_id.clone(),
        pos: [src.pos[0] + 30.0, src.pos[1] + 30.0],
        ..src
    });
    Some(new_id)
}

const GAP: f32 = 26.0;
const MAX_COL: usize = 10;
const PER_ROW: usize = 4;

struct Placed {
    pos: Vec<[f32; 2]>,
    tallest: f32,
    cols: usize,
}

/// Stacks each layer top-down (wrapping tall layers into sub-columns), centred
/// on the tallest sub-column.
fn place(layers: &[Vec<usize>], hs: &[f32], col_w: f32) -> Placed {
    let stack_h = |col: &[usize]| {
        col.iter().map(|&i| hs[i]).sum::<f32>() + GAP * col.len().saturating_sub(1) as f32
    };
    let tallest = layers
        .iter()
        .flat_map(|l| l.chunks(MAX_COL))
        .map(stack_h)
        .fold(0.0, f32::max);
    let mut pos = vec![[0.0, 0.0]; hs.len()];
    let mut cols = 0;
    for layer in layers {
        for col in layer.chunks(MAX_COL) {
            let mut y = (tallest - stack_h(col)) / 2.0;
            for &i in col {
                pos[i] = [cols as f32 * col_w, y];
                y += hs[i] + GAP;
            }
            cols += 1;
        }
    }
    Placed { pos, tallest, cols }
}

/// Sorts one layer by the mean centre-y of its neighbours (inputs or readers);
/// nodes with no neighbour keep their current y.
fn reorder(layer: &mut [usize], near: &[Vec<usize>], at: &Placed, hs: &[f32]) {
    let centre = |i: usize| at.pos[i][1] + hs[i] / 2.0;
    let key = |i: usize| {
        let ys: Vec<f32> = near[i].iter().map(|&j| centre(j)).collect();
        if ys.is_empty() {
            centre(i)
        } else {
            ys.iter().sum::<f32>() / ys.len() as f32
        }
    };
    let mut keyed: Vec<(usize, f32)> = layer.iter().map(|&i| (i, key(i))).collect();
    keyed.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (slot, (i, _)) in layer.iter_mut().zip(keyed) {
        *slot = i;
    }
}

/// Longest path from a source to each node, computed iteratively (Kahn order).
/// Nodes on a cycle, or fed by one, get a finite depth and the call always ends.
fn layer_depths(inputs: &[Vec<usize>]) -> Vec<usize> {
    let n = inputs.len();
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut waiting: Vec<usize> = vec![0; n];
    for (r, srcs) in inputs.iter().enumerate() {
        for &s in srcs.iter().filter(|&&s| s != r) {
            readers[s].push(r);
            waiting[r] += 1;
        }
    }
    let mut depth = vec![0usize; n];
    let mut queue: Vec<usize> = (0..n).filter(|&k| waiting[k] == 0).collect();
    let mut done = vec![false; n];
    while let Some(k) = queue.pop() {
        done[k] = true;
        for &r in &readers[k] {
            depth[r] = depth[r].max(depth[k] + 1);
            waiting[r] -= 1;
            if waiting[r] == 0 {
                queue.push(r);
            }
        }
    }
    // Cycle members never reach zero: one more than their deepest finished input.
    for k in (0..n).filter(|&k| !done[k]) {
        let below = inputs[k].iter().filter(|&&s| s != k && done[s]);
        depth[k] = below.map(|&s| depth[s] + 1).max().unwrap_or(0);
    }
    depth
}

/// Lays out the nodes that matter in columns by depth (sources on the left),
/// ordered to cut crossings and centred; unused nodes go in a grid below.
/// Returns positions for the three fixed cards, right of the flow.
pub fn tidy(p: &mut Preset, height: impl Fn(&Node) -> f32, col_w: f32) -> [[f32; 2]; 3] {
    let used = used_ids(p);
    let hs: Vec<f32> = p.graph.nodes.iter().map(&height).collect();
    let index: HashMap<&str, usize> = p
        .graph
        .nodes
        .iter()
        .enumerate()
        .map(|(k, n)| (n.id.as_str(), k))
        .collect();
    let inputs: Vec<Vec<usize>> = p
        .graph
        .nodes
        .iter()
        .map(|n| {
            n.inputs
                .iter()
                .filter_map(|s| index.get(s.as_str()).copied())
                .collect()
        })
        .collect();
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); inputs.len()];
    for (r, srcs) in inputs.iter().enumerate() {
        for &s in srcs {
            readers[s].push(r);
        }
    }
    let flow: Vec<usize> = (0..inputs.len())
        .filter(|&k| used.contains(&p.graph.nodes[k].id))
        .collect();

    // Depth of each used node: longest chain of inputs below it.
    let depth = layer_depths(&inputs);
    let n_layers = flow.iter().map(|&k| depth[k] + 1).max().unwrap_or(0);
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); n_layers];
    for &k in &flow {
        layers[depth[k]].push(k);
    }

    // Forward, backward, forward again: each pass re-sorts against fresh positions.
    let mut at = place(&layers, &hs, col_w);
    for c in 1..n_layers {
        reorder(&mut layers[c], &inputs, &at, &hs);
        at = place(&layers, &hs, col_w);
    }
    for c in (0..n_layers.saturating_sub(1)).rev() {
        reorder(&mut layers[c], &readers, &at, &hs);
        at = place(&layers, &hs, col_w);
    }
    for c in 1..n_layers {
        reorder(&mut layers[c], &inputs, &at, &hs);
        at = place(&layers, &hs, col_w);
    }

    let mut final_pos = at.pos.clone();
    // Unused nodes: a tidy grid under the flow.
    let top = at.tallest.max(180.0) + 2.0 * GAP;
    let orphans: Vec<usize> = (0..inputs.len()).filter(|k| !flow.contains(k)).collect();
    let mut y = top;
    for row in orphans.chunks(PER_ROW) {
        for (c, &k) in row.iter().enumerate() {
            final_pos[k] = [c as f32 * col_w, y];
        }
        y += row.iter().map(|&k| hs[k]).fold(0.0, f32::max) + GAP;
    }
    for (n, pos) in p.graph.nodes.iter_mut().zip(final_pos) {
        n.pos = pos;
    }
    let mid = (at.tallest / 2.0 - 60.0).max(0.0);
    let x = at.cols as f32 * col_w;
    [[x, mid], [x + col_w, mid], [x + 2.0 * col_w, mid]]
}

const HISTORY_CAP: usize = 100;

/// True when two presets match in everything the canvas can edit.
fn same(a: &Preset, b: &Preset) -> bool {
    a.graph == b.graph
        && a.conditions == b.conditions
        && a.side == b.side
        && a.exit == b.exit
        && a.risk == b.risk
}

/// Puts the editable parts of `snap` back into `p` (name, coin and interval stay).
fn restore(p: &mut Preset, snap: &Preset) {
    p.graph = snap.graph.clone();
    p.conditions = snap.conditions.clone();
    p.side = snap.side;
    p.exit = snap.exit.clone();
    p.risk = snap.risk.clone();
}

fn push_capped(v: &mut Vec<Preset>, s: Preset) {
    v.push(s);
    if v.len() > HISTORY_CAP {
        v.remove(0);
    }
}

/// Snapshot undo / redo for one preset. Call `begin` before the frame's edits
/// and `end` after; a drag becomes one entry, recorded when it finishes.
#[derive(Default)]
pub struct History {
    undo: Vec<Preset>,
    redo: Vec<Preset>,
    last: Option<Preset>,
    pending: Option<Preset>,
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Start of a frame: an edit made elsewhere since the last frame becomes an entry.
    /// While `dragging`, the change waits as pending and `end` commits it on release.
    pub fn begin(&mut self, cur: &Preset, dragging: bool) {
        match &self.last {
            None => self.last = Some(cur.clone()),
            Some(l) if self.pending.is_none() && !same(l, cur) => {
                let l = l.clone();
                if dragging {
                    self.pending = Some(l);
                } else {
                    self.commit(l);
                }
                self.last = Some(cur.clone());
            }
            _ => {}
        }
    }

    /// Adopts the current state without recording it (automatic layout).
    pub fn rebase(&mut self, cur: &Preset) {
        if self.pending.is_none() {
            self.last = Some(cur.clone());
        }
    }

    /// End of a frame. While `dragging`, changes wait; once it ends they are one entry.
    pub fn end(&mut self, cur: &Preset, dragging: bool) {
        if self.pending.is_none()
            && let Some(l) = self.last.as_ref().filter(|l| !same(l, cur))
        {
            self.pending = Some(l.clone());
        }
        if !dragging
            && let Some(before) = self.pending.take()
            && !same(&before, cur)
        {
            self.commit(before);
        }
        if self.last.as_ref().is_none_or(|l| !same(l, cur)) {
            self.last = Some(cur.clone());
        }
    }

    fn commit(&mut self, before: Preset) {
        push_capped(&mut self.undo, before);
        self.redo.clear();
    }

    /// Steps back. False when there is nothing to undo or a drag is in progress.
    pub fn undo(&mut self, p: &mut Preset) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let Some(snap) = self.undo.pop() else {
            return false;
        };
        push_capped(&mut self.redo, p.clone());
        restore(p, &snap);
        self.last = Some(p.clone());
        true
    }

    pub fn redo(&mut self, p: &mut Preset) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let Some(snap) = self.redo.pop() else {
            return false;
        };
        push_capped(&mut self.undo, p.clone());
        restore(p, &snap);
        self.last = Some(p.clone());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kronos_core::graph::Field;

    fn preset() -> Preset {
        Preset::example_band_reclaim("BTC")
    }

    #[test]
    fn connect_refuses_loops() {
        let mut p = preset();
        let err = connect(&mut p, "rsi_low", &Port::Node("rsi".into(), 0)).unwrap_err();
        assert!(err.contains("loop"));
    }

    #[test]
    fn conditions_must_be_boolean() {
        let mut p = preset();
        assert!(connect(&mut p, "rsi", &Port::All(0)).is_err());
    }

    #[test]
    fn detach_then_reconnect_restores_the_preset() {
        let mut p = preset();
        let before = p.clone();
        let src = detach(&mut p, &Port::Node("rsi".into(), 0)).unwrap();
        assert_eq!(src, "close");
        assert!(p.check().is_err());
        connect(&mut p, &src, &Port::Node("rsi".into(), 0)).unwrap();
        assert_eq!(p, before);
    }

    #[test]
    fn half_wired_node_is_pruned_and_condition_reported() {
        let mut p = preset();
        detach(&mut p, &Port::Node("rsi".into(), 0));
        let (run, cut) = runnable(&p);
        assert!(
            run.graph
                .nodes
                .iter()
                .all(|n| n.id != "rsi" && n.id != "rsi_low")
        );
        assert_eq!(cut, vec!["rsi_low".to_string()]);
        assert!(run.graph.compile().is_ok());
    }

    #[test]
    fn delete_clears_wires_and_conditions() {
        let mut p = preset();
        delete(&mut p, "close");
        assert!(
            !p.graph
                .nodes
                .iter()
                .any(|n| n.inputs.iter().any(|s| s == "close"))
        );
        delete(&mut p, "rsi_low");
        assert!(!p.conditions.iter().any(|c| c == "rsi_low"));
    }

    #[test]
    fn add_makes_unique_ids_and_and_gets_free_slot() {
        let mut p = preset();
        let a = add(
            &mut p,
            Op::Field {
                field: Field::Close,
            },
            [0.0, 0.0],
        );
        let b = add(
            &mut p,
            Op::Field {
                field: Field::Close,
            },
            [0.0, 0.0],
        );
        assert_ne!(a, b);
        let and = add(&mut p, Op::And, [0.0, 0.0]);
        let n = p.graph.nodes.iter().find(|n| n.id == and).unwrap();
        assert_eq!(input_ports(n), 1);
        connect(&mut p, "rsi_low", &Port::Node(and.clone(), 0)).unwrap();
        connect(&mut p, "near_band", &Port::Node(and.clone(), 5)).unwrap();
        let n = p.graph.nodes.iter().find(|n| n.id == and).unwrap();
        assert_eq!(n.inputs, vec!["rsi_low", "near_band"]);
        assert_eq!(input_ports(n), 3);
    }

    #[test]
    fn tidy_on_an_empty_canvas_is_harmless() {
        let mut p = preset();
        p.graph.nodes.clear();
        p.conditions.clear();
        let fixed = tidy(&mut p, |_| 100.0, 250.0);
        assert!(p.graph.nodes.is_empty());
        assert!(fixed.iter().flatten().all(|v| v.is_finite()));
        assert!(
            fixed[0][0] < fixed[1][0] && fixed[1][0] < fixed[2][0],
            "{fixed:?}"
        );
    }

    #[test]
    fn tidy_puts_sources_left_of_their_readers() {
        let mut p = preset();
        tidy(&mut p, |_| 100.0, 250.0);
        let x = |id: &str| p.graph.nodes.iter().find(|n| n.id == id).unwrap().pos[0];
        assert!(x("close") < x("rsi"));
        assert!(x("rsi") < x("rsi_low"));
    }

    fn field(id: &str, inputs: &[&str]) -> Node {
        Node {
            id: id.into(),
            op: Op::Field {
                field: Field::Close,
            },
            inputs: inputs.iter().map(|s| s.to_string()).collect(),
            label: String::new(),
            pos: [0.0, 0.0],
        }
    }

    /// 6 chains of 4, one 14-wide fan-in, 20 loose nodes: 58 nodes.
    fn messy() -> Preset {
        let mut p = preset();
        p.graph.nodes.clear();
        p.conditions.clear();
        for c in 0..6 {
            let (a, b, d, e) = (
                format!("a{c}"),
                format!("b{c}"),
                format!("c{c}"),
                format!("d{c}"),
            );
            p.graph.nodes.push(field(&a, &[]));
            p.graph.nodes.push(field(&b, &[&a]));
            p.graph.nodes.push(field(&d, &[&b]));
            p.graph.nodes.push(field(&e, &[&d]));
            p.conditions.push(e);
        }
        let fan: Vec<String> = (0..14).map(|k| format!("f{k}")).collect();
        for f in &fan {
            p.graph.nodes.push(field(f, &[]));
        }
        let refs: Vec<&str> = fan.iter().map(String::as_str).collect();
        p.graph.nodes.push(field("fan", &refs));
        p.conditions.push("fan".into());
        for k in 0..20 {
            p.graph.nodes.push(field(&format!("loose{k}"), &[]));
        }
        p
    }

    fn pos_of(p: &Preset, id: &str) -> [f32; 2] {
        p.graph.nodes.iter().find(|n| n.id == id).unwrap().pos
    }

    #[test]
    fn tidy_fifty_nodes_no_overlap_orphans_below_sources_left() {
        let mut p = messy();
        assert!(p.graph.nodes.len() >= 50);
        let h = |n: &Node| 80.0 + 20.0 * (n.inputs.len() % 3) as f32;
        let cards = tidy(&mut p, h, 250.0);
        let w = 218.0;
        let nodes = &p.graph.nodes;
        for (i, a) in nodes.iter().enumerate() {
            for b in &nodes[i + 1..] {
                let apart = a.pos[0] + w <= b.pos[0]
                    || b.pos[0] + w <= a.pos[0]
                    || a.pos[1] + h(a) <= b.pos[1]
                    || b.pos[1] + h(b) <= a.pos[1];
                assert!(apart, "{} overlaps {}", a.id, b.id);
            }
        }
        let used = used_ids(&p);
        let flow_bottom = nodes
            .iter()
            .filter(|n| used.contains(&n.id))
            .map(|n| n.pos[1] + h(n))
            .fold(0.0, f32::max);
        for n in nodes.iter().filter(|n| !used.contains(&n.id)) {
            assert!(n.pos[1] >= flow_bottom, "{} is not below the flow", n.id);
        }
        for n in nodes.iter().filter(|n| used.contains(&n.id)) {
            for s in n.inputs.iter().filter(|s| !s.is_empty()) {
                assert!(pos_of(&p, s)[0] < n.pos[0], "{s} not left of {}", n.id);
            }
        }
        let right = nodes
            .iter()
            .filter(|n| used.contains(&n.id))
            .map(|n| n.pos[0])
            .fold(0.0, f32::max);
        assert!(cards[0][0] > right);
    }

    #[test]
    fn tidy_wraps_tall_columns() {
        let mut p = messy();
        tidy(&mut p, |_| 80.0, 250.0);
        let mut xs: Vec<i32> = (0..14)
            .map(|k| pos_of(&p, &format!("f{k}"))[0] as i32)
            .collect();
        xs.sort_unstable();
        xs.dedup();
        assert!(xs.len() >= 2, "14 sources should wrap");
        let tallest = (0..14)
            .map(|k| pos_of(&p, &format!("f{k}"))[1] + 80.0)
            .fold(0.0, f32::max);
        assert!(tallest <= 10.0 * 106.0);
    }

    #[test]
    fn remove_unused_keeps_reachable_only() {
        let mut p = messy();
        let used = used_ids(&p);
        assert_eq!(unused_count(&p), 20);
        assert_eq!(remove_unused(&mut p), 20);
        assert_eq!(p.graph.nodes.len(), used.len());
        assert!(p.graph.nodes.iter().all(|n| used.contains(&n.id)));
        assert_eq!(unused_count(&p), 0);
        assert_eq!(remove_unused(&mut p), 0);
    }

    #[test]
    fn undo_then_redo_restores_the_exact_graph() {
        let mut p = preset();
        let mut h = History::default();
        h.begin(&p, false);
        let v0 = p.clone();
        delete(&mut p, "close");
        h.end(&p, false);
        let v1 = p.clone();
        h.begin(&p, false);
        add(&mut p, Op::And, [1.0, 2.0]);
        h.end(&p, false);
        let v2 = p.clone();
        assert!(h.undo(&mut p));
        assert_eq!(p, v1);
        assert!(h.undo(&mut p));
        assert_eq!(p, v0);
        assert!(!h.undo(&mut p));
        assert!(h.redo(&mut p));
        assert!(h.redo(&mut p));
        assert_eq!(p, v2);
        assert!(!h.redo(&mut p));
    }

    #[test]
    fn a_new_edit_clears_redo_and_a_drag_is_one_entry() {
        let mut p = preset();
        let mut h = History::default();
        h.begin(&p, false);
        for k in 0..5 {
            p.graph.nodes[0].pos = [k as f32 * 10.0 + 1.0, 0.0];
            h.end(&p, true);
            h.begin(&p, false);
        }
        assert!(!h.can_undo(), "nothing recorded mid drag");
        h.end(&p, false);
        assert_eq!(h.undo.len(), 1);
        let moved = p.clone();
        assert!(h.undo(&mut p));
        assert!(h.can_redo());
        h.begin(&p, false);
        delete(&mut p, "close");
        h.end(&p, false);
        assert!(!h.can_redo());
        assert_ne!(p, moved);
    }

    #[test]
    fn a_drag_that_returns_home_records_nothing() {
        let mut p = preset();
        let mut h = History::default();
        h.begin(&p, false);
        let home = p.graph.nodes[0].pos;
        p.graph.nodes[0].pos = [999.0, 999.0];
        h.end(&p, true);
        h.begin(&p, false);
        p.graph.nodes[0].pos = home;
        h.end(&p, false);
        assert!(!h.can_undo());
    }

    #[test]
    fn history_caps_at_one_hundred() {
        let mut p = preset();
        let mut h = History::default();
        h.begin(&p, false);
        for k in 0..130 {
            p.graph.nodes[0].pos = [k as f32 + 1.0, 0.0];
            h.end(&p, false);
            h.begin(&p, false);
        }
        assert_eq!(h.undo.len(), 100);
        let mut n = 0;
        while h.undo(&mut p) {
            n += 1;
        }
        assert_eq!(n, 100);
    }

    #[test]
    fn duplicate_gives_a_unique_id_same_op_and_inputs() {
        let mut p = preset();
        let src = p
            .graph
            .nodes
            .iter()
            .find(|n| n.id == "rsi")
            .unwrap()
            .clone();
        let id = duplicate(&mut p, "rsi").unwrap();
        assert_ne!(id, "rsi");
        assert_eq!(p.graph.nodes.iter().filter(|n| n.id == id).count(), 1);
        let copy = p.graph.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(copy.op, src.op);
        assert_eq!(copy.inputs, src.inputs);
        assert_eq!(copy.label, src.label);
        assert_eq!(copy.pos, [src.pos[0] + 30.0, src.pos[1] + 30.0]);
        let again = duplicate(&mut p, "rsi").unwrap();
        assert_ne!(again, id);
        assert!(duplicate(&mut p, "nope").is_none());
    }

    fn chain_preset(nodes: Vec<Node>, cond: &str) -> Preset {
        let mut p = preset();
        p.graph.nodes = nodes;
        p.conditions = vec![cond.to_string()];
        p
    }

    #[test]
    fn tidy_lays_out_a_hundred_node_chain_in_order() {
        let nodes: Vec<Node> = (0..100)
            .map(|k| {
                let src = if k == 0 {
                    vec![]
                } else {
                    vec![format!("n{}", k - 1)]
                };
                let mut n = field(&format!("n{k}"), &[]);
                n.inputs = src;
                n
            })
            .collect();
        let mut p = chain_preset(nodes, "n99");
        tidy(&mut p, |_| 40.0, 100.0);
        for k in 1..100 {
            assert!(
                p.graph.nodes[k].pos[0] > p.graph.nodes[k - 1].pos[0],
                "node {k}"
            );
        }
    }

    #[test]
    fn tidy_ends_on_a_cycle_with_finite_separate_positions() {
        let nodes = vec![
            field("a", &["c"]),
            field("b", &["a"]),
            field("c", &["b"]),
            field("s", &["s"]),
        ];
        let mut p = chain_preset(nodes, "c");
        tidy(&mut p, |_| 40.0, 100.0);
        for n in &p.graph.nodes {
            assert!(n.pos[0].is_finite() && n.pos[1].is_finite());
        }
        for (i, a) in p.graph.nodes.iter().enumerate() {
            for b in &p.graph.nodes[i + 1..] {
                assert!(a.pos != b.pos, "{} overlaps {}", a.id, b.id);
            }
        }
    }

    #[test]
    fn remove_unused_does_nothing_without_conditions() {
        let mut p = preset();
        p.conditions.clear();
        let before = p.graph.nodes.len();
        assert_eq!(remove_unused(&mut p), 0);
        assert_eq!(p.graph.nodes.len(), before);
    }

    #[test]
    fn a_risk_drag_outside_the_cards_is_one_undo_entry() {
        let mut p = preset();
        let start = p.clone();
        let mut h = History::default();
        h.begin(&p, true);
        h.end(&p, true);
        for k in 1..=10 {
            p.risk.risk_per_trade += 0.0001 * k as f64;
            h.begin(&p, true);
            h.end(&p, true);
        }
        assert!(!h.can_undo(), "nothing recorded mid drag");
        h.begin(&p, false);
        h.end(&p, false);
        assert_eq!(h.undo.len(), 1);
        assert!(h.undo(&mut p));
        assert_eq!(p, start);
    }
}
