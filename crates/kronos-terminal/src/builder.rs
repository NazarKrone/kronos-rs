// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The Builder screen: a top bar (name, status, Backtest, export, import, Save),
//! the node palette or preset list on the left, the canvas, and the results
//! drawer along the bottom.

use std::collections::HashSet;

use eframe::egui::{
    self, Align, Align2, Button, Color32, FontId, Frame, Id, Layout, Margin, Panel, Pos2, Rect,
    RichText, Sense, Stroke, TextEdit, Ui, Vec2,
};

use kronos_core::Preset;

use crate::app::Terminal;
use crate::graph_view::{self, Live};
use crate::guide::{hover, hover_or, text_or};
use crate::icons::{self, Icon};
use crate::nodes::{self, Badge, Category};
use crate::results::{self, Tab};
use crate::share;
use crate::theme::*;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Nodes,
    Presets,
}

pub struct BuilderState {
    pub side: Side,
    pub search: String,
    pub collapsed: HashSet<&'static str>,
    pub drawer: bool,
    pub tab: Tab,
    /// Edited since the last save.
    pub dirty: bool,
    /// The Share panel is open.
    pub share_open: bool,
    /// Text in the Share panel's import box.
    pub share_text: String,
    /// Why the last Import failed.
    pub share_error: Option<String>,
    /// Time (egui seconds) of the last "Copy strategy" click.
    pub copied_strategy: Option<f64>,
    /// Time (egui seconds) of the last "AI prompt" click.
    pub copied_prompt: Option<f64>,
    /// Name being typed in the top bar; applied when the field loses focus.
    pub name_edit: Option<String>,
    /// Bottom edge of the top bar on the last frame, px. The tip bar above
    /// it moves it down, and the Share panel opens below it.
    pub top_bar_bottom: f32,
}

impl Default for BuilderState {
    fn default() -> Self {
        Self {
            side: Side::Nodes,
            search: String::new(),
            collapsed: HashSet::new(),
            drawer: true,
            tab: Tab::Results,
            dirty: false,
            share_open: false,
            share_text: String::new(),
            share_error: None,
            copied_strategy: None,
            copied_prompt: None,
            name_edit: None,
            top_bar_bottom: 0.0,
        }
    }
}

pub fn show(ui: &mut Ui, t: &mut Terminal) {
    top_bar(ui, t);
    side_panel(ui, t);
    drawer(ui, t);
    egui::CentralPanel::no_frame().show(ui, |ui| canvas(ui, t));
    if let Some(p) = share_window(ui.ctx(), &mut t.builder, t.presets.get(t.active)) {
        t.import_preset(ui.ctx(), p);
        t.builder.dirty = true;
    }
}

/// How long a button says "Copied" after a click.
const COPIED_SECS: f64 = 2.0;

/// True while a copy button should read "Copied"; schedules the repaint that ends it.
fn copied_now(ctx: &egui::Context, at: Option<f64>) -> bool {
    let Some(at) = at else { return false };
    let left = COPIED_SECS - (ctx.input(|i| i.time) - at);
    if left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    left > 0.0
}

/// The "Organize" button: asks the canvas to lay the cards out in order, the
/// same action as the small tidy icon on the canvas, where it is easy to miss.
fn organize_button(ui: &mut Ui, tidy: &mut bool) {
    let resp = ui.add(
        Button::new(RichText::new("Organize").color(TEXT))
            .fill(RAISED)
            .stroke(Stroke::new(1.0, LINE))
            .min_size(Vec2::new(84.0, 30.0)),
    );
    let tip = "Put the cards in order, left to right. Cmd+Z (Ctrl+Z) undoes it.";
    if hover_or(resp, "Organize", tip).clicked() {
        *tidy = true;
    }
}

/// The "AI prompt" button: same look as Backtest, no icon.
fn ai_prompt_button(ui: &mut Ui, t: &mut Terminal) {
    let label = if copied_now(ui.ctx(), t.builder.copied_prompt) {
        "Copied"
    } else {
        "AI prompt"
    };
    let resp = ui.add(
        Button::new(RichText::new(label).color(TEXT))
            .fill(RAISED)
            .stroke(Stroke::new(1.0, LINE))
            .min_size(Vec2::new(84.0, 30.0)),
    );
    let tip = "Copy a prompt about this strategy for your AI agent";
    if !hover_or(resp, "AI prompt", tip).clicked() {
        return;
    }
    let text = prompt_text(t);
    ui.ctx().copy_text(text);
    t.builder.copied_prompt = Some(ui.ctx().input(|i| i.time));
    ui.ctx().request_repaint();
}

/// The AI prompt for the active strategy with the current backtest numbers.
pub(crate) fn prompt_text(t: &mut Terminal) -> String {
    if t.report.as_ref().is_some_and(|r| !r.trades.is_empty()) {
        t.ensure_mc();
    }
    // The candles the backtest ran on, so the prompt's Data line states the range.
    let bars = t.bt_bars();
    share::ai_prompt(&share::PromptInput {
        preset: t.preset(),
        coin: &t.coin,
        interval: &t.interval,
        candles: bars.len(),
        first_ms: bars.first().map(|b| b.t_ms),
        last_ms: bars.last().map(|b| b.t_ms),
        cfg: &t.cfg,
        report: t.report.as_ref(),
        stats: t.stats.as_ref(),
        split: t.robust.as_ref().map(|r| &r.split),
        stress: t.robust.as_ref().map_or(&[], |r| r.stress.as_slice()),
        mc: t.mc.as_ref(),
    })
}

/// The Share panel. Returns a strategy the user imported this frame, if any.
fn share_window(
    ctx: &egui::Context,
    b: &mut BuilderState,
    current: Option<&Preset>,
) -> Option<Preset> {
    if !b.share_open {
        return None;
    }
    let mut open = true;
    let mut imported = None;
    let frame = Frame::window(&ctx.global_style())
        .fill(PANEL)
        .stroke(Stroke::new(1.0, LINE))
        .inner_margin(Margin::same(14));
    egui::Window::new(RichText::new("Share").color(TEXT).strong())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        // Below the app bars and the builder's own top bar, so no button is covered.
        .anchor(
            Align2::RIGHT_TOP,
            Vec2::new(-14.0, share_top(b.top_bar_bottom)),
        )
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(420.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(
                RichText::new(
                    "Copy this strategy as text and send it to anyone. They load it with Import.",
                )
                .color(MUTED),
            );
            let label = if copied_now(ctx, b.copied_strategy) {
                "Copied"
            } else {
                "Copy strategy"
            };
            let copy = ui.add_enabled(
                current.is_some(),
                Button::new(RichText::new(label).color(TEXT))
                    .fill(RAISED)
                    .stroke(Stroke::new(1.0, LINE))
                    .min_size(Vec2::new(110.0, 30.0)),
            );
            if let (true, Some(p)) = (copy.clicked(), current) {
                ctx.copy_text(share::strategy_text(p));
                b.copied_strategy = Some(ctx.input(|i| i.time));
                ctx.request_repaint();
            }
            ui.separator();
            ui.label(
                RichText::new(
                    "Import a strategy someone sent you, or the JSON your AI agent replied with.",
                )
                .color(MUTED),
            );
            egui::ScrollArea::vertical()
                .max_height(140.0)
                .show(ui, |ui| {
                    let edit = ui.add(
                        TextEdit::multiline(&mut b.share_text)
                            .font(egui::TextStyle::Monospace)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY)
                            .hint_text("Paste here"),
                    );
                    if edit.changed() {
                        b.share_error = None;
                    }
                });
            if let Some(err) = &b.share_error {
                ui.label(RichText::new(err).color(RED));
            }
            let go = ui.add(
                Button::new(RichText::new("Import").color(ON_GOLD).strong())
                    .fill(GOLD)
                    .stroke(Stroke::NONE)
                    .min_size(Vec2::new(90.0, 30.0)),
            );
            if go.clicked() {
                match share::extract_preset(&b.share_text) {
                    Ok(p) => imported = Some(p),
                    Err(e) => b.share_error = Some(e),
                }
            }
        });
    if imported.is_some() {
        b.share_text.clear();
        b.share_error = None;
        open = false;
    }
    b.share_open = open;
    imported
}

/// What to do with a typed strategy name.
#[derive(Debug, PartialEq)]
enum Rename {
    Keep,
    Apply(String),
    Reject(String),
}

fn decide_rename<'a>(old: &str, typed: &str, mut others: impl Iterator<Item = &'a str>) -> Rename {
    let name = typed.trim();
    if name == old {
        Rename::Keep
    } else if name.is_empty() || others.any(|o| o == name) {
        Rename::Reject(name.to_string())
    } else {
        Rename::Apply(name.to_string())
    }
}

fn apply_rename(t: &mut Terminal, old: &str) {
    let typed = t.builder.name_edit.take().unwrap_or_default();
    let others = t
        .presets
        .iter()
        .enumerate()
        .filter(|(k, _)| *k != t.active)
        .map(|(_, p)| p.name.as_str());
    match decide_rename(old, &typed, others) {
        Rename::Keep => {}
        Rename::Reject(name) if name.is_empty() => t.log.push("a strategy needs a name".into()),
        Rename::Reject(name) => t.log.push(format!("name already used: {name}")),
        Rename::Apply(name) => {
            t.presets[t.active].name = name.clone();
            t.graph.rename(old, &name);
            t.builder.dirty = true;
        }
    }
}

/// Top of the Share panel, px: where it always opened, or lower when the tip
/// bar has pushed the top bar down. As before, the panel's top covers the
/// bar's 1 px bottom line.
pub(crate) fn share_top(top_bar_bottom: f32) -> f32 {
    SHARE_TOP.max(top_bar_bottom - 1.0)
}

/// Where the Share panel opened before the tip bar existed, px from the top.
const SHARE_TOP: f32 = 132.0;

fn top_bar(ui: &mut Ui, t: &mut Terminal) {
    let bar = Panel::top("builder-top")
        .exact_size(46.0)
        .frame(
            Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0, LINE))
                .inner_margin(Margin::symmetric(14, 6)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let current = t.preset().name.clone();
                let buf = t.builder.name_edit.get_or_insert_with(|| current.clone());
                let resp = ui.add(
                    TextEdit::singleline(buf)
                        .font(FontId::new(16.0, egui::FontFamily::Name("medium".into())))
                        .frame(egui::Frame::NONE)
                        .desired_width(260.0),
                );
                let resp = hover(resp, "Strategy name");
                if resp.lost_focus() {
                    apply_rename(t, &current);
                } else if !resp.has_focus() {
                    t.builder.name_edit = None;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let save = ui.add(
                        Button::new(RichText::new("  Save").color(ON_GOLD).strong())
                            .fill(GOLD)
                            .stroke(Stroke::NONE)
                            .min_size(Vec2::new(78.0, 30.0)),
                    );
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(
                            save.rect.left_center() + Vec2::new(16.0, 0.0),
                            Vec2::splat(13.0),
                        ),
                        Icon::Save,
                        ON_GOLD,
                    );
                    if hover(save, "Save").clicked() {
                        t.save_preset();
                    }
                    if icons::button(
                        ui,
                        Icon::Upload,
                        30.0,
                        false,
                        text_or("Upload", "load every *.json in presets/"),
                    )
                    .clicked()
                    {
                        t.reload_presets();
                    }
                    if icons::button(
                        ui,
                        Icon::Download,
                        30.0,
                        false,
                        text_or("Download", "export this preset to presets/ as JSON"),
                    )
                    .clicked()
                    {
                        t.save_preset();
                    }
                    if icons::button(
                        ui,
                        Icon::Share,
                        30.0,
                        t.builder.share_open,
                        text_or("Share", "Share or import a strategy"),
                    )
                    .clicked()
                    {
                        t.builder.share_open = !t.builder.share_open;
                    }
                    ai_prompt_button(ui, t);
                    organize_button(ui, &mut t.graph.tidy);
                    let bt = ui.add(
                        Button::new(RichText::new("     Backtest").color(TEXT))
                            .fill(RAISED)
                            .stroke(Stroke::new(1.0, LINE))
                            .min_size(Vec2::new(104.0, 30.0)),
                    );
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(
                            bt.rect.left_center() + Vec2::new(18.0, 0.0),
                            Vec2::splat(11.0),
                        ),
                        Icon::Play,
                        TEXT,
                    );
                    if hover(bt, "Backtest").clicked() {
                        t.recompute();
                        t.builder.drawer = true;
                        t.builder.tab = Tab::Results;
                    }
                    let (color, tip) = if t.needs_condition() {
                        (GOLD, "no condition wired yet")
                    } else if t.preset_error.is_some() {
                        (RED, "the strategy has an error")
                    } else if t.builder.dirty {
                        (GOLD, "unsaved changes")
                    } else {
                        (GREEN, "saved and valid")
                    };
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, color);
                    let help = text_or("Status dot", "");
                    resp.on_hover_text(format!("Now: {tip}.\n\n{help}").trim_end());
                });
            });
        });
    t.builder.top_bar_bottom = bar.response.rect.bottom();
}

fn side_panel(ui: &mut Ui, t: &mut Terminal) {
    Panel::left("builder-side")
        .exact_size(250.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0, LINE))
                .inner_margin(Margin::symmetric(12, 12)),
        )
        .show(ui, |ui| match t.builder.side {
            Side::Nodes => palette(ui, t),
            Side::Presets => preset_list(ui, t),
        });
}

fn heading(ui: &mut Ui, text: &str) {
    hover(
        ui.label(RichText::new(text).color(MUTED).size(11.5).strong()),
        text,
    );
    ui.add_space(6.0);
}

fn palette(ui: &mut Ui, t: &mut Terminal) {
    heading(ui, "NODES");
    Frame::new()
        .fill(BG)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(5)
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Search, DIM);
                let r = ui.add(
                    TextEdit::singleline(&mut t.builder.search)
                        .hint_text("Search nodes...")
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY),
                );
                hover(r, "Search nodes...");
            });
        });
    ui.add_space(8.0);
    let q = t.builder.search.to_lowercase();
    let entries = nodes::palette();
    egui::ScrollArea::vertical().show(ui, |ui| {
        for cat in Category::PALETTE {
            let items: Vec<(usize, &nodes::Entry)> = entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.category == cat)
                .filter(|(_, e)| q.is_empty() || e.name.to_lowercase().contains(&q))
                .collect();
            if items.is_empty() {
                continue;
            }
            let open = !t.builder.collapsed.contains(cat.name()) || !q.is_empty();
            let (row, resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
            let p = ui.painter();
            icons::paint(
                p,
                Rect::from_center_size(row.left_center() + Vec2::new(6.0, 0.0), Vec2::splat(10.0)),
                if open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                MUTED,
            );
            p.text(
                row.left_center() + Vec2::new(20.0, 0.0),
                Align2::LEFT_CENTER,
                cat.name(),
                FontId::new(11.5, egui::FontFamily::Name("medium".into())),
                cat.color(),
            );
            p.text(
                row.right_center() - Vec2::new(4.0, 0.0),
                Align2::RIGHT_CENTER,
                items.len().to_string(),
                FontId::proportional(11.0),
                DIM,
            );
            if resp.clicked() && !t.builder.collapsed.remove(cat.name()) {
                t.builder.collapsed.insert(cat.name());
            }
            if open {
                for (idx, e) in items {
                    palette_row(ui, t, idx, e);
                }
            }
            ui.add_space(6.0);
        }
    });
}

fn palette_row(ui: &mut Ui, t: &mut Terminal, idx: usize, e: &nodes::Entry) {
    let (row, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 30.0),
        Sense::click_and_drag(),
    );
    let addable = e.make.is_some();
    let p = ui.painter();
    if resp.hovered() && addable {
        p.rect_filled(row, 4.0, RAISED);
    }
    p.rect_filled(
        Rect::from_min_size(row.left_top() + Vec2::new(6.0, 7.0), Vec2::new(3.0, 16.0)),
        1.5,
        e.category.color(),
    );
    p.text(
        row.left_center() + Vec2::new(20.0, 0.0),
        Align2::LEFT_CENTER,
        e.name,
        FontId::proportional(13.0),
        if addable { TEXT } else { MUTED },
    );
    let info = Rect::from_center_size(row.right_center() - Vec2::new(12.0, 0.0), Vec2::splat(13.0));
    icons::paint(p, info, Icon::Info, DIM);
    let badge = match e.badge {
        Some(Badge::Live) => Some(("LIVE", GOLD, Color32::from_rgb(0x3A, 0x2E, 0x12))),
        Some(Badge::NoFeed) => Some(("NO FEED", MUTED, RAISED)),
        None if !addable => Some(("ON CANVAS", MUTED, RAISED)),
        None => None,
    };
    if let Some((text, fg, bg)) = badge {
        let g = p.layout_no_wrap(
            text.into(),
            FontId::new(9.5, egui::FontFamily::Name("medium".into())),
            fg,
        );
        let br = Rect::from_center_size(
            Pos2::new(info.left() - 10.0 - g.size().x / 2.0 - 5.0, row.center().y),
            g.size() + Vec2::new(10.0, 5.0),
        );
        p.rect_filled(br, 3.0, bg);
        p.galley(br.min + Vec2::new(5.0, 2.5), g, fg);
    }
    let tip = format!(
        "{}\n\n{}",
        e.help,
        if addable {
            "Click to add, or drag onto the canvas."
        } else {
            ""
        }
    );
    let resp = resp.on_hover_text(tip.trim_end());
    if !addable {
        return;
    }
    if resp.drag_started() {
        egui::DragAndDrop::set_payload(ui.ctx(), idx);
    }
    if resp.dragged()
        && let Some(at) = ui.ctx().pointer_latest_pos()
    {
        egui::Area::new(Id::unique("palette-ghost"))
            .order(egui::Order::Tooltip)
            .fixed_pos(at + Vec2::new(10.0, 6.0))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(RAISED)
                    .stroke(Stroke::new(1.0, e.category.edge()))
                    .corner_radius(5)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| ui.label(RichText::new(e.name).color(TEXT)));
            });
    }
    if resp.clicked()
        && let Some(make) = e.make
    {
        let at = t.graph.view_center();
        let id = crate::graph_edit::add(
            &mut t.presets[t.active],
            make(),
            [at.x - graph_view::NODE_W / 2.0, at.y - 20.0],
        );
        t.graph.selected = Some(id);
        t.builder.dirty = true;
        t.recompute();
    }
}

fn preset_list(ui: &mut Ui, t: &mut Terminal) {
    heading(ui, "PRESETS");
    let start_new = ui.add(
        Button::new(RichText::new("+ New strategy").color(TEXT))
            .fill(RAISED)
            .stroke(Stroke::new(1.0, LINE))
            .min_size(Vec2::new(ui.available_width(), 30.0)),
    );
    let tip = "Start an empty strategy on the market on screen";
    let start_new = hover_or(start_new, "+ New strategy", tip).clicked();
    ui.add_space(6.0);
    let mut chosen = None;
    for (k, p) in t.presets.iter().enumerate() {
        let on = k == t.active;
        let (row, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
        let painter = ui.painter();
        if on {
            painter.rect_filled(row, 4.0, gold_dim());
        } else if resp.hovered() {
            painter.rect_filled(row, 4.0, RAISED);
        }
        painter.text(
            row.left_center() + Vec2::new(10.0, -7.0),
            Align2::LEFT_CENTER,
            &p.name,
            FontId::proportional(13.0),
            if on { GOLD } else { TEXT },
        );
        painter.text(
            row.left_center() + Vec2::new(10.0, 8.0),
            Align2::LEFT_CENTER,
            format!(
                "{} {}, {} nodes, {} conditions, {}",
                p.coin,
                p.interval,
                p.graph.nodes.len(),
                p.conditions.len(),
                format!("{:?}", p.side).to_lowercase()
            ),
            FontId::proportional(10.5),
            DIM,
        );
        if resp.clicked() {
            chosen = Some(k);
        }
    }
    ui.add_space(10.0);
    ui.label(
        RichText::new("Save writes presets/<name>.json next to where the app runs. Upload reloads that folder.")
            .color(DIM)
            .size(11.0),
    );
    if start_new {
        t.new_preset(ui.ctx());
    } else if let Some(k) = chosen {
        t.select_preset(ui.ctx(), k);
    }
}

fn drawer(ui: &mut Ui, t: &mut Terminal) {
    let open = t.builder.drawer;
    let panel = Panel::bottom("builder-drawer").frame(
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0, LINE))
            .inner_margin(Margin::symmetric(12, 4)),
    );
    let panel = if open {
        panel
            .resizable(true)
            .default_size(240.0)
            .size_range(150.0..=620.0)
    } else {
        panel.exact_size(38.0).resizable(false)
    };
    panel.show(ui, |ui| {
        ui.horizontal(|ui| {
            let mut tab = t.builder.tab;
            if results::tab_bar(ui, &mut tab) {
                t.builder.drawer = true;
            }
            t.builder.tab = tab;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (icon, tip) = if open {
                    (Icon::Close, "hide results")
                } else {
                    (Icon::ChevronDown, "show results")
                };
                if icons::button(ui, icon, 24.0, false, tip).clicked() {
                    t.builder.drawer = !open;
                }
            });
        });
        if open {
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let tab = t.builder.tab;
                    results::body(ui, t, tab)
                });
        }
    });
}

fn canvas(ui: &mut Ui, t: &mut Terminal) {
    let end = t.end();
    let i = end.saturating_sub(1);
    let market = format!("{} {}", t.coin, t.interval);
    let hint = t.needs_condition();
    let flow = t.history.from;
    let Terminal {
        graph,
        presets,
        active,
        eval,
        preset_error,
        builder,
        log,
        ..
    } = t;
    let live = Live {
        outputs: eval.as_ref().map(|e| &e.outputs),
        i,
        met: eval
            .as_ref()
            .and_then(|e| e.met.get(i))
            .map_or(0, |m| *m as usize),
        signal: eval
            .as_ref()
            .and_then(|e| e.signal.get(i))
            .copied()
            .unwrap_or(false),
        market,
        error: preset_error.as_deref(),
        hint,
        flow,
    };
    let changes = graph_view::show(ui, graph, &mut presets[*active], &live);
    if let Some(l) = changes.log {
        log.push(l);
    }
    if changes.structure {
        builder.dirty = true;
        t.recompute();
    }
}

#[cfg(test)]
#[path = "builder_tests.rs"]
mod tests;
