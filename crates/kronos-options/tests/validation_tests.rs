// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Validation (b): our Black-76 delta and gamma against Bybit's own greeks.
//! tests/fixtures/bybit-chain-btc.json is 12 rows cut from
//! the full capture bybit-tickers-btc-full.json, which is not part of this
//! repository. The ignored test reads a full capture of your own: save the
//! answer of the Bybit option tickers call to a file and put its path in env
//! KRONOS_OPT_FULL.
//!
//! Row filter: 0.05 < |delta| < 0.95 and openInterest > 0. Percentiles are
//! nearest rank. Gamma error is relative: |ours / bybit - 1|.

use kronos_options::black76::{delta, gamma, year_fraction};
use kronos_options::symbol::parse_bybit;
use serde_json::Value;

const MS_PER_DAY: f64 = 86_400_000.0;
const MIN_ABS_DELTA: f64 = 0.05;
const MAX_ABS_DELTA: f64 = 0.95;
const MAX_MEDIAN_DELTA_ERR: f64 = 0.01;
const MAX_MEDIAN_GAMMA_REL_ERR: f64 = 0.05;

struct Check {
    symbol: String,
    days_left: f64,
    delta_err: f64,
    gamma_rel_err: f64,
    /// Bybit gamma / (our gamma * days left).
    day_scaled_ratio: f64,
}

fn s(row: &Value, key: &str) -> f64 {
    row[key].as_str().unwrap().parse().unwrap()
}

/// One check per row that passes the filter. `price_key` picks the price
/// used as F: "underlyingPrice" (the forward) or "indexPrice" (spot).
fn checks(raw: &str, price_key: &str) -> Vec<Check> {
    let v: Value = serde_json::from_str(raw).unwrap();
    let now = v["time"].as_i64().unwrap();
    let mut out = Vec::new();
    for row in v["result"]["list"].as_array().unwrap() {
        let theirs_d = s(row, "delta");
        let keep = theirs_d.abs() > MIN_ABS_DELTA && theirs_d.abs() < MAX_ABS_DELTA;
        if !keep || s(row, "openInterest") <= 0.0 {
            continue;
        }
        let symbol = row["symbol"].as_str().unwrap().to_string();
        let inst = parse_bybit(&symbol).unwrap();
        let t = year_fraction(now, inst.expiry_ms);
        let (f, iv) = (s(row, price_key), s(row, "markIv"));
        let ours_d = delta(f, inst.strike, iv, t, inst.call).unwrap();
        let ours_g = gamma(f, inst.strike, iv, t).unwrap();
        let days_left = (inst.expiry_ms - now) as f64 / MS_PER_DAY;
        out.push(Check {
            symbol,
            days_left,
            delta_err: (ours_d - theirs_d).abs(),
            gamma_rel_err: (ours_g / s(row, "gamma") - 1.0).abs(),
            day_scaled_ratio: s(row, "gamma") / (ours_g * days_left),
        });
    }
    out
}

fn pct(values: &[f64], p: f64) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let rank = ((p * v.len() as f64).ceil() as usize).clamp(1, v.len());
    v[rank - 1]
}

fn report(label: &str, c: &[Check]) -> (f64, f64) {
    let d: Vec<f64> = c.iter().map(|x| x.delta_err).collect();
    let g: Vec<f64> = c.iter().map(|x| x.gamma_rel_err).collect();
    if c.is_empty() {
        println!("{label}: no rows");
        return (0.0, 0.0);
    }
    println!(
        "{label}: n={} delta abs err median {:.2e} p95 {:.2e} max {:.2e} | gamma rel err median {:.2e} p95 {:.2e} max {:.2e}",
        c.len(),
        pct(&d, 0.5),
        pct(&d, 0.95),
        pct(&d, 1.0),
        pct(&g, 0.5),
        pct(&g, 0.95),
        pct(&g, 1.0)
    );
    (pct(&d, 0.5), pct(&g, 0.5))
}

/// Splits the rows at one day left, where Bybit's gamma rule changes.
fn split(c: Vec<Check>) -> (Vec<Check>, Vec<Check>) {
    c.into_iter().partition(|x| x.days_left < 1.0)
}

fn check_all(raw: &str) {
    let all = checks(raw, "underlyingPrice");
    let (med_d, med_g) = report("forward, all rows", &all);
    report("index as F, all rows", &checks(raw, "indexPrice"));
    let (short, long) = split(all);
    report("forward, under 1 day left", &short);
    report("forward, 1 day or more left", &long);
    let ratios: Vec<f64> = short.iter().map(|x| x.day_scaled_ratio).collect();
    if !ratios.is_empty() {
        println!(
            "under 1 day: bybit gamma / (ours * days left) median {:.5} min {:.5} max {:.5} ({})",
            pct(&ratios, 0.5),
            pct(&ratios, 0.0),
            pct(&ratios, 1.0),
            short[0].symbol
        );
    }
    assert!(med_d < MAX_MEDIAN_DELTA_ERR, "median delta error {med_d}");
    assert!(
        med_g < MAX_MEDIAN_GAMMA_REL_ERR,
        "median gamma error {med_g}"
    );
    for x in &long {
        assert!(
            x.delta_err < 0.002 && x.gamma_rel_err < 0.01,
            "{}",
            x.symbol
        );
    }
    for x in &short {
        assert!((x.day_scaled_ratio - 1.0).abs() < 0.01, "{}", x.symbol);
    }
}

#[test]
fn bybit_greeks_on_the_fixture() {
    let raw = include_str!("fixtures/bybit-chain-btc.json");
    assert_eq!(checks(raw, "underlyingPrice").len(), 11);
    check_all(raw);
}

#[test]
#[ignore = "reads the full capture named by env KRONOS_OPT_FULL"]
fn bybit_greeks_on_the_full_capture() {
    let path = std::env::var("KRONOS_OPT_FULL").expect("set KRONOS_OPT_FULL");
    let raw = std::fs::read_to_string(&path).unwrap();
    println!("file {path}");
    check_all(&raw);
}
