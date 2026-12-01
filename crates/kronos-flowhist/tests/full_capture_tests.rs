// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The full 1,500 candle captures, read from the folder named by the
//! environment variable FLOWHIST_FULL_DIR (they are not part of this
//! repository). Ignored by default; run with
//! `FLOWHIST_FULL_DIR=<dir> cargo test --test full_capture_tests -- --ignored --nocapture`.

use kronos_flowhist::symbol::HOUR_MS;
use kronos_flowhist::{parse_klines, splits};

/// When the captures were saved, in ms.
const CAPTURE_NOW_MS: i64 = 1_796_076_934_768;
/// Matches expected: 1,500 Binance rows less the forming one.
const MIN_MATCHES: usize = 1_499;

fn read(name: &str) -> String {
    let dir = std::env::var("FLOWHIST_FULL_DIR").expect("set FLOWHIST_FULL_DIR");
    std::fs::read_to_string(format!("{dir}/{name}")).expect(name)
}

#[test]
#[ignore = "needs FLOWHIST_FULL_DIR with the full captures"]
fn app_candles_match_binance_candles() {
    let (flow, skipped) = parse_klines(
        &read("klines-btcusdt-4h-1500.json"),
        4 * HOUR_MS,
        CAPTURE_NOW_MS,
    )
    .unwrap();
    let app: serde_json::Value =
        serde_json::from_str(&read("hyperliquid-btc-4h-1500.json")).unwrap();
    let opens: Vec<i64> = app
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["t"].as_i64().unwrap())
        .collect();
    let got = splits(&opens, &flow);
    let matches = got.iter().filter(|s| s.is_some()).count();
    println!(
        "app candles {} flow candles {} skipped {skipped} matches {matches}",
        opens.len(),
        flow.len()
    );
    assert_eq!(skipped, 0);
    assert!(matches >= MIN_MATCHES);
}
