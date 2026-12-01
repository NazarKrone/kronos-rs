// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! With the tip bar hidden, the window holds exactly the bars it held before
//! the Guide and the tip bar existed: every widget sits where it sat.

use eframe::egui::{self, Rect, Role, Ui, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::*;
use crate::builder::Side;
use crate::guide::tests::{terminal, with_bars};

/// `draw` as it was before the tip bar: the same bars in the same order.
fn draw_before(t: &mut Terminal, ui: &mut Ui) {
    handle_keys(t, ui);
    market_bar(t, ui);
    strategy_bar(t, ui);
    if t.replay.is_some() {
        replay_bar(t, ui);
    }
    signal_banner(t, ui);
    rail(t, ui);
    if t.view == View::Chart {
        footer(t, ui);
        tool_strip(t, ui);
    }
    egui::CentralPanel::no_frame().show(ui, |ui| main_view(t, ui));
    settings_window(t, ui);
}

/// Every named widget on screen with its place, less the rail's Guide entry.
fn widgets(view: View, side: Side, size: Vec2, before: bool) -> Vec<(Role, String, Rect)> {
    let mut t = with_bars(terminal());
    (t.view, t.builder.side, t.tips) = (view, side, false);
    let draw = if before { draw_before } else { draw };
    let mut h = Harness::builder()
        .with_size(size)
        .with_context_setup(crate::theme::install)
        .build_ui_state(move |ui, t: &mut Terminal| draw(t, ui), t);
    h.run_steps(4);
    h.query_all_by(|_| true)
        .filter_map(|n| {
            let node = n.accesskit_node();
            let label = node.label()?;
            Some((node.role(), label, n.rect()))
        })
        .filter(|(role, label, _)| !(*role == Role::Button && label == "Guide"))
        .collect()
}

#[test]
fn with_tips_hidden_every_screen_draws_the_bars_it_drew_before() {
    let screens = [
        (View::Chart, Side::Nodes),
        (View::Graph, Side::Nodes),
        (View::Graph, Side::Presets),
        (View::Results, Side::Nodes),
        (View::Options, Side::Nodes),
    ];
    for size in [Vec2::new(960.0, 600.0), Vec2::new(1_440.0, 860.0)] {
        for (view, side) in screens {
            let now = widgets(view, side, size, false);
            assert!(now.len() > 10, "too few widgets to compare: {now:?}");
            assert_eq!(now, widgets(view, side, size, true), "{size:?}");
        }
    }
}

/// Least height the chart keeps at 960 x 600 with the tip bar on, px. It
/// measured 413 px there (470 px without tips) when this test was written.
const MIN_CHART_H: f32 = 400.0;

/// The chart's own background: the largest rectangle filled with `BG`.
fn chart_rect(t: Terminal, size: Vec2) -> Rect {
    use eframe::egui::Shape;
    fn walk(s: &Shape, out: &mut Vec<Rect>) {
        match s {
            Shape::Rect(r) if r.fill == crate::theme::BG => out.push(r.rect),
            Shape::Vec(v) => v.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut h = crate::guide::tests::app_with(t, size);
    h.run_steps(2);
    let mut rects = Vec::new();
    h.output()
        .shapes
        .iter()
        .for_each(|c| walk(&c.shape, &mut rects));
    let area = |r: &Rect| r.width() * r.height();
    rects
        .into_iter()
        .fold(Rect::ZERO, |a, r| if area(&r) > area(&a) { r } else { a })
}

#[test]
fn with_tips_on_the_chart_keeps_its_height_at_the_smallest_window() {
    let size = Vec2::new(960.0, 600.0);
    let mut t = with_bars(terminal());
    (t.view, t.tips) = (View::Chart, true);
    let on = chart_rect(t, size);
    let mut t = with_bars(terminal());
    (t.view, t.tips) = (View::Chart, false);
    let off = chart_rect(t, size);
    assert!(on.height() >= MIN_CHART_H, "the chart is {on:?}");
    assert!(
        off.height() > on.height(),
        "the tip bar takes room: {off:?}"
    );
    // Two lines of tip cost 57 px; a third line would cross this.
    assert!(off.height() - on.height() < 60.0, "{on:?} against {off:?}");
}
