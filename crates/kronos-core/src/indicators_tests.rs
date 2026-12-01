// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Tests for the anchored VWAP.

use super::*;

const H: i64 = 3_600_000;
const D: i64 = 86_400_000;
/// 2025-01-01 00:00 UTC, a Wednesday.
const JAN_1_2025: i64 = 1_735_689_600_000;
/// 2025-01-30 00:00 UTC.
const JAN_30_2025: i64 = 1_738_195_200_000;
/// 2024-01-31 00:00 UTC.
const JAN_31_2024: i64 = 1_706_659_200_000;

fn series(t0: i64, step: i64, n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let c = 100.0 + (i as f64 * 0.37).sin() * 4.0;
            Bar::ohlcv(
                t0 + i as i64 * step,
                c - 0.2,
                c + 1.0,
                c - 1.0,
                c,
                5.0 + (i % 7) as f64,
            )
        })
        .collect()
}

fn typical(b: &Bar) -> f64 {
    (b.high + b.low + b.close) / 3.0
}

fn vwap_of(bars: &[Bar]) -> f64 {
    let pv: f64 = bars.iter().map(|b| typical(b) * b.volume).sum();
    pv / bars.iter().map(|b| b.volume).sum::<f64>()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn day_is_nan_until_the_first_boundary_then_restarts_each_day() {
    // Starts at 12:00 on Jan 1, so Jan 1 is a partial day. Jan 2 begins at index 12.
    let bars = series(JAN_1_2025 + 12 * H, H, 60);
    let out = anchored_vwap(&bars, Anchor::Day);
    assert!(out[..12].iter().all(|v| v.is_nan()), "{:?}", &out[..12]);
    assert!(close(out[12], typical(&bars[12])));
    assert!(close(out[15], vwap_of(&bars[12..=15])));
    assert!(close(out[35], vwap_of(&bars[12..=35])));
    assert!(close(out[36], typical(&bars[36])), "new day restarts");
    assert!(close(out[59], vwap_of(&bars[36..=59])));
}

#[test]
fn partial_first_period_is_never_shown() {
    let bars = series(JAN_1_2025 + 12 * H, H, 11);
    assert!(anchored_vwap(&bars, Anchor::Day).iter().all(|v| v.is_nan()));
}

#[test]
fn week_starts_on_monday() {
    // Daily candles from Wed Jan 1. Monday Jan 6 is index 5, Monday Jan 13 is index 12.
    let bars = series(JAN_1_2025, D, 20);
    let out = anchored_vwap(&bars, Anchor::Week);
    assert!(
        out[..5].iter().all(|v| v.is_nan()),
        "Sunday is not a boundary"
    );
    assert!(close(out[5], typical(&bars[5])));
    assert!(close(out[11], vwap_of(&bars[5..=11])));
    assert!(close(out[12], typical(&bars[12])));
    assert!(close(out[18], vwap_of(&bars[12..=18])));
    assert!(close(out[19], typical(&bars[19])), "next Monday restarts");
}

#[test]
fn month_restarts_on_the_first_in_a_normal_year() {
    // Jan 30, Jan 31, Feb 1 (index 2) ... Mar 1 is index 30.
    let bars = series(JAN_30_2025, D, 40);
    let out = anchored_vwap(&bars, Anchor::Month);
    assert!(out[..2].iter().all(|v| v.is_nan()));
    assert!(close(out[2], typical(&bars[2])));
    assert!(close(out[29], vwap_of(&bars[2..=29])));
    assert!(close(out[30], typical(&bars[30])));
    assert!(close(out[39], vwap_of(&bars[30..=39])));
}

#[test]
fn month_handles_a_leap_february() {
    // Jan 31, Feb 1 (index 1) ... Feb 29 (index 29), Mar 1 (index 30).
    let bars = series(JAN_31_2024, D, 40);
    let out = anchored_vwap(&bars, Anchor::Month);
    assert!(out[0].is_nan());
    assert!(close(out[29], vwap_of(&bars[1..=29])));
    assert!(close(out[30], typical(&bars[30])));
}

#[test]
fn zero_volume_is_nan_and_the_next_traded_candle_recovers() {
    let mut bars = series(JAN_1_2025, H, 30);
    for b in &mut bars[24..26] {
        b.volume = 0.0;
    }
    let out = anchored_vwap(&bars, Anchor::Day);
    assert!(out[24].is_nan() && out[25].is_nan());
    assert!(close(out[26], typical(&bars[26])));
    assert!(anchored_vwap(&[], Anchor::Day).is_empty());
}

#[test]
fn never_looks_ahead() {
    let bars = series(JAN_1_2025 + 5 * H, H, 120);
    for anchor in [Anchor::Day, Anchor::Week, Anchor::Month] {
        let full = anchored_vwap(&bars, anchor);
        for cut in [1, 30, 60, 119] {
            let part = anchored_vwap(&bars[..cut], anchor);
            for (a, b) in part.iter().zip(&full) {
                assert!(a.to_bits() == b.to_bits(), "{anchor:?} cut {cut}");
            }
        }
    }
}

#[test]
fn anchor_uses_snake_case_names() {
    for (a, s) in [
        (Anchor::Day, "\"day\""),
        (Anchor::Week, "\"week\""),
        (Anchor::Month, "\"month\""),
    ] {
        assert_eq!(serde_json::to_string(&a).unwrap(), s);
        assert_eq!(serde_json::from_str::<Anchor>(s).unwrap(), a);
    }
}
