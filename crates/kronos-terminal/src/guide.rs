// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The Guide page, the tip bar under the strategy bar, and the hover help
//! that shows the texts of `help` on the controls. The words themselves live
//! in `help` and `guide_text`; this file only draws them.

use eframe::egui::{
    self, Align, Button, Color32, FontFamily, FontId, Label, Layout, Panel, Response, RichText,
    ScrollArea, Shape, Stroke, Ui, Vec2,
};

use crate::app::{Terminal, View};
use crate::builder::Side;
use crate::guide_text::{self, Block, Section};
use crate::help::{self, Screen};
use crate::panels::{bar_frame, chip};
use crate::results::full_page;
use crate::theme::{BG, LINE, MUTED, RAISED, TEXT};

/// Widest the text column of the Guide page gets, px.
pub const TEXT_W: f32 = 760.0;
/// Space between table columns, px.
const COL_GAP: f32 = 20.0;
/// Space between two table rows, px.
const ROW_GAP: f32 = 8.0;
/// How far a striped row's background reaches past its text, px.
const ROW_PAD: Vec2 = Vec2::new(6.0, 3.0);
/// Width of the tip bar's two buttons before they were first laid out, px.
const TIP_BUTTONS_GUESS_W: f32 = 160.0;
/// Space kept between the tip text and those buttons, px.
const TIP_GAP: f32 = 16.0;
/// The tip text never gets less room than this, px.
const TIP_MIN_W: f32 = 120.0;

/// Where a jump button on the Guide page goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Jump {
    Chart,
    Builder,
    NewStrategy,
    Results,
    Options,
}

/// The jump buttons under the Guide's title, left to right.
pub const JUMPS: [(&str, Jump); 5] = [
    ("Open the chart", Jump::Chart),
    ("Open the builder", Jump::Builder),
    ("Start a new strategy", Jump::NewStrategy),
    ("Open results", Jump::Results),
    ("Open options", Jump::Options),
];

/// The text of the Guide's checkbox that shows or hides the tip bar.
pub const TIPS_CHECKBOX: &str = "Show a short explanation at the top of every screen";

/// The screen whose tip the tip bar shows, or None on the Guide itself.
pub fn screen_of(view: View, side: Side) -> Option<Screen> {
    match (view, side) {
        (View::Chart, _) => Some(Screen::Chart),
        (View::Graph, Side::Nodes) => Some(Screen::Builder),
        (View::Graph, Side::Presets) => Some(Screen::Presets),
        (View::Results, _) => Some(Screen::Results),
        (View::Options, _) => Some(Screen::Options),
        (View::Guide, _) => None,
    }
}

/// `resp` with the help text of the control `key` on hover, when help has one.
pub fn hover(resp: Response, key: &str) -> Response {
    match help::control(key) {
        Some(text) => resp.on_hover_text(text),
        None => resp,
    }
}

/// `resp` with the help text of `key` on hover, or `fallback` when help has none.
pub fn hover_or(resp: Response, key: &str, fallback: &str) -> Response {
    resp.on_hover_text(help::control(key).unwrap_or(fallback))
}

/// The help text of `key`, or `fallback` when help has none.
pub fn text_or<'a>(key: &str, fallback: &'a str) -> &'a str {
    help::control(key).unwrap_or(fallback)
}

/// Widths of the columns of a table `n` columns wide in `w` px: the first
/// column narrower, the rest equal, gaps included in `w`.
pub fn col_widths(w: f32, n: usize) -> Vec<f32> {
    match n {
        0 => Vec::new(),
        1 => vec![w],
        _ => {
            let first = (w * 0.22).clamp(90.0, 160.0);
            let rest = (w - first - COL_GAP * (n - 1) as f32) / (n - 1) as f32;
            std::iter::once(first)
                .chain(std::iter::repeat_n(rest.max(60.0), n - 1))
                .collect()
        }
    }
}

/// Goes where a jump button points. "Start a new strategy" adds one.
pub fn jump(t: &mut Terminal, ctx: &egui::Context, j: Jump) {
    match j {
        Jump::Chart => t.view = View::Chart,
        Jump::Builder => (t.view, t.builder.side) = (View::Graph, Side::Nodes),
        Jump::NewStrategy => {
            t.new_preset(ctx);
        }
        Jump::Results => t.view = View::Results,
        Jump::Options => t.view = View::Options,
    }
}

/// The slim bar under the strategy bar with the tip of the screen on view,
/// and two buttons at its right end. Drawn only while `t.tips` is on, and
/// never on the Guide.
pub fn tip_bar(t: &mut Terminal, ui: &mut Ui) {
    let Some(screen) = screen_of(t.view, t.builder.side).filter(|_| t.tips) else {
        return;
    };
    Panel::top("tips").frame(bar_frame(BG)).show(ui, |ui| {
        let right_id = ui.scope_id().with("tip-bar-right-w");
        let right_w = ui
            .data(|d| d.get_temp::<f32>(right_id))
            .unwrap_or(TIP_BUTTONS_GUESS_W);
        ui.horizontal(|ui| {
            // The text gets the room the buttons leave, so it wraps before them.
            let room = (ui.available_width() - right_w - TIP_GAP).max(TIP_MIN_W);
            let size = Vec2::new(room, 0.0);
            ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                ui.set_width(room);
                let text = RichText::new(help::tip(screen)).color(MUTED).size(12.5);
                ui.add(Label::new(text).wrap());
            });
            let right = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if chip(ui, "Hide tips", false).clicked() {
                    t.tips = false;
                }
                if chip(ui, "Guide", false).clicked() {
                    t.view = View::Guide;
                }
                ui.min_rect().width()
            });
            ui.data_mut(|d| d.insert_temp(right_id, right.inner));
        });
    });
}

/// The Guide page: every section of `guide_text` in one scrolling column.
pub fn show(ui: &mut Ui, t: &mut Terminal) {
    full_page(ui, |ui| {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(TEXT_W));
                head(ui, t);
                for (k, s) in guide_text::sections().iter().enumerate() {
                    section(ui, k, s);
                }
                ui.add_space(24.0);
            });
    });
}

fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

/// The title, the jump buttons and the tip bar checkbox.
fn head(ui: &mut Ui, t: &mut Terminal) {
    ui.label(RichText::new("Guide").font(medium(20.0)).color(TEXT));
    ui.add_space(8.0);
    let mut pick = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (text, j) in JUMPS {
            if plain_button(ui, text).clicked() {
                pick = Some(j);
            }
        }
    });
    ui.add_space(8.0);
    let label = RichText::new(TIPS_CHECKBOX).color(TEXT).size(13.0);
    ui.checkbox(&mut t.tips, label);
    if let Some(j) = pick {
        jump(t, ui.ctx(), j);
    }
}

/// A plain button, built like the builder's Organize button.
fn plain_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        Button::new(RichText::new(text).color(TEXT))
            .fill(RAISED)
            .stroke(Stroke::new(1.0, LINE))
            .min_size(Vec2::new(0.0, 30.0)),
    )
}

fn section(ui: &mut Ui, k: usize, s: &Section) {
    ui.add_space(if k == 0 { 18.0 } else { 26.0 });
    ui.label(RichText::new(s.title).font(medium(16.0)).color(TEXT));
    ui.add_space(2.0);
    ui.add(Label::new(RichText::new(s.lead).color(TEXT).size(14.0)).wrap());
    for block in s.blocks {
        ui.add_space(8.0);
        match block {
            Block::Para(p) => body(ui, p),
            Block::Steps(steps) => {
                for (n, step) in steps.iter().enumerate() {
                    body(ui, &format!("{}. {step}", n + 1));
                    ui.add_space(2.0);
                }
            }
            Block::Table { head, rows } => table(ui, head, rows),
        }
    }
}

fn body(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).color(MUTED).size(13.0)).wrap());
}

/// A table drawn like the stress test tables: a muted header row, then
/// striped rows whose cells wrap inside their column.
/// A table whose rows grow with their wrapped text. Every row is laid out on
/// its own, so a tall cell can never run into the row below (an egui Grid
/// fixes its row heights before the text has wrapped).
fn table(ui: &mut Ui, head: &[&str], rows: &[&[&str]]) {
    let widths = col_widths(ui.available_width(), head.len());
    table_row(ui, &widths, head, |_| (MUTED, 11.5), false);
    for (k, row) in rows.iter().enumerate() {
        let ink = |c: usize| (if c == 0 { TEXT } else { MUTED }, 13.0);
        table_row(ui, &widths, row, ink, k % 2 == 0);
    }
}

/// One table row. `ink` gives the colour and size of each column's text; a
/// striped row gets a faint background behind all of its lines.
fn table_row(
    ui: &mut Ui,
    widths: &[f32],
    cells: &[&str],
    ink: impl Fn(usize) -> (Color32, f32),
    striped: bool,
) {
    // The background is sized after the row is laid out, but must sit under its text.
    let back = ui.painter().add(Shape::Noop);
    let row = ui
        .horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = COL_GAP;
            for (c, (text, w)) in cells.iter().zip(widths).enumerate() {
                let (color, size) = ink(c);
                cell(ui, *w, RichText::new(*text).color(color).size(size));
            }
        })
        .response
        .rect;
    if striped {
        let fill = Shape::rect_filled(row.expand2(ROW_PAD), 2.0, RAISED);
        ui.painter().set(back, fill);
    }
    ui.add_space(ROW_GAP);
}

fn cell(ui: &mut Ui, w: f32, text: RichText) {
    ui.allocate_ui_with_layout(Vec2::new(w, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(w);
        ui.add(Label::new(text).wrap());
    });
}

#[cfg(test)]
#[path = "guide_tests.rs"]
pub(crate) mod tests;
