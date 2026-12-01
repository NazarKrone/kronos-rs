// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The builder canvas. Cards for every graph node plus the fixed chain
//! (All met? -> Risk -> Entry), dashed wires, drag-to-wire ports, inline
//! parameter editing, a minimap and zoom controls. Pan and zoom come from
//! egui's `Scene`, so all card geometry here is in scene coordinates.

use std::collections::HashMap;

use eframe::egui::{
    self, Align, Align2, Area, Color32, CornerRadius, DragValue, FontFamily, FontId, Id, Key,
    Layout, Modifiers, Order, Pos2, Rect, Scene, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder,
    Vec2, emath::TSTransform, epaint::CubicBezierShape,
};
use kronos_core::{Outputs, Preset, Side, graph::Op};

use crate::graph_edit::{self as edit, ALL, ENTRY, History, Port, RISK};
use crate::icons::{self, Icon};
use crate::nodes::{self, Category};
use crate::{fmt, theme::*};

pub const NODE_W: f32 = 218.0;
const HEAD: f32 = 34.0;
const ROW: f32 = 20.0;
const FOOT: f32 = 28.0;
const COL_W: f32 = 262.0;
const PORT_STEP: f32 = 14.0;
const CARD: Color32 = Color32::from_rgb(0x16, 0x1A, 0x21);
const WIRE: Color32 = Color32::from_rgb(0x8A, 0x93, 0xA3);

/// What the canvas needs to show live values.
pub struct Live<'a> {
    pub outputs: Option<&'a Outputs>,
    pub i: usize,
    pub met: usize,
    pub signal: bool,
    pub market: String,
    pub error: Option<&'a str>,
    /// The message is a hint for an unfinished strategy, not an error.
    pub hint: bool,
    pub flow: crate::flow_history::FlowFrom,
}

pub struct GraphView {
    scene_rect: Rect,
    pub selected: Option<String>,
    /// Source node of the wire being dragged.
    wiring: Option<String>,
    /// Fixed-card positions per preset name.
    chain: HashMap<String, [[f32; 2]; 3]>,
    shown: Option<String>,
    /// Set to re-fit the view on the next frame.
    pub fit: bool,
    pub tidy: bool,
    /// Undo / redo per preset name.
    histories: HashMap<String, History>,
    /// Screen positions of ports and cards from the last frame, for UI tests.
    #[cfg(test)]
    pub probes: HashMap<String, Pos2>,
}

impl Default for GraphView {
    fn default() -> Self {
        Self {
            // Rect::ZERO makes Scene fit the contents on the first frame.
            scene_rect: Rect::ZERO,
            selected: None,
            wiring: None,
            chain: HashMap::new(),
            shown: None,
            fit: false,
            tidy: false,
            histories: HashMap::new(),
            #[cfg(test)]
            probes: HashMap::new(),
        }
    }
}

impl GraphView {
    /// Center of what is on screen, in canvas coordinates (new nodes land here).
    pub fn view_center(&self) -> Pos2 {
        if self.scene_rect.is_positive() {
            self.scene_rect.center()
        } else {
            Pos2::new(300.0, 200.0)
        }
    }

    /// Keeps fixed-card positions when a preset is renamed.
    pub fn rename(&mut self, old: &str, new: &str) {
        if let Some(pos) = self.chain.remove(old) {
            self.chain.insert(new.to_string(), pos);
        }
        if let Some(h) = self.histories.remove(old) {
            self.histories.insert(new.to_string(), h);
        }
        if self.shown.as_deref() == Some(old) {
            self.shown = Some(new.to_string());
        }
    }
}

#[derive(Default)]
pub struct Changes {
    pub structure: bool,
    pub log: Option<String>,
}

#[derive(Clone, Copy)]
enum Syn {
    RiskPct,
    MaxLev,
    MaxNotional,
    DailyStopPct,
    Cooldown,
    StopAtr,
    TargetAtr,
    MaxBars,
}

impl Syn {
    fn label(self) -> &'static str {
        match self {
            Syn::RiskPct => "Risk / trade %",
            Syn::MaxLev => "Max leverage",
            Syn::MaxNotional => "Max notional $",
            Syn::DailyStopPct => "Daily stop %",
            Syn::Cooldown => "Cooldown bars",
            Syn::StopAtr => "Stop ATR",
            Syn::TargetAtr => "Target ATR",
            Syn::MaxBars => "Max bars",
        }
    }

    /// (value, min, max, speed, decimals)
    fn get(self, p: &Preset) -> (f64, f64, f64, f64, usize) {
        match self {
            Syn::RiskPct => (p.risk.risk_per_trade * 100.0, 0.05, 5.0, 0.01, 2),
            Syn::MaxLev => (p.risk.max_leverage, 1.0, 50.0, 0.1, 1),
            Syn::MaxNotional => (p.risk.max_notional_usd, 10.0, 1e7, 50.0, 0),
            Syn::DailyStopPct => (p.risk.daily_loss_stop * 100.0, 0.5, 100.0, 0.1, 1),
            Syn::Cooldown => (p.risk.cooldown_bars as f64, 0.0, 1_000.0, 0.1, 0),
            Syn::StopAtr => (p.exit.stop_atr, 0.1, 10.0, 0.05, 2),
            Syn::TargetAtr => (p.exit.target_atr, 0.1, 20.0, 0.05, 2),
            Syn::MaxBars => (p.exit.max_bars as f64, 1.0, 5_000.0, 0.5, 0),
        }
    }

    fn set(self, p: &mut Preset, v: f64) {
        let u = v.round().max(0.0) as usize;
        match self {
            Syn::RiskPct => p.risk.risk_per_trade = v / 100.0,
            Syn::MaxLev => p.risk.max_leverage = v,
            Syn::MaxNotional => p.risk.max_notional_usd = v,
            Syn::DailyStopPct => p.risk.daily_loss_stop = v / 100.0,
            Syn::Cooldown => p.risk.cooldown_bars = u,
            Syn::StopAtr => p.exit.stop_atr = v,
            Syn::TargetAtr => p.exit.target_atr = v,
            Syn::MaxBars => p.exit.max_bars = u.max(1),
        }
    }
}

enum Val {
    Text(String, Color32),
    Param(usize),
    Field,
    Side,
    Syn(Syn),
}

struct Row {
    label: String,
    val: Val,
}

struct Card {
    id: String,
    title: String,
    cat: Category,
    rect: Rect,
    rows: Vec<Row>,
    ports: usize,
    /// Ports line up with the first rows (A / B inputs) instead of stacking under the title.
    port_rows: bool,
    output: bool,
    foot: (String, Color32),
    help: String,
}

impl Card {
    fn in_port(&self, k: usize) -> Pos2 {
        let y = if self.port_rows {
            self.rect.top() + HEAD + 6.0 + k as f32 * ROW + ROW / 2.0
        } else {
            self.rect.top() + HEAD / 2.0 + k as f32 * PORT_STEP
        };
        Pos2::new(self.rect.left(), y)
    }

    fn out_port(&self) -> Pos2 {
        Pos2::new(self.rect.right(), self.rect.top() + HEAD / 2.0)
    }

    fn port(&self, k: usize) -> Port {
        if self.id == ALL {
            Port::All(k)
        } else {
            Port::Node(self.id.clone(), k)
        }
    }
}

fn height(rows: usize, ports: usize, port_rows: bool) -> f32 {
    let body = if rows > 0 {
        6.0 + rows as f32 * ROW + 2.0
    } else {
        0.0
    };
    let h = HEAD + body + FOOT;
    if port_rows {
        h
    } else {
        h.max(HEAD / 2.0 + ports as f32 * PORT_STEP + 12.0)
    }
}

fn title_of(p: &Preset, id: &str) -> String {
    p.graph.nodes.iter().find(|n| n.id == id).map_or_else(
        || id.to_string(),
        |n| {
            if n.label.is_empty() {
                nodes::auto_title(&n.op)
            } else {
                n.label.clone()
            }
        },
    )
}

fn value_text(op: &Op, v: Option<f64>) -> (String, Color32) {
    match v {
        Some(x) if x.is_finite() && nodes::is_bool(op) => {
            if x > 0.5 {
                ("true".into(), GREEN)
            } else {
                ("false".into(), MUTED)
            }
        }
        Some(x) if x.is_finite() => (fmt::px(x), TEXT),
        Some(_) => ("warming up".into(), DIM),
        None => ("not wired".into(), DIM),
    }
}

fn node_card(p: &Preset, n: &kronos_core::graph::Node, live: &Live) -> Card {
    let cat = nodes::category(&n.op);
    let mut rows = Vec::new();
    // Fixed 2 or 3 input nodes name their ports A, B (and C).
    let named = match n.op.arity() {
        (a, b) if a == b && (2..=3).contains(&a) => a,
        _ => 0,
    };
    if named > 0 {
        for (k, name) in ["A", "B", "C"].into_iter().take(named).enumerate() {
            let val = match n.inputs.get(k).filter(|s| !s.is_empty()) {
                Some(src) => Val::Text(title_of(p, src), TEXT),
                None => Val::Text("drop a wire".into(), DIM),
            };
            rows.push(Row {
                label: name.into(),
                val,
            });
        }
    }
    for (label, v) in nodes::info_rows(&n.op, live.flow) {
        let val = if matches!(n.op, Op::Field { .. }) {
            Val::Field
        } else {
            Val::Text(v, TEXT)
        };
        rows.push(Row {
            label: label.into(),
            val,
        });
    }
    if cat == Category::Data && !matches!(n.op, Op::Const { .. }) {
        rows.push(Row {
            label: "Market".into(),
            val: Val::Text(live.market.clone(), TEXT),
        });
    }
    for (k, prm) in nodes::params(&n.op).iter().enumerate() {
        rows.push(Row {
            label: prm.label.into(),
            val: Val::Param(k),
        });
    }
    let ports = edit::input_ports(n);
    let v = live
        .outputs
        .and_then(|o| o.get(&n.id))
        .and_then(|s| s.get(live.i))
        .copied();
    let rect = Rect::from_min_size(
        Pos2::new(n.pos[0], n.pos[1]),
        Vec2::new(NODE_W, height(rows.len(), ports, named > 0)),
    );
    Card {
        id: n.id.clone(),
        title: title_of(p, &n.id),
        cat,
        rect,
        rows,
        ports,
        port_rows: named > 0,
        output: true,
        foot: value_text(&n.op, v),
        help: nodes::help(&n.op).to_string(),
    }
}

fn chain_cards(p: &Preset, pos: [[f32; 2]; 3], live: &Live) -> [Card; 3] {
    let n = p.conditions.len();
    let syn = |s: Syn| Row {
        label: s.label().into(),
        val: Val::Syn(s),
    };
    let rect = |k: usize, rows: usize, ports: usize| {
        Rect::from_min_size(
            Pos2::new(pos[k][0], pos[k][1]),
            Vec2::new(NODE_W, height(rows, ports, false)),
        )
    };
    let met_color = if live.signal { GREEN } else { MUTED };
    let all_rows = vec![Row {
        label: "Needs".into(),
        val: Val::Text(format!("all {n}"), TEXT),
    }];
    let risk_rows = vec![
        syn(Syn::RiskPct),
        syn(Syn::MaxLev),
        syn(Syn::MaxNotional),
        syn(Syn::DailyStopPct),
        syn(Syn::Cooldown),
    ];
    let entry_rows = vec![
        Row {
            label: "Side".into(),
            val: Val::Side,
        },
        Row {
            label: "Market".into(),
            val: Val::Text(live.market.clone(), TEXT),
        },
        syn(Syn::StopAtr),
        syn(Syn::TargetAtr),
        syn(Syn::MaxBars),
    ];
    [
        Card {
            id: ALL.into(),
            title: "All met?".into(),
            cat: Category::Logic,
            rect: rect(0, all_rows.len(), n + 1),
            rows: all_rows,
            ports: n + 1,
            port_rows: false,
            output: true,
            foot: (format!("{} of {n}", live.met), met_color),
            help: "Fires when every wired condition is true on a closed candle.".into(),
        },
        Card {
            id: RISK.into(),
            title: "Risk".into(),
            cat: Category::Risk,
            rect: rect(1, risk_rows.len(), 1),
            rows: risk_rows,
            ports: 1,
            port_rows: false,
            output: true,
            foot: (String::new(), MUTED),
            help: "Sizes each entry so a stop-out loses the set risk, fees included.".into(),
        },
        Card {
            id: ENTRY.into(),
            title: "Entry".into(),
            cat: Category::Action,
            rect: rect(2, entry_rows.len(), 1),
            rows: entry_rows,
            ports: 1,
            port_rows: false,
            output: false,
            foot: if live.signal {
                ("fires now".into(), GREEN)
            } else {
                ("waiting".into(), MUTED)
            },
            help: "Paper entry at the next candle's open with an ATR stop and target.".into(),
        },
    ]
}

fn wire(painter: &egui::Painter, a: Pos2, b: Pos2, color: Color32) {
    let pts: Vec<Pos2> = if b.x - a.x > 36.0 {
        // Turn down just before the target, like a bus into its column.
        let mx = (b.x - 20.0).max(a.x + 20.0);
        vec![a, Pos2::new(mx, a.y), Pos2::new(mx, b.y), b]
    } else {
        let bend = ((a.x - b.x).abs() * 0.5).max(60.0);
        CubicBezierShape::from_points_stroke(
            [a, a + Vec2::new(bend, 0.0), b - Vec2::new(bend, 0.0), b],
            false,
            Color32::TRANSPARENT,
            Stroke::NONE,
        )
        .flatten(Some(0.5))
    };
    painter.extend(Shape::dashed_line(&pts, Stroke::new(1.3, color), 5.0, 4.0));
}

fn port_dot(painter: &egui::Painter, at: Pos2, color: Option<Color32>) {
    match color {
        Some(c) => {
            painter.circle_filled(at, 3.6, c);
        }
        None => {
            painter.circle_filled(at, 3.6, CARD);
            painter.circle_stroke(at, 3.6, Stroke::new(1.2, DIM));
        }
    }
}

/// Lays out cards that would overlap, and remembers fixed-card positions per preset.
fn ensure_layout(view: &mut GraphView, p: &mut Preset, live: &Live) {
    let fresh = view.shown.as_deref() != Some(p.name.as_str());
    if fresh {
        view.shown = Some(p.name.clone());
        view.fit = true;
        view.selected = None;
        view.wiring = None;
    }
    let rects: Vec<Rect> = p
        .graph
        .nodes
        .iter()
        .map(|n| node_card(p, n, live).rect)
        .collect();
    let overlap = rects.iter().enumerate().any(|(a, ra)| {
        rects[a + 1..]
            .iter()
            .any(|rb| ra.expand(4.0).intersects(*rb))
    });
    if view.tidy || (fresh && overlap) || !view.chain.contains_key(&p.name) {
        let heights: HashMap<String, f32> = p
            .graph
            .nodes
            .iter()
            .map(|n| (n.id.clone(), node_card(p, n, live).rect.height()))
            .collect();
        let chain = if view.tidy || overlap {
            edit::tidy(p, |n| heights.get(&n.id).copied().unwrap_or(100.0), COL_W)
        } else {
            let right = p.graph.nodes.iter().map(|n| n.pos[0]).fold(0.0, f32::max) + COL_W;
            let mid = p.graph.nodes.iter().map(|n| n.pos[1]).sum::<f32>()
                / p.graph.nodes.len().max(1) as f32;
            [
                [right, mid],
                [right + COL_W, mid],
                [right + 2.0 * COL_W, mid],
            ]
        };
        view.chain.insert(p.name.clone(), chain);
        view.fit |= view.tidy;
        view.tidy = false;
    }
}

fn bounds(cards: &[Card]) -> Rect {
    cards.iter().fold(Rect::NOTHING, |r, c| r.union(c.rect))
}

/// Draws the canvas into `ui` and applies any edits to `p`.
pub fn show(ui: &mut Ui, view: &mut GraphView, p: &mut Preset, live: &Live) -> Changes {
    let mut out = Changes::default();
    let dragging = ui.input(|i| i.pointer.any_down());
    view.histories
        .entry(p.name.clone())
        .or_default()
        .begin(p, dragging);
    let user_tidy = view.tidy;
    ensure_layout(view, p, live);
    if !user_tidy {
        // Automatic first layout is not an edit to undo.
        view.histories.entry(p.name.clone()).or_default().rebase(p);
    }
    let chain_pos = view.chain[&p.name];
    let mut cards: Vec<Card> = p
        .graph
        .nodes
        .iter()
        .map(|n| node_card(p, n, live))
        .collect();
    cards.extend(chain_cards(p, chain_pos, live));

    let canvas = ui.available_rect_before_wrap();
    ui.painter().rect_filled(canvas, 0.0, BG);
    if view.fit {
        view.fit = false;
        let b = bounds(&cards).expand(70.0);
        // Never zoom past 1:1 when fitting a small graph.
        let w = b.width().max(canvas.width());
        let h = b.height().max(canvas.height());
        view.scene_rect = Rect::from_center_size(b.center(), Vec2::new(w, h));
    }

    let drop_payload = egui::DragAndDrop::payload::<usize>(ui.ctx());
    let released = ui.input(|i| i.pointer.any_released());
    let mut scene_rect = view.scene_rect;
    let resp = Scene::new()
        .zoom_range(0.3..=1.6)
        .show(ui, &mut scene_rect, |ui| {
            let to_global = ui
                .ctx()
                .layer_transform_to_global(ui.layer_id())
                .unwrap_or(TSTransform::IDENTITY);
            let ptr = ui
                .input(|i| i.pointer.latest_pos())
                .map(|g| to_global.inverse() * g);
            draw_scene(ui, view, p, &cards, live, ptr, released, &mut out);
            ptr
        });
    view.scene_rect = scene_rect;
    let ptr = resp.inner;

    if resp.response.clicked() {
        view.selected = None;
    }
    // A palette item dropped onto the canvas.
    if let (Some(idx), true, Some(at)) = (drop_payload, released, ptr) {
        let over = ui
            .input(|i| i.pointer.latest_pos())
            .is_some_and(|g| canvas.contains(g));
        if over {
            if let Some(make) = nodes::palette().get(*idx).and_then(|e| e.make) {
                let id = edit::add(p, make(), [at.x - NODE_W / 2.0, at.y - HEAD / 2.0]);
                view.selected = Some(id);
                out.structure = true;
            }
            egui::DragAndDrop::clear_payload(ui.ctx());
        }
    }

    let deletable = view
        .selected
        .as_ref()
        .filter(|s| !s.starts_with("__"))
        .cloned();
    let del = ui.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace))
        && ui.memory(|m| m.focused().is_none());
    if let (Some(id), true) = (deletable, del) {
        edit::delete(p, &id);
        view.selected = None;
        out.structure = true;
        out.log = Some(format!("removed {id}"));
    }

    // A focused text box or the open Range calendar owns the keyboard.
    let typing = ui.memory(|m| m.focused().is_some()) || crate::range_row::calendar_open(ui.ctx());
    let (mut undo, mut redo, mut dup) = (false, false, false);
    if !typing {
        ui.input_mut(|i| {
            redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || i.consume_key(Modifiers::COMMAND, Key::Y);
            undo = !redo && i.consume_key(Modifiers::COMMAND, Key::Z);
            dup = i.consume_key(Modifiers::COMMAND, Key::D);
        });
    }
    if dup
        && let Some(id) = view.selected.clone().filter(|s| !s.starts_with("__"))
        && let Some(copy) = edit::duplicate(p, &id)
    {
        out.log = Some(format!("duplicated {id} as {copy}"));
        view.selected = Some(copy);
        out.structure = true;
    }

    let unused = edit::unused_count(p);
    let (can_undo, can_redo) = {
        let h = view.histories.entry(p.name.clone()).or_default();
        (h.can_undo(), h.can_redo())
    };
    let wired = !p.conditions.is_empty();
    match overlay(
        ui,
        view,
        canvas,
        &cards,
        live,
        (unused, wired, can_undo, can_redo),
    ) {
        Some(Act::Undo) => undo = true,
        Some(Act::Redo) => redo = true,
        Some(Act::RemoveUnused) => {
            let n = edit::remove_unused(p);
            out.structure |= n > 0;
            if n > 0 {
                out.log = Some(removed_log(n));
            }
        }
        None => {}
    }
    let h = view.histories.entry(p.name.clone()).or_default();
    if (undo && h.undo(p)) || (redo && h.redo(p)) {
        out.structure = true;
        out.log = Some(if undo { "undo" } else { "redo" }.into());
    }
    if let Some(sel) = &view.selected
        && !sel.starts_with("__")
        && !p.graph.nodes.iter().any(|n| &n.id == sel)
    {
        view.selected = None;
    }
    h.end(p, dragging);
    out
}

/// Log line after "remove unused" deleted `n` nodes.
fn removed_log(n: usize) -> String {
    let what = if n == 1 {
        "1 unused node".to_string()
    } else {
        format!("{n} unused nodes")
    };
    format!("removed {what}, Cmd+Z (Ctrl+Z) brings them back")
}

/// Tooltip for the "remove unused" button.
fn remove_unused_tip(unused: usize, wired: bool) -> String {
    match (wired, unused) {
        (false, _) => "Wire a condition into All met? first".to_string(),
        (_, 0) => "remove unused: nothing to remove".to_string(),
        (_, 1) => "remove unused: deletes 1 node that feeds nothing".to_string(),
        (_, n) => format!("remove unused: deletes {n} nodes that feed nothing"),
    }
}

/// A toolbar action chosen on the overlay.
enum Act {
    Undo,
    Redo,
    RemoveUnused,
}

/// A 28 px toolbar button in the same style as `icons::button`, dimmed when off.
fn tool_button(
    ui: &mut Ui,
    enabled: bool,
    tip: &str,
    draw: impl FnOnce(&egui::Painter, Rect, Color32),
) -> bool {
    let size = 28.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let hot = enabled && resp.hovered();
    if hot {
        ui.painter().rect_filled(rect, 6.0, RAISED);
    }
    let color = if !enabled {
        DIM
    } else if hot {
        TEXT
    } else {
        MUTED
    };
    draw(ui.painter(), rect.shrink(size * 0.27), color);
    let resp = resp.on_hover_text(tip);
    enabled && resp.clicked()
}

/// A hooked arrow: `flip` points it right (redo) instead of left (undo).
fn paint_turn(p: &egui::Painter, r: Rect, color: Color32, flip: bool) {
    let s = Stroke::new(1.4, color);
    let at = |x: f32, y: f32| {
        let x = if flip { 1.0 - x } else { x };
        Pos2::new(r.left() + x * r.width(), r.top() + y * r.height())
    };
    p.add(Shape::line(
        vec![at(0.1, 0.45), at(0.4, 0.15), at(0.4, 0.75)],
        s,
    ));
    p.add(Shape::line(vec![at(0.1, 0.45), at(0.62, 0.45)], s));
    p.add(Shape::line(
        vec![at(0.62, 0.45), at(0.9, 0.5), at(0.9, 0.9), at(0.55, 0.95)],
        s,
    ));
}

#[allow(clippy::too_many_arguments)]
fn draw_scene(
    ui: &mut Ui,
    view: &mut GraphView,
    p: &mut Preset,
    cards: &[Card],
    live: &Live,
    ptr: Option<Pos2>,
    released: bool,
    out: &mut Changes,
) {
    let painter = ui.painter().clone();
    #[cfg(test)]
    let to_screen = ui
        .ctx()
        .layer_transform_to_global(ui.layer_id())
        .unwrap_or(TSTransform::IDENTITY);
    #[cfg(test)]
    for c in cards {
        view.probes.insert(
            format!("card:{}", c.id),
            to_screen * c.rect.center_top() + Vec2::new(0.0, 10.0),
        );
        view.probes
            .insert(format!("out:{}", c.id), to_screen * c.out_port());
        for k in 0..c.ports {
            view.probes
                .insert(format!("in:{}:{}", c.id, k), to_screen * c.in_port(k));
        }
    }
    let card = |id: &str| cards.iter().find(|c| c.id == id);
    let is_true = |id: &str| live.outputs.is_some_and(|o| o.is_true(id, live.i));
    let cat_of = |id: &str| card(id).map(|c| c.cat.color());

    // Wires under the cards.
    for n in &p.graph.nodes {
        let Some(to) = card(&n.id) else { continue };
        for (k, src) in n.inputs.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            if let Some(from) = card(src) {
                let c = if is_true(src) { GREEN } else { WIRE };
                wire(&painter, from.out_port(), to.in_port(k), c);
            }
        }
    }
    if let (Some(all), Some(risk), Some(entry)) = (card(ALL), card(RISK), card(ENTRY)) {
        for (k, c) in p.conditions.iter().enumerate() {
            if let Some(from) = card(c) {
                let col = if is_true(c) { GREEN } else { WIRE };
                wire(&painter, from.out_port(), all.in_port(k), col);
            }
        }
        let col = if live.signal { GREEN } else { WIRE };
        wire(&painter, all.out_port(), risk.in_port(0), col);
        wire(&painter, risk.out_port(), entry.in_port(0), col);
    }

    for c in cards {
        draw_card(ui, view, p, c, live, out);
    }

    // Ports go on top of cards so they win the pointer.
    for c in cards {
        let fixed = c.id == RISK || c.id == ENTRY;
        for k in 0..c.ports {
            let at = c.in_port(k);
            let src: Option<String> = if c.id == ALL {
                p.conditions.get(k).cloned()
            } else {
                p.graph
                    .nodes
                    .iter()
                    .find(|n| n.id == c.id)
                    .and_then(|n| n.inputs.get(k))
                    .filter(|s| !s.is_empty())
                    .cloned()
            };
            let color = if fixed {
                Some(Category::Logic.color())
            } else {
                src.as_deref().and_then(cat_of)
            };
            port_dot(&painter, at, color);
            if fixed {
                continue;
            }
            let r = ui.interact(
                Rect::from_center_size(at, Vec2::splat(14.0)),
                Id::unique(("in", &c.id, k)),
                Sense::drag(),
            );
            if r.drag_started()
                && let Some(s) = edit::detach(p, &c.port(k))
            {
                view.wiring = Some(s);
                out.structure = true;
            }
            if r.hovered() {
                painter.circle_stroke(at, 6.5, Stroke::new(1.0, GOLD));
            }
        }
        if c.output {
            let at = c.out_port();
            port_dot(&painter, at, Some(c.cat.color()));
            if c.id.starts_with("__") {
                continue;
            }
            let r = ui.interact(
                Rect::from_center_size(at, Vec2::splat(14.0)),
                Id::unique(("out", &c.id)),
                Sense::drag(),
            );
            if r.drag_started() {
                view.wiring = Some(c.id.clone());
            }
            if r.hovered() {
                painter.circle_stroke(at, 6.5, Stroke::new(1.0, GOLD));
            }
        }
    }

    // The wire being dragged, and where it lands.
    let Some(src) = view.wiring.clone() else {
        return;
    };
    let (Some(from), Some(at)) = (card(&src), ptr) else {
        view.wiring = None;
        return;
    };
    let target = cards
        .iter()
        .filter(|c| c.id != RISK && c.id != ENTRY && c.id != src)
        .flat_map(|c| (0..c.ports).map(move |k| (c, k)))
        .map(|(c, k)| (c.port(k), c.in_port(k)))
        .filter(|(_, pos)| pos.distance(at) < 16.0)
        .min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at)));
    let end = target.as_ref().map_or(at, |(_, pos)| *pos);
    wire(&painter, from.out_port(), end, GOLD);
    if let Some((_, pos)) = &target {
        painter.circle_stroke(*pos, 7.0, Stroke::new(1.4, GOLD));
    }
    if released {
        view.wiring = None;
        if let Some((port, _)) = target {
            match edit::connect(p, &src, &port) {
                Ok(()) => out.structure = true,
                Err(e) => out.log = Some(format!("wire refused: {e}")),
            }
        }
    }
}

fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

fn draw_card(
    ui: &mut Ui,
    view: &mut GraphView,
    p: &mut Preset,
    c: &Card,
    live: &Live,
    out: &mut Changes,
) {
    let r = c.rect;
    let painter = ui.painter().clone();
    let resp = ui.interact(r, Id::unique(("card", &c.id)), Sense::click_and_drag());
    if resp.clicked() || resp.drag_started() {
        view.selected = Some(c.id.clone());
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        if let Some(n) = p.graph.nodes.iter_mut().find(|n| n.id == c.id) {
            n.pos = [n.pos[0] + d.x, n.pos[1] + d.y];
        } else if let Some(chain) = view.chain.get_mut(&p.name) {
            let k = [ALL, RISK, ENTRY]
                .iter()
                .position(|s| *s == c.id)
                .unwrap_or(0);
            chain[k] = [chain[k][0] + d.x, chain[k][1] + d.y];
        }
    }

    let selected = view.selected.as_deref() == Some(c.id.as_str());
    painter.rect_filled(r, 6.0, CARD);
    let head = Rect::from_min_size(r.min, Vec2::new(r.width(), HEAD));
    painter.rect_filled(
        head,
        CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        },
        c.cat.tint(),
    );
    painter.hline(r.x_range(), head.bottom(), Stroke::new(1.0, c.cat.tint()));
    let (bw, bc) = if selected {
        (1.5, GOLD)
    } else {
        (1.0, c.cat.edge())
    };
    painter.rect_stroke(r, 6.0, Stroke::new(bw, bc), StrokeKind::Inside);

    let icon = Rect::from_center_size(
        Pos2::new(r.left() + 19.0, head.center().y),
        Vec2::splat(15.0),
    );
    icons::paint(&painter, icon, icons::for_category(c.cat), c.cat.color());
    let title = painter.layout_no_wrap(c.title.clone(), medium(13.0), TEXT);
    let max_w = r.width() - 34.0 - 30.0;
    let shown = if title.size().x > max_w {
        let keep = (c.title.chars().count() as f32 * max_w / title.size().x) as usize;
        format!(
            "{}..",
            c.title
                .chars()
                .take(keep.saturating_sub(2))
                .collect::<String>()
        )
    } else {
        c.title.clone()
    };
    painter.text(
        Pos2::new(r.left() + 34.0, head.center().y),
        Align2::LEFT_CENTER,
        shown,
        medium(13.0),
        TEXT,
    );
    let info = Rect::from_center_size(
        Pos2::new(r.right() - 18.0, head.center().y),
        Vec2::splat(13.0),
    );
    icons::paint(&painter, info, Icon::Info, DIM);
    if !c.help.is_empty() {
        ui.interact(info, Id::unique(("info", &c.id)), Sense::hover())
            .on_hover_text(&c.help);
    }

    // Rows.
    let mut values: Vec<f64> = match p.graph.nodes.iter().find(|n| n.id == c.id) {
        Some(n) => nodes::params(&n.op).iter().map(|x| x.value).collect(),
        None => Vec::new(),
    };
    let bounds_of: Vec<(f64, f64, f64, usize)> = match p.graph.nodes.iter().find(|n| n.id == c.id) {
        Some(n) => nodes::params(&n.op)
            .iter()
            .map(|x| (x.min, x.max, x.speed, x.decimals))
            .collect(),
        None => Vec::new(),
    };
    let mut param_changed = false;
    for (k, row) in c.rows.iter().enumerate() {
        let top = head.bottom() + 6.0 + k as f32 * ROW;
        let mid = top + ROW / 2.0;
        painter.text(
            Pos2::new(r.left() + 12.0, mid),
            Align2::LEFT_CENTER,
            &row.label,
            FontId::proportional(11.5),
            MUTED,
        );
        let vr = Rect::from_min_max(
            Pos2::new(r.right() - 112.0, top + 1.0),
            Pos2::new(r.right() - 8.0, top + ROW - 1.0),
        );
        match &row.val {
            Val::Text(t, col) => {
                painter.text(
                    Pos2::new(r.right() - 12.0, mid),
                    Align2::RIGHT_CENTER,
                    t,
                    FontId::monospace(11.0),
                    *col,
                );
            }
            Val::Param(i) => {
                if let (Some(v), Some((lo, hi, speed, dec))) =
                    (values.get_mut(*i), bounds_of.get(*i))
                {
                    param_changed |= number(ui, vr, v, *lo..=*hi, *speed, *dec, ("p", &c.id, *i));
                }
            }
            Val::Syn(s) => {
                let (mut v, lo, hi, speed, dec) = s.get(p);
                if number(ui, vr, &mut v, lo..=hi, speed, dec, ("s", &c.id, k)) {
                    s.set(p, v);
                    out.structure = true;
                }
            }
            Val::Field => {
                let n = p.graph.nodes.iter_mut().find(|n| n.id == c.id);
                if let Some(n) = n
                    && let Op::Field { field } = &mut n.op
                {
                    let text = format!("{field:?}");
                    if text_button(ui, vr, &text, ("f", &c.id)) {
                        *field = nodes::next_field(*field);
                        n.label.clear();
                        out.structure = true;
                    }
                }
            }
            Val::Side => {
                let text = match p.side {
                    Side::Long => "Long",
                    Side::Short => "Short",
                };
                if text_button(ui, vr, text, ("side", &c.id)) {
                    p.side = match p.side {
                        Side::Long => Side::Short,
                        Side::Short => Side::Long,
                    };
                    out.structure = true;
                }
            }
        }
    }
    if param_changed && let Some(n) = p.graph.nodes.iter_mut().find(|n| n.id == c.id) {
        nodes::apply(&mut n.op, &values);
        n.label.clear();
        out.structure = true;
    }

    let fy = r.bottom() - FOOT / 2.0;
    painter.text(
        Pos2::new(r.left() + 12.0, fy),
        Align2::LEFT_CENTER,
        c.cat.name(),
        medium(10.0),
        c.cat.color(),
    );
    painter.text(
        Pos2::new(r.right() - 12.0, fy),
        Align2::RIGHT_CENTER,
        &c.foot.0,
        FontId::monospace(11.0),
        c.foot.1,
    );
    let _ = live;
}

/// A frameless number field that looks like a value until hovered.
fn number(
    ui: &mut Ui,
    rect: Rect,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    decimals: usize,
    id: impl std::hash::Hash + std::fmt::Debug,
) -> bool {
    let mut changed = false;
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect)
            .id_salt(id)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            let st = ui.style_mut();
            st.override_font_id = Some(FontId::monospace(11.0));
            st.spacing.interact_size.y = ROW - 4.0;
            st.spacing.button_padding = Vec2::new(4.0, 0.0);
            let w = &mut st.visuals.widgets;
            w.inactive.weak_bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_stroke = Stroke::NONE;
            w.inactive.fg_stroke.color = TEXT;
            changed = ui
                .add(
                    DragValue::new(v)
                        .range(range)
                        .speed(speed)
                        .fixed_decimals(decimals),
                )
                .on_hover_text("drag or click to type")
                .changed();
        },
    );
    changed
}

fn text_button(
    ui: &mut Ui,
    rect: Rect,
    text: &str,
    id: impl std::hash::Hash + std::fmt::Debug,
) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::monospace(11.0), TEXT);
    let w = galley.size().x + 10.0;
    let hit = Rect::from_min_max(Pos2::new(rect.right() - w, rect.top()), rect.max);
    let r = ui.interact(hit, Id::unique(id), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(hit, 3.0, RAISED);
    }
    ui.painter().text(
        Pos2::new(rect.right() - 4.0, rect.center().y),
        Align2::RIGHT_CENTER,
        text,
        FontId::monospace(11.0),
        GOLD,
    );
    r.on_hover_text("click to change").clicked()
}

/// Zoom buttons (bottom left), minimap (bottom right) and the error line, over the canvas.
fn overlay(
    ui: &mut Ui,
    view: &mut GraphView,
    canvas: Rect,
    cards: &[Card],
    live: &Live,
    (unused, wired, can_undo, can_redo): (usize, bool, bool, bool),
) -> Option<Act> {
    let mut act = None;
    let ctx = ui.ctx().clone();
    let scale = |view: &mut GraphView, f: f32| {
        let r = view.scene_rect;
        view.scene_rect = Rect::from_center_size(r.center(), r.size() * f);
    };
    Area::new(Id::unique("graph-zoom"))
        .order(Order::Middle)
        .fixed_pos(canvas.left_bottom() + Vec2::new(16.0, -128.0 - 3.0 * 30.0))
        .show(&ctx, |ui| {
            egui::Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0, LINE))
                .corner_radius(6)
                .inner_margin(3)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if icons::button(ui, Icon::Plus, 28.0, false, "zoom in").clicked() {
                        scale(view, 0.8);
                    }
                    if icons::button(ui, Icon::Minus, 28.0, false, "zoom out").clicked() {
                        scale(view, 1.25);
                    }
                    if icons::button(ui, Icon::Fit, 28.0, false, "fit to screen").clicked() {
                        view.fit = true;
                    }
                    if icons::button(ui, Icon::Builder, 28.0, false, "tidy layout").clicked() {
                        view.tidy = true;
                    }
                    let tip = remove_unused_tip(unused, wired);
                    if tool_button(ui, wired && unused > 0, &tip, |p, r, c| {
                        icons::paint(p, r, Icon::Close, c)
                    }) {
                        act = Some(Act::RemoveUnused);
                    }
                    if tool_button(ui, can_undo, "undo (Cmd/Ctrl+Z)", |p, r, c| {
                        paint_turn(p, r, c, false)
                    }) {
                        act = Some(Act::Undo);
                    }
                    if tool_button(ui, can_redo, "redo (Cmd+Shift+Z / Ctrl+Y)", |p, r, c| {
                        paint_turn(p, r, c, true)
                    }) {
                        act = Some(Act::Redo);
                    }
                });
        });

    let size = Vec2::new(220.0, 140.0);
    let at = canvas.right_bottom() - size - Vec2::new(16.0, 16.0);
    Area::new(Id::unique("graph-minimap"))
        .order(Order::Middle)
        .fixed_pos(at)
        .show(&ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let p = ui.painter();
            p.rect_filled(rect, 4.0, Color32::from_rgb(0x0B, 0x0D, 0x11));
            p.rect_stroke(rect, 4.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
            let world = bounds(cards).union(view.scene_rect).expand(40.0);
            let inner = rect.shrink(8.0);
            let s = (inner.width() / world.width()).min(inner.height() / world.height());
            let off = inner.center() - world.center().to_vec2() * s;
            let map = |q: Pos2| Pos2::new(q.x * s, q.y * s) + off.to_vec2();
            for c in cards {
                let m = Rect::from_min_max(map(c.rect.min), map(c.rect.max));
                p.rect_filled(m, 1.5, c.cat.color().gamma_multiply(0.75));
            }
            let v = Rect::from_min_max(map(view.scene_rect.min), map(view.scene_rect.max));
            p.rect_stroke(
                v.intersect(rect),
                2.0,
                Stroke::new(1.0, MUTED),
                StrokeKind::Inside,
            );
            if (resp.clicked() || resp.dragged())
                && let Some(q) = resp.interact_pointer_pos()
            {
                let world_pt = Pos2::new((q.x - off.x) / s, (q.y - off.y) / s);
                view.scene_rect = Rect::from_center_size(world_pt, view.scene_rect.size());
            }
        });

    if let Some(e) = live.error {
        Area::new(Id::unique("graph-error"))
            .order(Order::Middle)
            .fixed_pos(canvas.left_top() + Vec2::new(16.0, 12.0))
            .show(&ctx, |ui| {
                let (fill, ink) = if live.hint {
                    (RAISED, GOLD)
                } else {
                    (Color32::from_rgb(0x2A, 0x16, 0x1A), RED)
                };
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, ink.gamma_multiply(0.6)))
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(e).color(ink).size(12.0));
                    });
            });
    }
    act
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton};
    use egui_kittest::Harness;

    struct State {
        view: GraphView,
        preset: Preset,
    }

    fn harness() -> Harness<'static, State> {
        let state = State {
            view: GraphView::default(),
            preset: Preset::example_band_reclaim("BTC"),
        };
        let mut h = Harness::builder()
            .with_size(Vec2::new(1600.0, 900.0))
            .with_context_setup(crate::theme::install)
            .build_ui_state(
                |ui, s: &mut State| {
                    let live = Live {
                        outputs: None,
                        i: 0,
                        met: 0,
                        signal: false,
                        market: "BTC 1m".into(),
                        error: None,
                        hint: false,
                        flow: Default::default(),
                    };
                    show(ui, &mut s.view, &mut s.preset, &live);
                },
                state,
            );
        h.run_steps(3);
        h
    }

    fn probe(h: &Harness<'_, State>, key: &str) -> Pos2 {
        *h.state()
            .view
            .probes
            .get(key)
            .unwrap_or_else(|| panic!("no probe {key}"))
    }

    /// Press at `a`, move in small steps to `b`, release, one frame per step.
    fn drag(h: &mut Harness<'_, State>, a: Pos2, b: Pos2) {
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.event(Event::PointerMoved(a));
        h.step();
        h.event(press(a, true));
        h.step();
        for k in 1..=12 {
            h.event(Event::PointerMoved(a + (b - a) * (k as f32 / 12.0)));
            h.step();
        }
        h.event(press(b, false));
        h.step();
        h.run_steps(2);
    }

    fn inputs(h: &Harness<'_, State>, id: &str) -> Vec<String> {
        h.state()
            .preset
            .graph
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .inputs
            .clone()
    }

    #[test]
    fn dragging_an_input_off_then_back_rewires_it() {
        let mut h = harness();
        let before = h.state().preset.clone();
        let port = probe(&h, "in:rsi:0");
        drag(&mut h, port, port + Vec2::new(-30.0, 260.0));
        assert_eq!(
            inputs(&h, "rsi"),
            vec![String::new()],
            "wire should come off"
        );

        let out = probe(&h, "out:close");
        let port = probe(&h, "in:rsi:0");
        drag(&mut h, out, port);
        assert_eq!(inputs(&h, "rsi"), vec!["close".to_string()]);
        assert_eq!(h.state().preset, before);
    }

    #[test]
    fn a_number_cannot_become_a_condition() {
        let mut h = harness();
        let n = h.state().preset.conditions.len();
        let out = probe(&h, "out:rsi");
        let slot = probe(&h, &format!("in:{ALL}:{n}"));
        drag(&mut h, out, slot);
        assert_eq!(h.state().preset.conditions.len(), n);
    }

    #[test]
    fn dragging_a_card_moves_only_that_card() {
        let mut h = harness();
        let before = h.state().preset.clone();
        let at = probe(&h, "card:rsi");
        drag(&mut h, at, at + Vec2::new(0.0, 80.0));
        let after = &h.state().preset;
        let pos = |p: &Preset, id: &str| p.graph.nodes.iter().find(|n| n.id == id).unwrap().pos;
        assert!(
            pos(after, "rsi")[1] > pos(&before, "rsi")[1] + 20.0,
            "card should move down"
        );
        assert_eq!(pos(after, "close"), pos(&before, "close"));
    }

    #[test]
    fn delete_key_removes_the_selected_card() {
        let mut h = harness();
        let at = probe(&h, "card:rsi_floor");
        h.event(Event::PointerMoved(at));
        h.step();
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            h.step();
        }
        h.key_press(Key::Delete);
        h.run_steps(2);
        let p = &h.state().preset;
        assert!(p.graph.nodes.iter().all(|n| n.id != "rsi_floor"));
        assert_eq!(
            inputs(&h, "rsi_low"),
            vec!["rsi".to_string(), String::new()]
        );
    }

    #[test]
    fn a_condition_comes_off_all_met_and_goes_back() {
        let mut h = harness();
        let n = h.state().preset.conditions.len();
        let first = h.state().preset.conditions[0].clone();
        let slot = probe(&h, &format!("in:{ALL}:0"));
        drag(&mut h, slot, slot + Vec2::new(-20.0, 300.0));
        assert_eq!(h.state().preset.conditions.len(), n - 1);
        let out = probe(&h, &format!("out:{first}"));
        let free = probe(&h, &format!("in:{ALL}:{}", n - 1));
        drag(&mut h, out, free);
        assert_eq!(h.state().preset.conditions.len(), n);
        assert!(h.state().preset.conditions.contains(&first));
    }

    #[test]
    fn a_palette_item_dropped_on_the_canvas_becomes_a_card() {
        let mut h = harness();
        let n = h.state().preset.graph.nodes.len();
        let rsi = nodes::palette()
            .iter()
            .position(|e| e.name == "RSI")
            .unwrap();
        let at = Pos2::new(800.0, 820.0);
        h.event(Event::PointerMoved(at));
        h.step();
        egui::DragAndDrop::set_payload(&h.ctx, rsi);
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        h.step();
        h.run_steps(2);
        let p = &h.state().preset;
        assert_eq!(p.graph.nodes.len(), n + 1);
        assert!(matches!(
            p.graph.nodes.last().unwrap().op,
            Op::Rsi { len: 14 }
        ));
    }

    fn select(h: &mut Harness<'_, State>, id: &str) {
        let at = probe(h, &format!("card:{id}"));
        h.event(Event::PointerMoved(at));
        h.step();
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            h.step();
        }
    }

    fn chord(h: &mut Harness<'_, State>, key: Key, modifiers: Modifiers) {
        h.event(Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        });
        h.run_steps(2);
    }

    #[test]
    fn undo_and_redo_keys_bring_a_deleted_card_back() {
        let mut h = harness();
        let before = h.state().preset.clone();
        select(&mut h, "rsi_floor");
        h.key_press(Key::Delete);
        h.run_steps(2);
        assert!(
            h.state()
                .preset
                .graph
                .nodes
                .iter()
                .all(|n| n.id != "rsi_floor")
        );
        let deleted = h.state().preset.clone();
        chord(&mut h, Key::Z, Modifiers::COMMAND);
        assert_eq!(h.state().preset, before);
        chord(&mut h, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(h.state().preset, deleted);
        chord(&mut h, Key::Z, Modifiers::COMMAND);
        chord(&mut h, Key::Y, Modifiers::COMMAND);
        assert_eq!(h.state().preset, deleted);
    }

    #[test]
    fn a_card_drag_is_one_undo_step() {
        let mut h = harness();
        let before = h.state().preset.clone();
        let at = probe(&h, "card:rsi");
        drag(&mut h, at, at + Vec2::new(0.0, 80.0));
        assert_ne!(h.state().preset, before);
        chord(&mut h, Key::Z, Modifiers::COMMAND);
        assert_eq!(h.state().preset, before);
    }

    #[test]
    fn duplicate_key_copies_and_selects_the_card() {
        let mut h = harness();
        let n = h.state().preset.graph.nodes.len();
        select(&mut h, "rsi");
        chord(&mut h, Key::D, Modifiers::COMMAND);
        let p = &h.state().preset;
        assert_eq!(p.graph.nodes.len(), n + 1);
        let copy = p.graph.nodes.last().unwrap();
        assert_ne!(copy.id, "rsi");
        assert_eq!(h.state().view.selected.as_deref(), Some(copy.id.as_str()));
        assert_eq!(inputs(&h, &copy.id.clone()), inputs(&h, "rsi"));
    }
}

#[cfg(test)]
mod remove_unused_tests {
    use super::*;

    #[test]
    fn tooltip_and_log_text() {
        assert_eq!(
            remove_unused_tip(5, false),
            "Wire a condition into All met? first"
        );
        assert!(remove_unused_tip(2, true).contains("2 nodes"));
        let log = removed_log(3);
        assert!(log.contains("3 unused nodes") && log.contains("Ctrl+Z"));
    }
}
