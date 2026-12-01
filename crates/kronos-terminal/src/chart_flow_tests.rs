// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::chart::{ChartInput, ChartState, Overlays};
use egui_kittest::{Harness, kittest::Queryable};
use kronos_core::{Evaluation, Preset};

fn bar(t: i64, buy: Option<f64>, sell: Option<f64>) -> Bar {
    let mut b = Bar::ohlcv(
        t * 60_000 + 1_700_000_000_000,
        100.0,
        101.0,
        99.0,
        100.5,
        10.0,
    );
    b.buy_volume = buy;
    b.sell_volume = sell;
    b
}

fn plain(t: i64) -> Bar {
    bar(t, None, None)
}

#[test]
fn delta_is_buy_minus_sell_only_with_both_sides() {
    assert_eq!(bar_delta(&bar(0, Some(7.0), Some(3.0))), Some(4.0));
    assert_eq!(bar_delta(&bar(0, Some(3.0), Some(7.0))), Some(-4.0));
    assert_eq!(bar_delta(&bar(0, Some(3.0), None)), None);
    assert_eq!(bar_delta(&bar(0, None, Some(3.0))), None);
    assert_eq!(bar_delta(&bar(0, Some(f64::NAN), Some(3.0))), None);
    assert_eq!(bar_delta(&plain(0)), None);
}

#[test]
fn mixed_view_keeps_gaps_and_scales_to_the_largest() {
    let bars = [
        bar(0, Some(10.0), Some(4.0)),
        plain(1),
        bar(2, Some(1.0), Some(9.0)),
        bar(3, Some(5.0), Some(5.0)),
    ];
    let d = deltas(&bars);
    assert_eq!(d, vec![Some(6.0), None, Some(-8.0), Some(0.0)]);
    let m = max_abs(&d, None).unwrap();
    assert_eq!(m, 8.0);
    assert_eq!(signed_height(6.0, m, 20.0), 15.0);
    assert_eq!(signed_height(-8.0, m, 20.0), -20.0);
    assert_eq!(signed_height(0.0, m, 20.0), 0.0);
}

#[test]
fn all_none_view_has_no_extent() {
    let d = deltas(&[plain(0), plain(1)]);
    assert_eq!(d, vec![None, None]);
    assert_eq!(max_abs(&d, None), None);
    assert_eq!(max_abs(&[], None), None);
}

#[test]
fn forming_delta_counts_toward_the_extent() {
    let d = deltas(&[plain(0)]);
    assert_eq!(max_abs(&d, Some(-3.0)), Some(3.0));
    assert_eq!(max_abs(&d, Some(f64::NAN)), None);
    let d = deltas(&[bar(0, Some(2.0), Some(1.0))]);
    assert_eq!(max_abs(&d, Some(-3.0)), Some(3.0));
}

#[test]
fn single_candle_fills_the_half_height() {
    let d = deltas(&[bar(0, Some(2.0), Some(5.0))]);
    let m = max_abs(&d, None).unwrap();
    assert_eq!(signed_height(-3.0, m, 25.0), -25.0);
}

#[test]
fn zero_deltas_give_zero_height_and_no_division_by_zero() {
    let d = deltas(&[bar(0, Some(5.0), Some(5.0))]);
    let m = max_abs(&d, None).unwrap();
    assert_eq!(m, 0.0);
    assert_eq!(signed_height(0.0, m, 25.0), 0.0);
    assert_eq!(signed_height(1.0, 0.0, 25.0), 0.0);
}

#[test]
fn tiny_nonzero_delta_stays_one_pixel_tall() {
    assert_eq!(signed_height(0.001, 1000.0, 20.0), 1.0);
    assert_eq!(signed_height(-0.001, 1000.0, 20.0), -1.0);
}

#[test]
fn strip_height_is_zero_when_off_and_capped_on_small_plots() {
    assert_eq!(strip_height(false, 900.0), 0.0);
    assert_eq!(strip_height(true, 900.0), DELTA_H);
    assert!(
        (strip_height(true, MIN_PLOT_FOR_DELTA) - DELTA_H.min(MIN_PLOT_FOR_DELTA * 0.3)).abs()
            < 1e-3
    );
}

#[test]
fn strip_is_off_on_small_or_broken_plots() {
    assert_eq!(strip_height(true, MIN_PLOT_FOR_DELTA - 1.0), 0.0);
    assert_eq!(strip_height(true, 200.0), 0.0);
    assert_eq!(strip_height(true, 0.0), 0.0);
    assert_eq!(strip_height(true, -50.0), 0.0);
    assert_eq!(strip_height(true, f32::NAN), 0.0);
}

#[test]
fn pane_rects_stack_without_overlap_and_fill_the_plot() {
    let plot = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(800.0, 500.0));
    for delta_h in [0.0, strip_height(true, plot.height())] {
        let r = pane_rects(plot, delta_h);
        assert_eq!(r.price.top(), plot.top());
        assert_eq!(r.delta.top(), r.price.bottom());
        assert_eq!(r.vol.top(), r.delta.bottom());
        assert_eq!(r.rsi.top(), r.vol.bottom());
        assert_eq!(r.rsi.bottom(), plot.bottom());
        assert_eq!(r.delta.height(), delta_h);
        assert!(r.price.height() > r.vol.height() && r.rsi.height() > 0.0);
    }
    let off = pane_rects(plot, 0.0);
    assert!(
        (off.price.height() - 500.0 * 0.68).abs() < 1e-3,
        "no strip: the old split"
    );
}

#[test]
fn the_empty_text_gets_shorter_on_a_narrow_strip() {
    assert_eq!(empty_text(1000.0), EMPTY_TEXT);
    assert!(empty_text(300.0).len() < EMPTY_TEXT.len());
    assert!(empty_text(300.0).starts_with("No recorded order flow"));
}

#[test]
fn the_hovered_candle_shows_its_signed_delta() {
    assert_eq!(
        delta_readout(&bar(0, Some(7.0), Some(3.0))).as_deref(),
        Some("Delta +4.00")
    );
    assert_eq!(
        delta_readout(&bar(0, Some(3.0), Some(7.0))).as_deref(),
        Some("Delta -4.00")
    );
    assert_eq!(
        delta_readout(&bar(0, Some(5.0), Some(5.0))).as_deref(),
        Some("Delta 0")
    );
    assert_eq!(delta_readout(&plain(0)), None);
}

#[test]
fn qty_is_compact() {
    assert_eq!(qty(0.0), "0");
    assert_eq!(qty(812.4), "812");
    assert_eq!(qty(12_400.0), "12.4k");
    assert_eq!(qty(-3_210_000.0), "-3.21M");
    assert_eq!(qty(0.25), "0.25");
    assert_eq!(qty(f64::NAN), "-");
}

fn window(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let mut b = plain(i as i64);
            b.high = 101.0 + i as f64;
            b
        })
        .collect()
}

#[test]
fn profile_key_moves_with_the_window_and_is_stable_otherwise() {
    let all = window(30);
    let a = profile_key(&all[0..20]).unwrap();
    assert_eq!(a, profile_key(&all[0..20]).unwrap());
    assert_ne!(a, profile_key(&all[1..21]).unwrap());
    assert_ne!(a, profile_key(&all[0..21]).unwrap());
    assert_ne!(a, profile_key(&all[0..19]).unwrap());
    let mut grown = all[0..20].to_vec();
    grown[19].volume += 1.0;
    assert_ne!(a, profile_key(&grown).unwrap());
    // A corrected candle in the middle, same ends, same count, same last volume.
    let mut fixed = all[0..20].to_vec();
    fixed[10].high += 0.5;
    assert_ne!(a, profile_key(&fixed).unwrap());
    let mut other_coin = all[0..20].to_vec();
    other_coin[5].volume += 3.0;
    assert_ne!(a, profile_key(&other_coin).unwrap());
    assert_eq!(profile_key(&[]), None);
}

#[test]
fn cache_rebuilds_only_when_the_window_changes() {
    let all = window(30);
    let mut c = ProfileCache::default();
    assert!(c.get(&all[0..20]).is_some());
    assert!(c.get(&all[0..20]).is_some());
    assert_eq!(c.recomputes, 1);
    assert!(c.get(&all[2..22]).is_some());
    assert_eq!(c.recomputes, 2);
    assert!(c.get(&[]).is_none());
}

#[test]
fn profile_widths_fullest_bin_is_full_and_empty_bins_get_none() {
    let w = profile_widths(&[0.0, 5.0, 10.0, 2.5, f64::NAN], 40.0);
    assert_eq!(w, vec![0.0, 20.0, 40.0, 10.0, 0.0]);
    assert_eq!(profile_widths(&[0.0, 0.0], 40.0), vec![0.0, 0.0]);
    assert!(profile_widths(&[], 40.0).is_empty());
}

#[test]
fn value_area_membership_uses_the_bin_middle() {
    let p = Profile {
        lo: 100.0,
        hi: 104.0,
        bins: vec![1.0; 4],
    };
    // Bin middles are 100.5, 101.5, 102.5, 103.5.
    assert!(!in_value_area(&p, 0, (101.0, 103.0)));
    assert!(in_value_area(&p, 1, (101.0, 103.0)));
    assert!(in_value_area(&p, 2, (101.0, 103.0)));
    assert!(!in_value_area(&p, 3, (101.0, 103.0)));
    assert!(!in_value_area(&p, 1, (f64::NAN, f64::NAN)));
}

struct Toggles(ChartState);

#[test]
fn the_two_toggles_flip_their_state() {
    let mut h = Harness::builder()
        .with_size(Vec2::new(200.0, 200.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            |ui, s: &mut Toggles| {
                overlay_toggle(ui, &mut s.0.show_delta, "DELTA", "taker");
                overlay_toggle(ui, &mut s.0.show_profile, "PROF", "profile");
            },
            Toggles(ChartState::default()),
        );
    h.run();
    assert!(h.state().0.show_delta);
    assert!(!h.state().0.show_profile);
    h.get_by_label("DELTA").click();
    h.run();
    h.get_by_label("PROF").click();
    h.run();
    assert!(!h.state().0.show_delta);
    assert!(h.state().0.show_profile);
}

fn shape_texts(shapes: &[eframe::egui::epaint::ClippedShape]) -> Vec<String> {
    use eframe::egui::Shape;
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

struct ChartCase {
    bars: Vec<Bar>,
    st: ChartState,
}

fn chart_texts(bars: Vec<Bar>, profile: bool) -> Vec<String> {
    let preset = Preset::example_band_reclaim("BTC");
    let compiled = preset.check().expect("example preset is valid");
    let eval: Evaluation = preset.evaluate(&compiled, &bars);
    let overlays = Overlays::new(&bars);
    let mut st = ChartState::default();
    st.show_profile = profile;
    let mut h = Harness::builder()
        .with_size(Vec2::new(1000.0, 700.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            move |ui, s: &mut ChartCase| {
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
                crate::chart::show(ui, &mut s.st, &input);
            },
            ChartCase { bars, st },
        );
    h.run();
    shape_texts(&h.output().shapes)
}

fn candles(n: usize, split: bool) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let mut b = plain(i as i64);
            if split {
                b.buy_volume = Some(6.0);
                b.sell_volume = Some(4.0);
            }
            b
        })
        .collect()
}

#[test]
fn empty_state_text_shows_when_no_candle_has_a_split() {
    let texts = chart_texts(candles(60, false), false);
    assert!(texts.iter().any(|t| t == EMPTY_TEXT), "{texts:?}");
    assert!(texts.iter().any(|t| *t == DeltaText::recorded().label));
}

#[test]
fn empty_state_text_is_gone_when_candles_have_a_split() {
    let texts = chart_texts(candles(60, true), false);
    assert!(!texts.iter().any(|t| t == EMPTY_TEXT), "{texts:?}");
    assert!(texts.iter().any(|t| *t == DeltaText::recorded().label));
    assert!(
        texts.iter().any(|t| t == "2"),
        "max |delta| is 6 - 4 = 2: {texts:?}"
    );
}

#[test]
fn profile_label_appears_only_when_the_profile_is_on() {
    let bars = window(60);
    let poc = indicators::poc(&indicators::volume_profile(&bars[..], 48).unwrap());
    let label = crate::fmt::px(poc);
    assert!(!chart_texts(bars.clone(), false).contains(&label));
    let on = chart_texts(bars, true);
    assert!(on.contains(&label), "{label} {on:?}");
}

/// Texts of a chart that shows `bars[..end]` with `offset` candles scrolled back.
fn chart_texts_at(bars: Vec<Bar>, end: usize, offset: usize) -> Vec<String> {
    let preset = Preset::example_band_reclaim("BTC");
    let compiled = preset.check().expect("example preset is valid");
    let eval: Evaluation = preset.evaluate(&compiled, &bars);
    let overlays = Overlays::new(&bars);
    let mut st = ChartState::default();
    st.offset = offset;
    let mut h = Harness::builder()
        .with_size(Vec2::new(1000.0, 700.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            move |ui, s: &mut ChartCase| {
                let input = ChartInput {
                    bars: &s.bars,
                    end,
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
                crate::chart::show(ui, &mut s.st, &input);
            },
            ChartCase { bars, st },
        );
    h.run();
    shape_texts(&h.output().shapes)
}

#[test]
fn the_delta_strip_never_reads_past_the_replay_cursor_or_the_scroll_offset() {
    // Quiet candles (delta 2) first, then a huge delta in the last ten candles.
    let mut bars = candles(60, true);
    for b in bars.iter_mut().skip(50) {
        b.buy_volume = Some(1_000.0);
        b.sell_volume = Some(0.0);
    }
    let replay = chart_texts_at(bars.clone(), 50, 0);
    assert!(replay.iter().any(|t| t == "2"), "{replay:?}");
    assert!(
        !replay.iter().any(|t| t == "1.0k"),
        "future leaked: {replay:?}"
    );
    let scrolled = chart_texts_at(bars.clone(), 60, 10);
    assert!(scrolled.iter().any(|t| t == "2"), "{scrolled:?}");
    assert!(!scrolled.iter().any(|t| t == "1.0k"), "{scrolled:?}");
    let live = chart_texts_at(bars, 60, 0);
    assert!(live.iter().any(|t| t == "1.0k"), "{live:?}");
}

#[test]
fn the_profile_never_reads_past_the_replay_cursor() {
    let mut bars = window(60);
    for b in bars.iter_mut().skip(50) {
        b.high = 5_000.0;
        b.volume = 1e6;
    }
    let seen = bars[..50].to_vec();
    let poc = indicators::poc(&indicators::volume_profile(&seen, 48).unwrap());
    let label = crate::fmt::px(poc);
    let preset = Preset::example_band_reclaim("BTC");
    let compiled = preset.check().unwrap();
    let eval: Evaluation = preset.evaluate(&compiled, &bars);
    let overlays = Overlays::new(&bars);
    let mut st = ChartState::default();
    st.show_profile = true;
    let mut h = Harness::builder()
        .with_size(Vec2::new(1000.0, 700.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            move |ui, s: &mut ChartCase| {
                let input = ChartInput {
                    bars: &s.bars,
                    end: 50,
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
                crate::chart::show(ui, &mut s.st, &input);
            },
            ChartCase { bars, st },
        );
    h.run();
    let texts = shape_texts(&h.output().shapes);
    assert!(texts.contains(&label), "{label} {texts:?}");
}

#[test]
fn delta_bars_sit_under_their_candles() {
    use crate::chart::Scale;
    use eframe::egui::Shape;
    let bars = candles(12, true);
    let sc = Scale {
        left: 10.0,
        bar_w: 20.0,
        start: 7,
    };
    let rect = Rect::from_min_size(Pos2::new(10.0, 300.0), Vec2::new(300.0, 70.0));
    let want: Vec<f32> = (0..12).map(|k| sc.x(7 + k)).collect();
    let text = DeltaText::recorded();
    let mut h = Harness::builder()
        .with_size(Vec2::new(400.0, 400.0))
        .with_context_setup(crate::theme::install)
        .build_ui(move |ui| {
            draw_delta(ui.painter(), &sc, rect, (&bars, 0.0), None, &text);
        });
    h.run();
    let mut xs: Vec<f32> = Vec::new();
    for c in &h.output().shapes {
        if let Shape::Rect(r) = &c.shape
            && r.rect.height() < 70.0
            && r.rect.height() > 2.0
            && r.rect.width() < 20.0
        {
            xs.push(r.rect.center().x);
        }
    }
    assert_eq!(xs.len(), 12, "{xs:?}");
    for (x, w) in xs.iter().zip(&want) {
        assert!((x - w).abs() < 1e-3, "{x} vs {w}");
    }
}

// ------------------------------------------------------------------- CVD

fn some(v: &[f64]) -> Vec<Option<f64>> {
    v.iter().map(|x| Some(*x)).collect()
}

#[test]
fn cvd_is_the_running_total_of_the_deltas() {
    assert_eq!(
        cvd_series(&some(&[2.0, -5.0, 4.0])),
        some(&[2.0, -3.0, 1.0])
    );
    assert_eq!(cvd_series(&[]), Vec::<Option<f64>>::new());
}

#[test]
fn cvd_in_view_does_not_change_when_the_view_pans() {
    let split = |k: i64, d: Option<f64>| bar(k, d, d.map(|_| 0.0));
    let ds = [
        Some(10.0),
        Some(10.0),
        None,
        Some(-5.0),
        Some(7.0),
        Some(2.0),
    ];
    let bars: Vec<Bar> = (0..).zip(ds).map(|(k, d)| split(k, d)).collect();
    let full = cvd_series(&deltas(&bars));
    for start in 0..bars.len() {
        let carry = cvd_carry(&bars[..start]);
        let view = cvd_series_from(carry, &deltas(&bars[start..]));
        assert_eq!(view, full[start..], "view from {start}");
    }
    assert_eq!(cvd_carry(&bars[..2]), 20.0);
    assert_eq!(cvd_carry(&bars[..3]), 0.0, "a gap restarts it");
}

#[test]
fn cvd_restarts_from_zero_after_a_candle_without_a_split() {
    let s = cvd_series(&[
        Some(2.0),
        Some(3.0),
        None,
        Some(4.0),
        Some(-1.0),
        None,
        None,
        Some(7.0),
    ]);
    assert_eq!(
        s,
        vec![
            Some(2.0),
            Some(5.0),
            None,
            Some(4.0),
            Some(3.0),
            None,
            None,
            Some(7.0)
        ]
    );
}

#[test]
fn cvd_lines_are_broken_at_a_gap_and_need_two_neighbours() {
    let s = cvd_series(&[
        Some(1.0),
        Some(1.0),
        None,
        Some(1.0),
        None,
        Some(1.0),
        Some(1.0),
        Some(1.0),
    ]);
    assert_eq!(cvd_runs(&s), vec![0..2, 5..8]);
    assert!(cvd_runs(&cvd_series(&[Some(1.0), None, Some(1.0)])).is_empty());
    assert!(cvd_runs(&cvd_series(&[None, None])).is_empty());
    assert!(cvd_runs(&[]).is_empty());
}

#[test]
fn cvd_scale_covers_only_the_drawn_runs() {
    // The lone 99 after the gap is not drawn, so it must not stretch the scale.
    let s = cvd_series(&[Some(1.0), Some(2.0), None, Some(99.0)]);
    let runs = cvd_runs(&s);
    assert_eq!(cvd_extent(&s, &runs), Some((1.0, 3.0)));
    assert_eq!(cvd_extent(&s, &[]), None);
}

#[test]
fn cvd_y_maps_the_extent_to_the_band_and_a_flat_line_to_the_middle() {
    assert_eq!(cvd_y(10.0, 0.0, 10.0, 20.0, 60.0), 20.0);
    assert_eq!(cvd_y(0.0, 0.0, 10.0, 20.0, 60.0), 60.0);
    assert_eq!(cvd_y(5.0, 0.0, 10.0, 20.0, 60.0), 40.0);
    assert_eq!(cvd_y(3.0, 3.0, 3.0, 20.0, 60.0), 40.0);
}

#[test]
fn cvd_label_has_the_name_and_a_signed_compact_value() {
    assert_eq!(cvd_label(1234.0), "CVD +1.2k");
    assert_eq!(cvd_label(-812.0), "CVD -812");
    assert_eq!(cvd_label(0.0), "CVD 0");
}

fn strip_shapes(bars: Vec<Bar>) -> Vec<eframe::egui::epaint::ClippedShape> {
    use crate::chart::Scale;
    let sc = Scale {
        left: 10.0,
        bar_w: 20.0,
        start: 0,
    };
    let rect = Rect::from_min_size(Pos2::new(10.0, 300.0), Vec2::new(500.0, 70.0));
    let text = DeltaText::recorded();
    let mut h = Harness::builder()
        .with_size(Vec2::new(600.0, 400.0))
        .with_context_setup(crate::theme::install)
        .build_ui(move |ui| draw_delta(ui.painter(), &sc, rect, (&bars, 0.0), None, &text));
    h.run();
    h.output().shapes.clone()
}

fn cvd_lines(shapes: &[eframe::egui::epaint::ClippedShape]) -> Vec<Vec<Pos2>> {
    use eframe::egui::Shape;
    shapes
        .iter()
        .filter_map(|c| match &c.shape {
            Shape::LineSegment { .. } => None,
            Shape::Path(p) if p.stroke.width == 1.5 && p.points.len() > 1 => Some(p.points.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_strip_draws_one_line_per_unbroken_run_inside_itself() {
    let mut bars = candles(8, true);
    bars[3] = plain(3);
    let shapes = strip_shapes(bars);
    let lines = cvd_lines(&shapes);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0].len(), 3);
    assert_eq!(lines[1].len(), 4);
    for p in lines.iter().flatten() {
        assert!(p.y >= 300.0 && p.y <= 370.0, "{p:?}");
    }
    let t = shape_texts(&shapes);
    assert!(t.iter().any(|x| x == "CVD +8.00"), "{t:?}");
    assert!(t.iter().any(|x| *x == DeltaText::recorded().label));
}

#[test]
fn the_strip_draws_no_cvd_with_fewer_than_two_neighbouring_splits() {
    let mut bars = candles(5, false);
    bars[1] = bar(1, Some(6.0), Some(4.0));
    bars[3] = bar(3, Some(6.0), Some(4.0));
    let shapes = strip_shapes(bars);
    assert!(cvd_lines(&shapes).is_empty());
    assert!(!shape_texts(&shapes).iter().any(|x| x.starts_with("CVD")));
}

// ----------------------------------------------------------------- AVWAP

fn day_bars(hours: &[i64]) -> Vec<Bar> {
    hours
        .iter()
        .map(|h| Bar::ohlcv(h * 3_600_000, 1.0, 1.0, 1.0, 1.0, 1.0))
        .collect()
}

#[test]
fn avwap_runs_break_at_nan_and_at_each_day_start() {
    let bars = day_bars(&[20, 21, 22, 23, 24, 25, 26, 48, 49]);
    let nan = f64::NAN;
    let vals = [1.0, 1.0, nan, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    // Day 0: 20, 21, nan, 23. Day 1: 24, 25, 26. Day 2: 48, 49.
    assert_eq!(avwap_runs(&bars, &vals), vec![0..2, 4..7, 7..9]);
}

#[test]
fn avwap_runs_need_two_points_and_ignore_a_short_value_list() {
    let bars = day_bars(&[10, 11, 24, 25]);
    assert!(avwap_runs(&bars, &[f64::NAN; 4]).is_empty());
    assert!(avwap_runs(&bars, &[1.0, f64::NAN, 1.0, f64::NAN]).is_empty());
    assert_eq!(avwap_runs(&bars, &[1.0, 1.0]), vec![0..2]);
    assert!(avwap_runs(&[], &[]).is_empty());
}

#[test]
fn avwap_runs_start_mid_day_without_inventing_a_day_start() {
    let bars = day_bars(&[30, 31, 32]);
    assert_eq!(avwap_runs(&bars, &[2.0, 2.0, 2.0]), vec![0..3]);
}

fn avwap_lines(on: bool) -> Vec<Vec<Pos2>> {
    use eframe::egui::{Shape, epaint::ColorMode};
    // Hourly candles over 3.5 days, so there are day starts to break at.
    let bars: Vec<Bar> = (0..84)
        .map(|h| Bar::ohlcv(h * 3_600_000, 100.0, 101.0, 99.0, 100.5, 10.0))
        .collect();
    let preset = Preset::example_band_reclaim("BTC");
    let compiled = preset.check().unwrap();
    let eval: Evaluation = preset.evaluate(&compiled, &bars);
    let overlays = Overlays::new(&bars);
    let mut st = ChartState::default();
    st.show_avwap = on;
    st.show_delta = false;
    let mut h = Harness::builder()
        .with_size(Vec2::new(1000.0, 700.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            move |ui, s: &mut ChartCase| {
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
                crate::chart::show(ui, &mut s.st, &input);
            },
            ChartCase { bars, st },
        );
    h.run();
    h.output()
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            Shape::Path(p)
                if p.stroke.width == 1.5
                    && matches!(p.stroke.color, ColorMode::Solid(c) if c == crate::theme::SIGNAL) =>
            {
                Some(p.points.clone())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn avwap_is_off_by_default_and_draws_a_broken_line_when_on() {
    assert!(!ChartState::default().show_avwap);
    assert!(avwap_lines(false).is_empty());
    let lines = avwap_lines(true);
    assert!(lines.len() >= 2, "one piece per day: {}", lines.len());
    for pair in lines.windows(2) {
        let (a, b) = (pair[0].last().unwrap(), pair[1].first().unwrap());
        assert!(b.x > a.x, "the pieces do not join");
    }
}

#[test]
fn the_avwap_series_is_computed_with_the_overlays() {
    let bars = day_bars(&[20, 21, 22, 23, 24, 25]);
    let ov = Overlays::new(&bars);
    assert_eq!(ov.avwap.len(), bars.len());
    let direct = indicators::anchored_vwap(&bars, indicators::Anchor::Day);
    for (a, b) in ov.avwap.iter().zip(&direct) {
        assert!(a.to_bits() == b.to_bits());
    }
}

// --------------------------------------------------------------- toggles

#[test]
fn the_fp_and_avwap_toggles_flip_their_state() {
    let mut h = Harness::builder()
        .with_size(Vec2::new(200.0, 400.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            |ui, s: &mut Toggles| toggle_column(ui, &mut s.0),
            Toggles(ChartState::default()),
        );
    h.run();
    assert!(!h.state().0.show_footprint && !h.state().0.show_avwap);
    h.get_by_label("FP").click();
    h.run();
    assert!(h.state().0.show_footprint && !h.state().0.show_avwap);
    h.get_by_label("AVWAP").click();
    h.run();
    assert!(h.state().0.show_footprint && h.state().0.show_avwap);
    h.get_by_label("FP").click();
    h.run();
    assert!(!h.state().0.show_footprint && h.state().0.show_avwap);
}

#[test]
fn the_column_keeps_the_old_toggles_and_their_order() {
    let mut h = Harness::builder()
        .with_size(Vec2::new(200.0, 400.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            |ui, s: &mut Toggles| toggle_column(ui, &mut s.0),
            Toggles(ChartState::default()),
        );
    h.run();
    for name in ["BB", "FIB", "SIG", "TRD", "DELTA", "PROF", "FP", "AVWAP"] {
        h.get_by_label(name);
    }
    h.get_by_label("BB").click();
    h.get_by_label("PROF").click();
    h.run();
    let st = &h.state().0;
    assert!(!st.show_bb && st.show_profile && st.show_fib && st.show_delta);
}

#[path = "chart_flow_edge_tests.rs"]
mod edge;
