// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use kronos_options::black76::{MS_PER_YEAR, d1, delta, gamma, norm_cdf, norm_pdf, year_fraction};
use kronos_options::symbol::parse_deribit;

/// Reference values of the standard normal CDF (from erfc in double precision).
const CDF_POINTS: [(f64, f64); 9] = [
    (0.0, 0.5),
    (1.0, 0.841_344_746_068_542_9),
    (-1.0, 0.158_655_253_931_457_05),
    (-1.96, 0.024_997_895_148_220_435),
    (3.0, 0.998_650_101_968_369_9),
    (-3.0, 0.001_349_898_031_630_094_6),
    (0.5, 0.691_462_461_274_013_1),
    (-6.0, 9.865_876_450_376_946e-10),
    (8.0, 0.999_999_999_999_999_3),
];

#[test]
fn cdf_matches_known_values() {
    for (x, want) in CDF_POINTS {
        let got = norm_cdf(x);
        assert!((got - want).abs() < 1e-12, "N({x}) = {got}, want {want}");
    }
    // The four values named in the brief, to 7 decimals.
    assert!((norm_cdf(1.0) - 0.841_344_7).abs() < 1e-7);
    assert!((norm_cdf(-1.96) - 0.024_997_9).abs() < 1e-7);
    assert!((norm_cdf(3.0) - 0.998_650_1).abs() < 1e-7);
    assert_eq!(norm_cdf(0.0), 0.5);
}

#[test]
fn cdf_tails_and_symmetry() {
    assert_eq!(norm_cdf(-40.0), 0.0);
    assert_eq!(norm_cdf(40.0), 1.0);
    assert!(norm_cdf(f64::NAN).is_nan());
    for i in -80..=80 {
        let x = f64::from(i) * 0.1;
        assert!((norm_cdf(x) + norm_cdf(-x) - 1.0).abs() < 1e-14, "x = {x}");
    }
    assert!((norm_pdf(0.0) - 0.398_942_280_401_432_7).abs() < 1e-15);
}

#[test]
fn year_is_365_days() {
    assert_eq!(MS_PER_YEAR, 31_536_000_000.0);
    assert_eq!(year_fraction(0, 31_536_000_000), 1.0);
    assert!(year_fraction(10, 5) < 0.0);
}

const F: f64 = 60_000.0;
const T: f64 = 0.1;
const IV: f64 = 0.55;

#[test]
fn put_call_delta_parity_and_equal_gamma() {
    for k in [30_000.0, 55_000.0, 60_000.0, 65_000.0, 120_000.0] {
        let c = delta(F, k, IV, T, true).unwrap();
        let p = delta(F, k, IV, T, false).unwrap();
        assert!((c - p - 1.0).abs() < 1e-15, "k = {k}");
        assert!(c > 0.0 && c < 1.0 && p < 0.0 && p > -1.0);
        assert!(gamma(F, k, IV, T).unwrap() > 0.0);
    }
}

#[test]
fn gamma_is_the_slope_of_delta() {
    let h = 1.0; // 1 quote unit of forward move
    for k in [45_000.0, 58_000.0, 60_000.0, 70_000.0] {
        let up = delta(F + h, k, IV, T, true).unwrap();
        let dn = delta(F - h, k, IV, T, true).unwrap();
        let fd = (up - dn) / (2.0 * h);
        let g = gamma(F, k, IV, T).unwrap();
        assert!((fd / g - 1.0).abs() < 1e-6, "k = {k}: fd {fd} vs gamma {g}");
    }
}

#[test]
fn delta_rises_with_forward() {
    let mut last = 0.0;
    for i in 1..200 {
        let f = f64::from(i) * 1_000.0;
        let d = delta(f, 60_000.0, IV, T, true).unwrap();
        assert!(d >= last, "f = {f}");
        last = d;
    }
}

#[test]
fn deep_in_and_out_of_the_money() {
    assert!(delta(F, 1_000.0, IV, T, true).unwrap() > 1.0 - 1e-12);
    assert!(delta(F, 1_000.0, IV, T, false).unwrap().abs() < 1e-12);
    assert!(delta(F, 1_000_000.0, IV, T, true).unwrap() < 1e-12);
    assert!((delta(F, 1_000_000.0, IV, T, false).unwrap() + 1.0).abs() < 1e-12);
    assert!(gamma(F, 1_000_000.0, IV, T).unwrap() < 1e-20);
}

#[test]
fn tiny_time() {
    let t = 1.0 / MS_PER_YEAR; // one millisecond
    assert!(delta(F, 59_000.0, IV, t, true).unwrap() > 1.0 - 1e-12);
    assert!(delta(F, 61_000.0, IV, t, true).unwrap() < 1e-12);
    let g = gamma(F, F, IV, t).unwrap();
    assert!(g.is_finite() && g > 0.0);
    // At the money d1 is about 0, so the delta stays near one half.
    assert!((delta(F, F, IV, t, true).unwrap() - 0.5).abs() < 1e-3);
}

#[test]
fn bad_inputs_give_none() {
    let bad = [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    for b in bad {
        assert!(d1(b, 1.0, IV, T).is_none());
        assert!(delta(F, b, IV, T, true).is_none());
        assert!(delta(F, 1.0, b, T, false).is_none());
        assert!(gamma(F, 1.0, IV, b).is_none());
    }
}

/// Validation (a). Deribit ticker sample tests/fixtures/deribit-ticker-btc.json
/// (copy of deribit-ticker-sample.json): BTC-26MAR27-40000-C at
/// result.timestamp 1796067496618, underlying_price 58858.49, mark_iv 61.37,
/// greeks.delta 0.90173, greeks.gamma 0.00001 (rounded to 5 decimals).
#[test]
fn validation_deribit_ticker_delta() {
    let raw = include_str!("fixtures/deribit-ticker-btc.json");
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    let r = &v["result"];
    let name = r["instrument_name"].as_str().unwrap();
    let inst = parse_deribit(name).unwrap();
    let now = r["timestamp"].as_i64().unwrap();
    let f = r["underlying_price"].as_f64().unwrap();
    let iv = r["mark_iv"].as_f64().unwrap() / 100.0;
    let t = year_fraction(now, inst.expiry_ms);
    let ours = delta(f, inst.strike, iv, t, true).unwrap();
    let theirs = r["greeks"]["delta"].as_f64().unwrap();
    println!(
        "deribit delta ours {ours:.6} theirs {theirs} error {:.2e}",
        ours - theirs
    );
    assert!((ours - theirs).abs() < 0.001);
    let g = gamma(f, inst.strike, iv, t).unwrap();
    let g_theirs = r["greeks"]["gamma"].as_f64().unwrap();
    // 0.00001 at 5 decimals covers [0.000005, 0.000015).
    assert!((g - g_theirs).abs() <= 0.5e-5, "gamma {g}");
}
