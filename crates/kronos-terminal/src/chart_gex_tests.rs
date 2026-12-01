// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The GEX levels on the chart: the levels and their labels, lines against
//! edge notes, label stacking, the status line in every state, the switch,
//! and a rendered chart at both window sizes. Scripted source, no network.

use std::sync::Arc;

use eframe::egui::{Pos2, Rect, Shape, Vec2};
use egui_kittest::{Harness, kittest::Queryable};
use kronos_core::{Bar, Evaluation, Preset};
use kronos_options::{Totals, Venue};

use super::*;
use crate::chart::{ChartInput, ChartState, Overlays};
use crate::options_link::tests::{FakeSource, T0, inline_link};
use crate::options_link::{NOT_LISTED, OptionsLink};

const KEY: &str =
    "Estimates of where option hedging is heaviest. Hover the GEX switch for what each line means.";

fn chain_data(call: Option<f64>, put: Option<f64>, flip: Option<f64>) -> ChainData {
    ChainData {
        totals: Totals {
            top_call_gamma_strike: call,
            top_put_gamma_strike: put,
            ..Totals::default()
        },
        flip,
        ..ChainData::default()
    }
}

fn level(kind: LevelKind, price: f64) -> Level {
    Level { kind, price }
}

/// A pane 100 px to 500 px high showing prices 90 to 110.
fn pane() -> Pane {
    Pane {
        rect: Rect::from_min_max(Pos2::new(0.0, 100.0), Pos2::new(800.0, 500.0)),
        lo: 90.0,
        hi: 110.0,
    }
}

// ------------------------------------------------------------ levels and labels

#[test]
fn the_three_levels_and_their_labels_come_from_the_chain() {
    let c = chain_data(Some(60_000.0), Some(58_000.0), Some(59_041.3));
    let got = levels(&c);
    let texts: Vec<String> = got.iter().map(Level::label).collect();
    assert_eq!(
        texts,
        ["call gamma 60,000", "put gamma 58,000", "gamma flip 59,041"]
    );
    let colors: Vec<_> = got.iter().map(Level::color).collect();
    assert_eq!(colors, [GREEN, RED, TEXT]);
}

#[test]
fn a_missing_or_broken_level_is_left_out() {
    let c = chain_data(None, Some(58_000.0), None);
    assert_eq!(levels(&c), [level(LevelKind::Put, 58_000.0)]);
    let c = chain_data(Some(f64::NAN), None, Some(f64::INFINITY));
    assert!(levels(&c).is_empty());
    assert!(levels(&ChainData::default()).is_empty());
}

#[test]
fn the_edge_note_names_the_level_and_the_side() {
    let flip = level(LevelKind::Flip, 63_563.0);
    assert_eq!(flip.edge_text(true), "gamma flip 63,563, above the view");
    let put = level(LevelKind::Put, 2.5);
    assert_eq!(put.edge_text(false), "put gamma 2.5, below the view");
}

// ------------------------------------------------------------ lines and notes

#[test]
fn levels_in_view_are_lines_and_the_others_edge_notes() {
    let all = [
        level(LevelKind::Call, 120.0),
        level(LevelKind::Put, 95.0),
        level(LevelKind::Flip, 80.0),
    ];
    let (lines, notes) = place(&all, &pane());
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].0, all[1]);
    assert!((lines[0].1 - 400.0).abs() < 1e-3, "95 sits 3/4 down");
    let texts: Vec<(&str, bool)> = notes.iter().map(|n| (n.text.as_str(), n.above)).collect();
    assert_eq!(
        texts,
        [
            ("call gamma 120, above the view", true),
            ("gamma flip 80, below the view", false)
        ]
    );
    assert_eq!((notes[0].color, notes[1].color), (GREEN, TEXT));
}

#[test]
fn a_level_on_the_pane_edge_is_a_line() {
    let edges = [level(LevelKind::Call, 110.0), level(LevelKind::Put, 90.0)];
    let (lines, notes) = place(&edges, &pane());
    assert_eq!((lines.len(), notes.len()), (2, 0));
}

// ------------------------------------------------------------ label stacking

fn assert_apart(tops: &[f32], h: f32) {
    let mut sorted = tops.to_vec();
    sorted.sort_by(f32::total_cmp);
    for w in sorted.windows(2) {
        assert!(w[1] - w[0] >= h + LABEL_GAP - 1e-3, "{tops:?}");
    }
}

#[test]
fn labels_far_apart_stay_on_their_lines() {
    let tops = stack_label_tops(&[300.0, 120.0, 200.0], 12.0, 500.0);
    assert_eq!(tops, [294.0, 114.0, 194.0]);
}

#[test]
fn the_lower_of_two_close_labels_moves_down() {
    let tops = stack_label_tops(&[204.0, 200.0], 12.0, 500.0);
    assert_eq!(tops[1], 194.0, "the upper one stays");
    assert_eq!(tops[0], 194.0 + 12.0 + LABEL_GAP);
}

#[test]
fn stacked_labels_never_overlap_and_stay_above_the_bottom() {
    let cases: [&[f32]; 5] = [
        &[200.0, 200.0, 200.0],
        &[200.0, 201.0, 199.5],
        &[498.0, 497.0, 499.0],
        &[100.0, 108.0, 116.0],
        &[300.0],
    ];
    for ys in cases {
        let tops = stack_label_tops(ys, 12.0, 500.0);
        assert_eq!(tops.len(), ys.len());
        assert_apart(&tops, 12.0);
        assert!(tops.iter().all(|t| t + 12.0 <= 500.0 + 1e-3), "{tops:?}");
    }
    assert!(stack_label_tops(&[], 12.0, 500.0).is_empty());
}

// ------------------------------------------------------------ status line

fn link_at(venue: Venue) -> (Arc<FakeSource>, OptionsLink) {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    l.set_venue(venue);
    (src, l)
}

#[test]
fn before_the_first_answer_it_says_loading() {
    for (venue, name) in [(Venue::Bybit, "Bybit"), (Venue::Deribit, "Deribit")] {
        let (_, mut l) = link_at(venue);
        let v = frame(&mut l, "BTC", true, false, T0).expect("on");
        assert_eq!(v.status, format!("GEX: loading option data from {name}."));
        assert!(v.levels.is_empty());
    }
}

#[test]
fn with_data_it_names_the_source_the_time_and_what_the_lines_mean() {
    let (_, mut l) = link_at(Venue::Bybit);
    frame(&mut l, "BTC", true, false, T0);
    let v = frame(&mut l, "BTC", true, false, T0 + 1).expect("on");
    let want = format!("GEX from Bybit options, 12:00 UTC. {KEY}");
    assert_eq!(v.status, want);
    // The fixture chain has calls and puts at every strike, so both strikes.
    let kinds: Vec<_> = v.levels.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, [LevelKind::Call, LevelKind::Put]);
}

#[test]
fn the_deribit_sentence_shows_only_for_deribit() {
    let (_, mut l) = link_at(Venue::Deribit);
    frame(&mut l, "BTC", true, false, T0);
    let v = frame(&mut l, "BTC", true, false, T0 + 1).expect("on");
    let want = format!("GEX from Deribit options, 12:00 UTC. {KEY} Open interest is 8 hours old.");
    assert_eq!(v.status, want);
    assert_eq!(
        ready_text(Venue::Bybit, T0),
        format!("GEX from Bybit options, 12:00 UTC. {KEY}")
    );
}

#[test]
fn a_coin_without_options_says_so() {
    for (venue, name) in [(Venue::Bybit, "Bybit"), (Venue::Deribit, "Deribit")] {
        let (src, mut l) = link_at(venue);
        src.push_chain(Err(NOT_LISTED.into()));
        frame(&mut l, "DOGE", true, false, T0);
        let v = frame(&mut l, "DOGE", true, false, T0 + 1).expect("on");
        let want = format!("GEX: no options are listed for DOGE on {name}.");
        assert_eq!(v.status, want);
        assert!(v.levels.is_empty());
    }
}

#[test]
fn an_error_without_data_says_when_it_tries_again() {
    for (venue, name) in [(Venue::Bybit, "Bybit"), (Venue::Deribit, "Deribit")] {
        let (src, mut l) = link_at(venue);
        src.push_chain(Err("timeout".into()));
        frame(&mut l, "BTC", true, false, T0);
        let v = frame(&mut l, "BTC", true, false, T0 + 1).expect("on");
        let want = format!("GEX: could not load from {name}. Next try in 60 s.");
        assert_eq!(v.status, want);
        let later = view(&l, "BTC", T0 + 30_001);
        let want = format!("GEX: could not load from {name}. Next try in 30 s.");
        assert_eq!(later.status, want);
    }
}

#[test]
fn a_failed_refresh_with_old_data_says_so_and_keeps_the_levels() {
    let (src, mut l) = link_at(Venue::Bybit);
    frame(&mut l, "BTC", true, false, T0);
    frame(&mut l, "BTC", true, false, T0 + 1);
    src.push_chain(Err("timeout".into()));
    // The next chain is due 60 s after the first began; it fails.
    frame(&mut l, "BTC", true, false, T0 + 60_000);
    let v = frame(&mut l, "BTC", true, false, T0 + 60_001).expect("on");
    let want = format!(
        "GEX from Bybit options, 12:00 UTC. {KEY} The last refresh failed. Next try in 60 s."
    );
    assert_eq!(v.status, want);
    assert_eq!(v.levels.len(), 2, "the old levels stay drawn");
    let later = view(&l, "BTC", T0 + 90_001);
    assert!(
        later.status.ends_with("Next try in 30 s."),
        "{}",
        later.status
    );
}

#[test]
fn the_chart_asks_for_a_repaint_only_when_something_can_change() {
    let (src, mut l) = link_at(Venue::Bybit);
    // Off or in replay: never.
    assert_eq!(repaint_after_ms(&l, false, false, T0), None);
    assert_eq!(repaint_after_ms(&l, true, true, T0), None);
    // A job in flight: soon, to pick up its answer.
    frame(&mut l, "BTC", true, false, T0);
    assert_eq!(repaint_after_ms(&l, true, false, T0), Some(POLL_MS));
    // Loaded: when the next chain is due, 60 s after the first began.
    frame(&mut l, "BTC", true, false, T0 + 1);
    assert_eq!(repaint_after_ms(&l, true, false, T0 + 1), Some(59_999));
    assert_eq!(repaint_after_ms(&l, true, true, T0 + 1), None);
    // Failed: every second, for the countdown in the status line.
    src.push_chain(Err("timeout".into()));
    frame(&mut l, "BTC", true, false, T0 + 60_000);
    frame(&mut l, "BTC", true, false, T0 + 60_001);
    assert_eq!(
        repaint_after_ms(&l, true, false, T0 + 60_001),
        Some(POLL_MS)
    );
}

#[test]
fn a_coin_without_options_repaints_only_when_the_next_try_is_due() {
    let (src, mut l) = link_at(Venue::Bybit);
    src.push_chain(Err(NOT_LISTED.into()));
    frame(&mut l, "DOGE", true, false, T0);
    frame(&mut l, "DOGE", true, false, T0 + 1);
    let due = repaint_after_ms(&l, true, false, T0 + 1);
    assert!(due.is_some_and(|ms| ms > POLL_MS), "{due:?}");
}

#[test]
fn in_replay_nothing_is_drawn_or_fetched() {
    let (src, mut l) = link_at(Venue::Bybit);
    let v = frame(&mut l, "BTC", true, true, T0).expect("on");
    assert_eq!(
        v.status,
        "GEX levels are live data. They are hidden in replay."
    );
    assert!(v.levels.is_empty());
    assert!(src.chain_calls().is_empty() && src.trade_calls().is_empty());
}

#[test]
fn off_fetches_nothing_and_on_fetches_the_chain_at_once() {
    let (src, mut l) = link_at(Venue::Bybit);
    for k in 0..10 {
        assert!(frame(&mut l, "BTC", false, false, T0 + k * 60_000).is_none());
    }
    assert!(src.chain_calls().is_empty() && src.trade_calls().is_empty());
    frame(&mut l, "BTC", true, false, T0 + 600_000);
    assert_eq!(src.chain_calls().len(), 1);
    assert!(
        src.trade_calls().is_empty(),
        "the chart never asks for trades"
    );
}

// ------------------------------------------------------------ the switch

struct Toggles(ChartState);

#[test]
fn the_gex_switch_is_on_by_default_and_flips_through_the_column() {
    // On from the start, so the option levels are on the chart without hunting for a switch.
    assert!(ChartState::default().show_gex);
    let mut h = Harness::builder()
        .with_size(Vec2::new(200.0, 500.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            |ui, s: &mut Toggles| crate::chart_flow::toggle_column(ui, &mut s.0),
            Toggles(ChartState::default()),
        );
    h.run();
    h.get_by_label("GEX").click();
    h.run();
    assert!(!h.state().0.show_gex);
    assert!(!h.state().0.show_avwap, "the AVWAP switch is untouched");
    h.get_by_label("GEX").click();
    h.run();
    assert!(h.state().0.show_gex);
}

// ------------------------------------------------------------ rendered chart

struct Case {
    bars: Vec<Bar>,
    st: ChartState,
    gex: GexView,
}

fn shape_texts(shapes: &[eframe::egui::epaint::ClippedShape]) -> Vec<String> {
    fn walk(s: &Shape, out: &mut Vec<String>) {
        match s {
            Shape::Text(t) => out.push(t.galley.text().to_string()),
            Shape::Vec(v) => v.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

/// Texts of one chart frame with the GEX switch as given.
fn chart_texts(size: Vec2, on: bool, gex: GexView) -> Vec<String> {
    let mut st = ChartState::default();
    st.show_gex = on;
    st.show_avwap = true;
    shape_texts(&chart_shapes(size, st, gex))
}

/// The shapes of one chart frame, in paint order, with the chart state as given.
fn chart_shapes(
    size: Vec2,
    st: ChartState,
    gex: GexView,
) -> Vec<eframe::egui::epaint::ClippedShape> {
    let bars: Vec<Bar> = (0..120)
        .map(|k| Bar::ohlcv(k * 60_000, 100.0, 101.0, 99.0, 100.5, 10.0))
        .collect();
    let preset = Preset::example_band_reclaim("BTC");
    let compiled = preset.check().expect("example preset is valid");
    let eval: Evaluation = preset.evaluate(&compiled, &bars);
    let overlays = Overlays::new(&bars);
    let mut h = Harness::builder()
        .with_size(size)
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            move |ui, s: &mut Case| {
                let input = ChartInput {
                    bars: &s.bars,
                    end: s.bars.len(),
                    forming: None,
                    forming_delta: None,
                    eval: &eval,
                    preset: &preset,
                    overlays: &overlays,
                    trades: &[],
                    trade_offset: 0,
                    range_edges: None,
                    manual: &[],
                    flow: None,
                };
                crate::chart::show_with(ui, &mut s.st, &input, Some(&s.gex));
            },
            Case { bars, st, gex },
        );
    h.run();
    h.output().shapes.clone()
}

fn sample_view() -> GexView {
    GexView {
        levels: vec![
            level(LevelKind::Call, 100.6),
            level(LevelKind::Put, 100.5),
            level(LevelKind::Flip, 150.0),
        ],
        status: ready_text(Venue::Deribit, T0),
    }
}

#[test]
fn the_chart_draws_the_levels_at_both_window_sizes() {
    for size in [Vec2::new(960.0, 600.0), Vec2::new(1440.0, 860.0)] {
        let t = chart_texts(size, true, sample_view());
        let status = ready_text(Venue::Deribit, T0);
        for want in ["call gamma 100.6", "put gamma 100.5"] {
            assert!(t.iter().any(|x| x == want), "{size:?}: {t:?}");
        }
        assert!(t.iter().any(|x| x == "gamma flip 150, above the view"));
        assert!(t.contains(&status), "{size:?}: the status line is drawn");
    }
}

#[test]
fn with_the_switch_off_the_chart_draws_no_level() {
    let t = chart_texts(Vec2::new(960.0, 600.0), false, sample_view());
    assert!(!t.iter().any(|x| x.contains("gamma")), "{t:?}");
}

/// Every shape, nested ones included, in paint order.
fn flat(shapes: &[eframe::egui::epaint::ClippedShape]) -> Vec<Shape> {
    fn walk(s: &Shape, out: &mut Vec<Shape>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|x| walk(x, out)),
            other => out.push(other.clone()),
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

/// A dash of a GEX level line: a short flat 1 px segment in a level colour.
fn is_gex_dash(s: &Shape) -> bool {
    let Shape::LineSegment { points, stroke } = s else {
        return false;
    };
    let len = points[1].x - points[0].x;
    points[0].y == points[1].y
        && len > 0.0
        && len <= 4.5
        && stroke.width == 1.0
        && [GREEN, RED, TEXT].contains(&stroke.color)
}

/// The body of an up candle of the fixture: a rectangle filled green.
fn is_candle_body(s: &Shape) -> bool {
    matches!(s, Shape::Rect(r) if r.fill == GREEN)
}

#[test]
fn the_level_lines_are_painted_before_the_candles_and_the_footprint() {
    for footprint in [false, true] {
        let mut st = ChartState::default();
        st.show_gex = true;
        st.show_footprint = footprint;
        st.visible = crate::chart_footprint::min_visible(footprint);
        let shapes = flat(&chart_shapes(Vec2::new(960.0, 600.0), st, sample_view()));
        let last_dash = shapes.iter().rposition(is_gex_dash);
        let first_body = shapes.iter().position(is_candle_body);
        let (Some(dash), Some(body)) = (last_dash, first_body) else {
            panic!("footprint {footprint}: dash {last_dash:?}, body {first_body:?}");
        };
        assert!(dash < body, "footprint {footprint}: a line over a candle");
    }
}

/// Levels at the foot of the fixture's prices, where the labels meet the
/// status line, and one below the view.
fn low_view() -> GexView {
    GexView {
        levels: vec![
            level(LevelKind::Call, 99.05),
            level(LevelKind::Put, 99.0),
            level(LevelKind::Flip, 50.0),
        ],
        status: ready_text(Venue::Deribit, T0),
    }
}

/// The GEX texts of one frame at 960 x 600 with their painted rectangles.
fn gex_text_boxes(gex: GexView) -> Vec<(String, Rect)> {
    let mut st = ChartState::default();
    st.show_gex = true;
    st.show_avwap = true;
    let shapes = flat(&chart_shapes(Vec2::new(960.0, 600.0), st, gex));
    let status = ready_text(Venue::Deribit, T0);
    let wanted = |t: &str| t.contains("gamma") || t == status || t.contains("VWAP");
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t) if wanted(t.galley.text()) => {
                let r = t.galley.rect.translate(t.pos.to_vec2());
                Some((t.galley.text().to_string(), r))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn at_the_smallest_window_no_gex_text_overlaps_another() {
    for gex in [sample_view(), low_view()] {
        let boxes = gex_text_boxes(gex);
        assert_eq!(
            boxes.len(),
            4,
            "two labels, one edge note, the status: {boxes:?}"
        );
        for (i, (a, ra)) in boxes.iter().enumerate() {
            assert!(
                ra.max.x <= 960.0 && ra.max.y <= 600.0,
                "{a} runs off the window"
            );
            for (b, rb) in &boxes[i + 1..] {
                assert!(
                    !ra.shrink(0.5).intersects(rb.shrink(0.5)),
                    "{a:?} overlaps {b:?}"
                );
            }
        }
    }
}
