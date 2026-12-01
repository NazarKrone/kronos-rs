// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Prints one JSON object of flow totals from a saved klines answer.
//!
//! `cargo run --release --example flow_dump -- <klines.json> <interval> <now_ms>`
//!
//! Volumes are in coins. `buy_share` is taker buy over volume, null when
//! the volume is zero.

use std::process::ExitCode;

use kronos_flowhist::{FlowCandle, interval_ms, parse_klines};
use serde_json::{Value, json};

const USAGE: &str = "usage: flow_dump <klines.json> <interval> <now_ms>";

/// Sum from +0.0, so no candles prints 0.0 (an empty f64 `sum` is -0.0).
fn total(candles: &[FlowCandle], field: impl Fn(&FlowCandle) -> f64) -> f64 {
    candles.iter().map(field).fold(0.0, |a, x| a + x)
}

fn summary(candles: &[FlowCandle], skipped: usize) -> Value {
    let volume = total(candles, |c| c.volume_coins);
    let buy = total(candles, |c| c.buy_coins);
    let sell = total(candles, |c| c.sell_coins);
    let share = (volume > 0.0).then(|| buy / volume);
    json!({
        "candles": candles.len(),
        "skipped": skipped,
        "first_open_ms": candles.first().map(|c| c.open_ms),
        "last_open_ms": candles.last().map(|c| c.open_ms),
        "volume_coins": volume,
        "buy_coins": buy,
        "sell_coins": sell,
        "buy_share": share,
    })
}

fn run(args: &[String]) -> Result<Value, String> {
    let [path, interval, now] = args else {
        return Err(USAGE.into());
    };
    let step_ms = interval_ms(interval).ok_or(format!("unknown interval {interval:?}"))?;
    let now_ms: i64 = now.parse().map_err(|e| format!("now_ms: {e}"))?;
    let body = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let (candles, skipped) = parse_klines(&body, step_ms, now_ms).map_err(|e| e.to_string())?;
    Ok(summary(&candles, skipped))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(v) => {
            println!("{v}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_candles_gives_plain_zero_totals() {
        // Review problem 6: an empty f64 sum is -0.0.
        let v = summary(&[], 0);
        for key in ["volume_coins", "buy_coins", "sell_coins"] {
            let x = v[key].as_f64().unwrap();
            assert!(x == 0.0 && x.is_sign_positive(), "{key} = {x:?}");
        }
        assert!(v["buy_share"].is_null());
    }
}
