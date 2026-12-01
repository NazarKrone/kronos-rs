// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::chart::{ChartInput, ChartState, Overlays, Pane};
use crate::flow::Recorder;
use crate::flow_footprint::{Footprint, PriceRows, PriceStep};
use crate::flow_store::{Minute, Store};
use eframe::egui::epaint::ClippedShape;
use eframe::egui::{Pos2, Rect, Shape, Vec2};
use egui_kittest::Harness;
use kronos_core::{Bar, Evaluation, Preset};

const H12: i64 = 1_764_000_000_000;
const MIN: i64 = 60_000;

fn cell(lo: f64, hi: f64, buy: f64, sell: f64) -> FpCell {
    FpCell {
        price_lo: lo,
        price_hi: hi,
        buy,
        sell,
    }
}

/// The round number before `n` in 1, 2, 5, 10, 20, 50, ...
fn round_before(n: u32) -> u32 {
    let mag = 10u32.pow(n.ilog10());
    match n / mag {
        1 => mag / 2,
        2 => mag,
        _ => 2 * mag,
    }
}

#[test]
fn the_row_multiple_is_the_smallest_round_number_that_reaches_13_px() {
    assert_eq!(
        row_multiple(0.5, 10.0),
        Some(5),
        "2.5 x 10 = 25 px, 2 x 5 = 10 px is too low"
    );
    assert_eq!(row_multiple(1.0, 13.0), Some(1), "exactly 13 px is enough");
    assert_eq!(row_multiple(1.0, 100.0), Some(1));
    assert_eq!(row_multiple(1.0, 1.0), Some(20));
    assert_eq!(row_multiple(0.1, 0.5), Some(500));
    for (step, ppu) in [
        (0.01, 7.3),
        (0.5, 3.1),
        (10.0, 0.37),
        (1.0, 12.99),
        (2.0, 6.5),
    ] {
        let n = row_multiple(step, ppu).unwrap();
        assert!(
            f64::from(n) * step * ppu >= f64::from(MIN_ROW_H),
            "{step} {ppu} {n}"
        );
        if n > 1 {
            assert!(
                f64::from(round_before(n)) * step * ppu < f64::from(MIN_ROW_H),
                "{step} {ppu} {n}"
            );
        }
    }
}

#[test]
fn the_row_multiple_refuses_a_scale_it_cannot_use() {
    for (step, ppu) in [
        (0.0, 10.0),
        (-1.0, 10.0),
        (1.0, 0.0),
        (1.0, -2.0),
        (f64::NAN, 10.0),
        (1.0, f64::NAN),
        (1.0, f64::INFINITY),
        (f64::INFINITY, 1.0),
        (1.0, 1e-300),
    ] {
        assert_eq!(row_multiple(step, ppu), None, "{step} {ppu}");
        assert_eq!(row_step(step, ppu), None);
    }
}

#[test]
fn the_row_step_is_a_whole_multiple_of_the_footprint_step() {
    let r = row_step(0.5, 10.0).unwrap();
    assert_eq!(r, 2.5);
    assert_eq!(row_step(10.0, 20.0), Some(10.0));
}

#[test]
fn compact_numbers() {
    for (v, want) in [
        (0.0, "0"),
        (0.42, "0.42"),
        (0.004, "<0.01"),
        (0.994, "0.99"),
        (1.0, "1.0"),
        (5.55, "5.5"),
        (9.94, "9.9"),
        (12.0, "12"),
        (12.4, "12"),
        (999.0, "999"),
        (1200.0, "1.2K"),
        (999_600.0, "999.6K"),
        (999_960.0, "1.0M"),
        (3_210_000.0, "3.2M"),
        (f64::NAN, "-"),
        (-1.0, "-"),
    ] {
        assert_eq!(compact(v), want, "{v}");
    }
}

#[test]
fn the_cell_text_is_sell_times_buy() {
    assert_eq!(cell_text(&cell(1.0, 2.0, 12.0, 0.42)), "0.42 x 12");
    assert_eq!(cell_text(&cell(1.0, 2.0, 1234.0, 1.0)), "1.0 x 1.2K");
}

#[test]
fn the_tint_is_clear_at_balance_and_capped_at_the_top() {
    assert_eq!(imbalance_alpha(3.0, 3.0), 0.0);
    assert_eq!(imbalance_alpha(5.0, 0.0), MAX_TINT);
    assert_eq!(imbalance_alpha(0.0, 5.0), MAX_TINT);
    assert!((imbalance_alpha(3.0, 1.0) - 0.5 * MAX_TINT).abs() < 1e-6);
    assert_eq!(imbalance_alpha(3.0, 1.0), imbalance_alpha(1.0, 3.0));
    let mut last = 0.0;
    for buy in [1.0, 2.0, 4.0, 8.0, 100.0] {
        let a = imbalance_alpha(buy, 1.0);
        assert!(a >= last && a <= MAX_TINT, "{buy} {a}");
        last = a;
    }
}

#[test]
fn the_tint_is_safe_without_volume() {
    for (b, s) in [
        (0.0, 0.0),
        (f64::NAN, 1.0),
        (1.0, f64::NAN),
        (-1.0, 0.5),
        (f64::INFINITY, 1.0),
    ] {
        assert_eq!(imbalance_alpha(b, s), 0.0, "{b} {s}");
        assert_eq!(cell_tint(b, s), Color32::TRANSPARENT, "{b} {s}");
    }
}

#[test]
fn the_tint_uses_the_two_direction_tokens() {
    let buy = cell_tint(9.0, 1.0);
    let sell = cell_tint(1.0, 9.0);
    assert_eq!(buy, GREEN.gamma_multiply(imbalance_alpha(9.0, 1.0)));
    assert_eq!(sell, RED.gamma_multiply(imbalance_alpha(1.0, 9.0)));
    assert!(buy.a() > 0 && sell.a() > 0);
    assert!(cell_tint(9.0, 1.0).a() > cell_tint(6.0, 4.0).a());
}

#[test]
fn candles_need_46_px_and_the_texts_say_what_is_missing() {
    assert!(!fits(45.9) && fits(46.0) && fits(80.0));
    assert!(!fits(f32::NAN));
    assert_eq!(
        note_text(false, 0, false),
        Some("Zoom in to see the footprint.")
    );
    assert_eq!(
        note_text(false, 7, false),
        Some("Zoom in to see the footprint.")
    );
    assert_eq!(
        note_text(true, 0, false),
        Some("No recorded footprint in view. It records while the app is open.")
    );
    assert_eq!(note_text(true, 1, false), None);
}

fn pane() -> Pane {
    Pane {
        rect: Rect::from_min_size(Pos2::new(0.0, 100.0), Vec2::new(800.0, 400.0)),
        lo: 0.0,
        hi: 100.0,
    }
}

#[test]
fn the_zones_split_a_slot_and_never_touch_the_next_one() {
    for (left, w) in [(10.0, 46.0), (10.0, 80.0), (3.5, 120.0)] {
        let z = zones(left, w);
        assert!((z.candle_w - 0.2 * w).abs() < 1e-4);
        assert!(
            z.candle_x - z.candle_w / 2.0 >= left,
            "candle inside the slot"
        );
        assert!(z.cells_left > left + z.candle_w, "a gap after the candle");
        assert!(z.cells_right < left + w, "a gap before the next slot");
        assert!(z.cells_right > z.cells_left + 20.0, "room for the cells");
        let next = zones(left + w, w);
        assert!(z.cells_right < next.candle_x - next.candle_w / 2.0);
    }
}

#[test]
fn rows_map_to_their_price_and_the_widest_is_outlined() {
    let pp = pane();
    let z = zones(100.0, 60.0);
    let cells = [
        cell(30.0, 40.0, 1.0, 1.0),
        cell(20.0, 30.0, 6.0, 4.0),
        cell(10.0, 20.0, 2.0, 0.5),
    ];
    let boxes = layout_cells(&z, &pp, &cells);
    assert_eq!(boxes.len(), 3);
    for (b, c) in boxes.iter().zip(&cells) {
        assert_eq!(b.rect.top(), pp.y(c.price_hi));
        assert_eq!(b.rect.bottom(), pp.y(c.price_lo));
        assert_eq!(b.rect.left(), z.cells_left);
        assert_eq!(b.rect.right(), z.cells_right);
        assert_eq!(b.tint, cell_tint(c.buy, c.sell));
    }
    assert_eq!(boxes[1].rect.top(), 100.0 + 400.0 * 0.7);
    assert_eq!(boxes[1].rect.bottom(), 100.0 + 400.0 * 0.8);
    let outlined: Vec<bool> = boxes.iter().map(|b| b.widest).collect();
    assert_eq!(outlined, vec![false, true, false]);
    assert!(
        boxes
            .windows(2)
            .all(|w| w[0].rect.bottom() <= w[1].rect.top() + 1e-3)
    );
    assert_eq!(widest_row(&cells), Some(1));
}

#[test]
fn the_first_of_equal_widest_rows_wins_and_an_empty_list_has_none() {
    let cells = [cell(2.0, 3.0, 2.0, 2.0), cell(1.0, 2.0, 3.0, 1.0)];
    assert_eq!(widest_row(&cells), Some(0));
    assert_eq!(widest_row(&[]), None);
    assert!(layout_cells(&zones(0.0, 50.0), &pane(), &[]).is_empty());
}

fn key(open_ms: i64, row_step: f64, version: u64) -> FpKey {
    FpKey {
        rec: 1,
        version,
        step_ms: MIN,
        open_ms,
        volume_bits: 0,
        row_bits: row_step.to_bits(),
    }
}

#[test]
fn the_cache_builds_once_per_candle_row_step_and_version() {
    let mut c = FpCache::default();
    let make = || Some(vec![cell(1.0, 2.0, 1.0, 1.0)]);
    let k = key(H12, 1.5, 7);
    c.ensure(k, make);
    c.ensure(k, || panic!("built again"));
    assert_eq!(c.builds, 1);
    assert_eq!(c.cells(&k).map(<[_]>::len), Some(1));
    c.ensure(key(H12 + MIN, 1.5, 7), make);
    c.ensure(key(H12 + MIN, 3.0, 7), make);
    assert_eq!(c.builds, 3, "another candle, another row step");
    assert_eq!(c.len(), 3);
    c.ensure(key(H12, 1.5, 8), make);
    assert_eq!(c.builds, 4, "a new recorder version");
    assert_eq!(c.len(), 1, "entries of the old version are dropped");
    assert!(c.cells(&k).is_none());
}

#[test]
fn a_candle_without_a_footprint_is_remembered_too() {
    let mut c = FpCache::default();
    let k = key(H12, 1.0, 1);
    c.ensure(k, || None);
    c.ensure(k, || panic!("asked again"));
    assert_eq!(c.builds, 1);
    assert!(c.cells(&k).is_none());
}

#[test]
fn the_cache_stays_bounded() {
    let mut c = FpCache::default();
    for i in 0..(3 * CACHE_CAP as i64) {
        c.ensure(key(H12 + i * MIN, 1.0, 1), || None);
        assert!(c.len() <= CACHE_CAP);
    }
}

// ------------------------------------------------------------ on the chart

fn aligned(i: usize) -> Bar {
    let rows = i_rows(i);
    let (buy, sell) = rows
        .values()
        .fold((0.0, 0.0), |(b, s), v| (b + v.0, s + v.1));
    Bar::ohlcv(H12 + i as i64 * MIN, 100.0, 101.0, 99.0, 100.5, buy + sell)
}

/// Two price rows (100.0 and 100.5 at step 0.5); the buy of the lower row names the candle.
fn i_rows(i: usize) -> PriceRows {
    PriceRows::from([(200, (100.0 + i as f64, 5.0)), (201, (1.0, 3.0))])
}

fn recorder_for(n: usize, skip: &[usize]) -> Recorder {
    let mut fp = Footprint::new("BTC");
    fp.adopt_step(PriceStep::parse("0.5").unwrap());
    let mut minutes = Vec::new();
    for i in 0..n {
        let b = aligned(i);
        let (buy, sell) = i_rows(i)
            .values()
            .fold((0.0, 0.0), |(b, s), v| (b + v.0, s + v.1));
        minutes.push(Minute {
            t_ms: b.t_ms,
            buy,
            sell,
        });
        if !skip.contains(&i) {
            fp.close(b.t_ms, i_rows(i));
        }
    }
    Recorder::with_parts(Store::from_minutes("BTC", minutes), fp)
}

fn texts(shapes: &[ClippedShape]) -> Vec<String> {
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

struct Case {
    bars: Vec<Bar>,
    st: ChartState,
}

struct Run {
    n: usize,
    end: usize,
    visible: usize,
    on: bool,
    with_flow: bool,
    skip: Vec<usize>,
    forming: bool,
    width: f32,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            n: 60,
            end: 60,
            visible: 24,
            on: true,
            with_flow: true,
            skip: vec![],
            forming: false,
            // 97 px slots at 24 candles: every label of these candles fits.
            width: 2400.0,
        }
    }
}

fn chart_texts(run: Run) -> Vec<String> {
    texts(&chart_run(run).0)
}

/// The shapes of one chart frame and the number of visible candles after it.
fn chart_run(run: Run) -> (Vec<ClippedShape>, usize) {
    let bars: Vec<Bar> = (0..run.n).map(aligned).collect();
    let preset = Preset::example_band_reclaim("BTC");
    let compiled = preset.check().expect("example preset is valid");
    let eval: Evaluation = preset.evaluate(&compiled, &bars);
    let overlays = Overlays::new(&bars);
    let rec = recorder_for(run.n + 1, &run.skip);
    let forming = aligned(run.n);
    let mut st = ChartState::default();
    st.show_footprint = run.on;
    st.visible = run.visible;
    let (end, with_flow, use_forming) = (run.end, run.with_flow, run.forming);
    let mut h = Harness::builder()
        .with_size(Vec2::new(run.width, 800.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            move |ui, s: &mut Case| {
                let input = ChartInput {
                    bars: &s.bars,
                    end,
                    forming: use_forming.then_some(&forming),
                    forming_delta: None,
                    eval: &eval,
                    preset: &preset,
                    overlays: &overlays,
                    trades: &[],
                    trade_offset: 0,
                    range_edges: None,
                    manual: &[],
                    flow: with_flow.then_some(FlowSource {
                        rec: &rec,
                        step_ms: MIN,
                    }),
                };
                crate::chart::show(ui, &mut s.st, &input);
            },
            Case { bars, st },
        );
    h.run();
    (h.output().shapes.clone(), h.state().st.visible)
}

fn text_of(i: usize, row: usize) -> String {
    let rows = i_rows(i);
    let (key, (buy, sell)) = rows.iter().nth(row).map(|(k, v)| (*k, *v)).unwrap();
    cell_text(&cell(key as f64, key as f64 + 1.0, buy, sell))
}

#[test]
fn wide_candles_show_one_cell_text_per_price_row() {
    let t = chart_texts(Run::default());
    for i in [36, 50, 59] {
        assert!(t.contains(&text_of(i, 0)), "candle {i}: {t:?}");
    }
    assert!(t.contains(&text_of(59, 1)));
    assert!(
        !t.iter().any(|x| x == NARROW_TEXT || x == EMPTY_TEXT),
        "{t:?}"
    );
}

#[test]
fn it_is_off_by_default_and_shows_nothing_when_off() {
    assert!(!ChartState::default().show_footprint);
    let t = chart_texts(Run {
        on: false,
        ..Run::default()
    });
    assert!(!t.contains(&text_of(59, 0)));
    assert!(!t.iter().any(|x| x == NARROW_TEXT || x == EMPTY_TEXT));
}

#[test]
fn narrow_candles_get_the_zoom_in_line_and_no_cells() {
    let t = chart_texts(Run {
        visible: 140,
        ..Run::default()
    });
    assert!(t.iter().any(|x| x == NARROW_TEXT), "{t:?}");
    assert!(!t.contains(&text_of(59, 0)));
}

#[test]
fn no_footprint_in_view_gets_the_empty_line() {
    let t = chart_texts(Run {
        with_flow: false,
        ..Run::default()
    });
    assert!(t.iter().any(|x| x == EMPTY_TEXT), "{t:?}");
    let all: Vec<usize> = (0..60).collect();
    let t = chart_texts(Run {
        skip: all,
        ..Run::default()
    });
    assert!(t.iter().any(|x| x == EMPTY_TEXT), "{t:?}");
}

#[test]
fn a_candle_without_a_footprint_is_drawn_normally_beside_one_with() {
    let t = chart_texts(Run {
        skip: vec![58],
        ..Run::default()
    });
    assert!(!t.contains(&text_of(58, 0)));
    assert!(t.contains(&text_of(57, 0)) && t.contains(&text_of(59, 0)));
    assert!(!t.iter().any(|x| x == EMPTY_TEXT));
}

#[test]
fn the_footprint_never_reads_past_the_replay_cursor() {
    let t = chart_texts(Run {
        end: 50,
        ..Run::default()
    });
    assert!(t.contains(&text_of(49, 0)), "{t:?}");
    for i in 50..61 {
        assert!(
            !t.contains(&text_of(i, 0)),
            "candle {i} is after the cursor"
        );
    }
}

#[path = "chart_footprint_view_tests.rs"]
mod view;

#[test]
fn the_forming_candle_is_never_a_footprint() {
    // The recorder holds minute 60 too; the forming candle must not use it.
    let t = chart_texts(Run {
        forming: true,
        ..Run::default()
    });
    assert!(!t.contains(&text_of(60, 0)), "{t:?}");
    assert!(t.contains(&text_of(59, 0)));
}
