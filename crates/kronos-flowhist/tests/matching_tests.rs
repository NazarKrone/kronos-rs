// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Matching flow candles to the app's candles by open time.
//! tests/fixtures/hyperliquid-btc-4h-tail.json: the last 12 rows of the
//! app's capture hyperliquid-btc-4h-1500.json, the same open times as
//! klines-btcusdt-4h-tail.json.

use kronos_flowhist::symbol::HOUR_MS;
use kronos_flowhist::{FlowCandle, parse_klines, splits};

const NOW_MS: i64 = 1_796_076_934_768;
const TAIL: &str = include_str!("fixtures/klines-btcusdt-4h-tail.json");
const APP_TAIL: &str = include_str!("fixtures/hyperliquid-btc-4h-tail.json");

fn flow(open_ms: i64) -> FlowCandle {
    FlowCandle {
        open_ms,
        close_ms: open_ms + 9,
        volume_coins: open_ms as f64,
        buy_coins: open_ms as f64 / 4.0,
        sell_coins: open_ms as f64 * 0.75,
    }
}

fn app_opens(json: &str) -> Vec<i64> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    v.as_array()
        .unwrap()
        .iter()
        .map(|r| r["t"].as_i64().unwrap())
        .collect()
}

#[test]
fn gaps_on_either_side() {
    let flows: Vec<FlowCandle> = [20, 30, 50, 60].map(|t| flow(t * 10)).to_vec();
    let opens = [100, 200, 250, 300, 400, 500, 600, 700];
    let got = splits(&opens, &flows);
    let want = [
        None,
        Some((50.0, 150.0)),
        None,
        Some((75.0, 225.0)),
        None,
        Some((125.0, 375.0)),
        Some((150.0, 450.0)),
        None,
    ];
    assert_eq!(got, want);
    assert!(splits(&[], &flows).is_empty());
    assert_eq!(splits(&[1, 2], &[]), [None, None]);
}

#[test]
fn real_tails_line_up() {
    let (candles, _) = parse_klines(TAIL, 4 * HOUR_MS, NOW_MS).unwrap();
    let opens = app_opens(APP_TAIL);
    assert_eq!(opens.len(), 12);
    let got = splits(&opens, &candles);
    assert_eq!(got.iter().filter(|s| s.is_some()).count(), 11);
    assert_eq!(got[11], None, "the forming candle has no split");
    assert_eq!(got[10].map(|s| s.0), Some(21156.477));
}
