// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Geometry and text of the option charts.

use super::*;
use eframe::egui::{Pos2, Rect, pos2};
use kronos_options::{DriftPoint, StrikeRow};

fn plot(w: f32, h: f32) -> Rect {
    Rect::from_min_max(Pos2::ZERO, pos2(w, h))
}

fn slot(strike: f64, call: f64, put: f64) -> Slot {
    Slot { strike, call, put }
}

fn ladder(n: usize) -> Vec<Slot> {
    (0..n)
        .map(|i| {
            slot(
                1_000.0 + i as f64 * 10.0,
                (i % 5) as f64 * 3.0,
                -((i % 3) as f64),
            )
        })
        .collect()
}

fn point(time_ms: i64, call: f64, put: f64, index: f64) -> DriftPoint {
    DriftPoint {
        time_ms,
        call_net_usd: call,
        put_net_usd: put,
        index,
        ..DriftPoint::default()
    }
}

// ------------------------------------------------------------ bars

#[test]
fn bars_of_neighbouring_strikes_never_overlap() {
    for n in [1, 2, 7, 50, 400] {
        for w in [37.5, 100.0, 900.0] {
            let slots = ladder(n);
            let b = bars(&slots, plot(w, 200.0));
            assert_eq!(b.len(), n);
            for k in 1..n {
                let right = slot_rect(k - 1, n, plot(w, 200.0)).right();
                for r in [b[k].call, b[k].put].into_iter().flatten() {
                    assert!(r.left() > right - 1e-3, "n {n} w {w} slot {k}");
                }
                for r in [b[k - 1].call, b[k - 1].put].into_iter().flatten() {
                    assert!(r.right() < right + 1e-3, "n {n} w {w} slot {k}");
                    let next = slot_rect(k, n, plot(w, 200.0)).left();
                    assert!(r.right() < next, "bars keep a gap at n {n} w {w}");
                }
            }
        }
    }
}

#[test]
fn a_zero_value_draws_no_bar() {
    let b = bars(
        &[slot(100.0, 0.0, -5.0), slot(110.0, 4.0, 0.0)],
        plot(200.0, 100.0),
    );
    assert!(b[0].call.is_none());
    assert!(b[0].put.is_some());
    assert!(b[1].call.is_some());
    assert!(b[1].put.is_none());
}

#[test]
fn the_zero_line_splits_the_height_by_the_largest_call_and_put() {
    let slots = [slot(100.0, 300.0, -50.0), slot(110.0, 120.0, -100.0)];
    let s = bar_scale(&slots, plot(200.0, 400.0));
    assert!((s.zero_y - 300.0).abs() < 1e-3, "got {}", s.zero_y);
    assert_eq!(s.top_usd, 300.0);
    assert_eq!(s.bottom_usd, -100.0);
    let b = bars(&slots, plot(200.0, 400.0));
    let call = b[0].call.unwrap();
    assert!(call.top().abs() < 1e-3 && (call.bottom() - 300.0).abs() < 1e-3);
    let put = b[1].put.unwrap();
    assert!((put.top() - 300.0).abs() < 1e-3 && (put.bottom() - 400.0).abs() < 1e-3);
}

#[test]
fn only_calls_put_the_zero_line_at_the_bottom() {
    let s = bar_scale(&[slot(100.0, 5.0, 0.0)], plot(100.0, 80.0));
    assert!((s.zero_y - 80.0).abs() < 1e-3);
}

// ------------------------------------------------------------ markers

#[test]
fn markers_land_between_the_right_strikes() {
    let slots = [
        slot(100.0, 1.0, -1.0),
        slot(110.0, 1.0, -1.0),
        slot(120.0, 1.0, -1.0),
    ];
    let p = plot(300.0, 100.0);
    assert_eq!(marker_x(&slots, 110.0, p), Some(150.0));
    let x = marker_x(&slots, 105.0, p).unwrap();
    assert!((x - 100.0).abs() < 1e-3, "got {x}");
    let x = marker_x(&slots, 117.5, p).unwrap();
    assert!((x - 225.0).abs() < 1e-3, "got {x}");
    assert_eq!(marker_x(&slots, 99.0, p), None);
    assert_eq!(marker_x(&slots, 121.0, p), None);
    assert_eq!(marker_x(&slots, f64::NAN, p), None);
}

#[test]
fn the_hovered_slot_is_the_one_under_the_pointer() {
    let p = plot(300.0, 100.0);
    assert_eq!(slot_at(0.0, 3, p), Some(0));
    assert_eq!(slot_at(150.0, 3, p), Some(1));
    assert_eq!(slot_at(299.9, 3, p), Some(2));
    assert_eq!(slot_at(300.5, 3, p), None);
    assert_eq!(slot_at(-1.0, 3, p), None);
    assert_eq!(slot_at(10.0, 0, p), None);
}

// ------------------------------------------------------------ labels

#[test]
fn label_thinning_never_lets_two_labels_overlap() {
    for slot_w in [0.5_f32, 3.0, 11.0, 40.0, 120.0] {
        for label_w in [20.0_f32, 44.0, 70.0] {
            let gap = 8.0;
            let k = label_stride(slot_w, label_w, gap);
            assert!(k >= 1);
            // Centres of two shown labels are k slots apart.
            let apart = k as f32 * slot_w;
            assert!(
                apart >= label_w + gap,
                "slot {slot_w} label {label_w} stride {k}"
            );
            if k > 1 {
                let tighter = (k - 1) as f32 * slot_w;
                assert!(tighter < label_w + gap, "stride is the smallest that fits");
            }
        }
    }
    assert_eq!(label_stride(0.0, 20.0, 8.0), usize::MAX);
    assert_eq!(label_stride(f32::NAN, 20.0, 8.0), usize::MAX);
}

// ------------------------------------------------------------ text

#[test]
fn compact_money_carries_a_sign_and_a_unit() {
    assert_eq!(money(-6_820_000.0), "-$6.82M");
    assert_eq!(money(950.0), "+$950");
    assert_eq!(money(0.0), "$0");
    assert_eq!(money(-0.3), "$0");
    assert_eq!(money(1_200_000_000.0), "+$1.2B");
    assert_eq!(money(335_800.0), "+$335.8K");
    assert_eq!(money(-256_700.0), "-$256.7K");
    assert_eq!(money(45_000.0), "+$45K");
    assert_eq!(money(999.6), "+$1K");
    assert_eq!(money(999_960.0), "+$1M");
    assert_eq!(money(f64::NAN), "n/a");
    assert_eq!(money(f64::INFINITY), "n/a");
}

#[test]
fn strikes_prices_coins_and_times_read_plainly() {
    assert_eq!(strike(60_000.0), "60,000");
    assert_eq!(strike(58_412.37), "58,412");
    assert_eq!(strike(2.5), "2.5");
    assert_eq!(strike(0.18), "0.18");
    assert_eq!(strike(950.0), "950");
    assert_eq!(strike(f64::NAN), "n/a");
    assert_eq!(price(58_412.37), "$58,412");
    assert_eq!(coins(12_345.6, "BTC"), "12,346 BTC");
    assert_eq!(coins(12.34, "ETH"), "12.3 ETH");
    assert_eq!(coins(1.5, "SOL"), "1.50 SOL");
    assert_eq!(coins(f64::NAN, "SOL"), "n/a");
    assert_eq!(thousands(1_234_567), "1,234,567");
    assert_eq!(thousands(12), "12");
    // 2026-11-30 12:00:00 UTC plus 7 s.
    assert_eq!(hms(1_796_040_007_000), "12:00:07");
}

#[test]
fn the_hover_line_names_the_strike_and_both_sides() {
    assert_eq!(
        hover_line(&slot(60_000.0, 1_200_000.0, -400_000.0)),
        "Strike 60,000: calls +$1.2M, puts -$400K, net +$800K"
    );
}

#[test]
fn the_window_keeps_strikes_within_25_percent_of_spot() {
    let row = |strike: f64| StrikeRow {
        strike,
        call_gex_usd_per_1pct: 2.0,
        put_gex_usd_per_1pct: -1.0,
        call_dex_usd: 20.0,
        put_dex_usd: -10.0,
        ..StrikeRow::default()
    };
    let rows: Vec<StrikeRow> = [70.0, 75.0, 100.0, 125.0, 130.0]
        .into_iter()
        .map(row)
        .collect();
    let g = window(&rows, 100.0, gex_pair);
    assert_eq!(
        g.iter().map(|s| s.strike).collect::<Vec<_>>(),
        [75.0, 100.0, 125.0]
    );
    assert_eq!(g[0].call, 2.0);
    let d = window(&rows, 100.0, dex_pair);
    assert_eq!(d[1].put, -10.0);
    assert!(window(&rows, f64::NAN, gex_pair).is_empty());
    assert!(window(&rows, 0.0, gex_pair).is_empty());
}

// ------------------------------------------------------------ drift scales

#[test]
fn drift_scales_handle_flat_and_single_point_series() {
    assert_eq!(usd_range(&[]), (-1.0, 1.0));
    assert_eq!(usd_range(&[point(1, 0.0, 0.0, 100.0)]), (-1.0, 1.0));
    assert_eq!(usd_range(&[point(1, 5.0, -2.0, 100.0)]), (-2.0, 5.0));
    assert_eq!(usd_range(&[point(1, f64::NAN, 3.0, 100.0)]), (0.0, 3.0));
    assert_eq!(index_range(&[]), None);
    assert_eq!(index_range(&[point(1, 0.0, 0.0, f64::NAN)]), None);
    let (lo, hi) = index_range(&[point(1, 0.0, 0.0, 100.0)]).unwrap();
    assert!(lo < 100.0 && hi > 100.0);
    assert_eq!(
        index_range(&[point(1, 0.0, 0.0, 100.0), point(2, 0.0, 0.0, 104.0)]),
        Some((100.0, 104.0))
    );
    let p = plot(100.0, 50.0);
    assert_eq!(y_of(0.0, -1.0, 1.0, p), 25.0);
    assert_eq!(y_of(5.0, 5.0, 5.0, p), 25.0);
    assert_eq!(x_of(5, 0, 10, p), 50.0);
    assert_eq!(x_of(5, 10, 10, p), 0.0);
}

// ------------------------------------------------------------ odd input

#[test]
fn nothing_panics_on_empty_one_strike_or_nan_input() {
    let p = plot(200.0, 100.0);
    assert!(bars(&[], p).is_empty());
    let s = bar_scale(&[], p);
    assert_eq!(s.zero_y, 50.0);
    assert_eq!(marker_x(&[], 100.0, p), None);
    let one = [slot(100.0, 3.0, -1.0)];
    assert_eq!(bars(&one, p).len(), 1);
    assert_eq!(marker_x(&one, 100.0, p), Some(100.0));
    assert_eq!(marker_x(&one, 101.0, p), None);
    let nan = [
        slot(f64::NAN, f64::NAN, f64::NAN),
        slot(110.0, f64::INFINITY, -2.0),
    ];
    let b = bars(&nan, p);
    assert!(b[0].call.is_none() && b[0].put.is_none());
    assert!(b[1].call.is_none());
    assert!(b[1].put.is_some());
    let zero = bar_scale(&[slot(100.0, 0.0, 0.0)], p);
    assert_eq!(zero.zero_y, 50.0);
    let tiny = plot(0.0, 0.0);
    assert_eq!(bars(&one, tiny).len(), 1, "a plot of no size still answers");
}

#[test]
fn the_drift_axis_ends_at_the_newest_trade_not_at_its_bucket_end() {
    // 14:00 UTC on 2026-11-30, the newest trade at 14:01:05 in the bucket
    // that ends at 14:05.
    let t14 = 1_796_047_200_000;
    let pts = [point(t14 + 300_000, 1.0, 0.0, 100.0)];
    let end = drift_end_ms(&pts, t14 - 600_000, Some(t14 + 65_000));
    assert_eq!(end, t14 + 65_000);
    assert_eq!(crate::fmt::hm(end), "14:01");
    // Without a newest time the bucket end is all there is.
    assert_eq!(drift_end_ms(&pts, t14, None), t14 + 300_000);
    // No trades: the axis spans 1 ms, never into the future.
    assert_eq!(drift_end_ms(&[], t14, None), t14 + 1);
    assert_eq!(
        drift_end_ms(&pts, t14 + 65_000, Some(t14 + 65_000)),
        t14 + 65_001
    );
}

#[test]
fn a_marker_label_sits_right_of_its_line_or_left_at_the_plot_edge() {
    let plot = Rect::from_min_max(pos2(100.0, 50.0), pos2(500.0, 250.0));
    // Room on the right: 4 px after the line, at the top plus the offset.
    assert_eq!(marker_label_pos(200.0, plot, 30.0, 14.0), pos2(204.0, 64.0));
    // 480 + 4 + 30 would pass the right edge at 500: the label goes left.
    assert_eq!(marker_label_pos(480.0, plot, 30.0, 0.0), pos2(446.0, 50.0));
    // Exactly fitting stays on the right.
    assert_eq!(marker_label_pos(466.0, plot, 30.0, 0.0), pos2(470.0, 50.0));
}
