// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Live check against fapi.binance.com. Ignored by default; run with
//! `cargo test --test live_tests -- --ignored --nocapture`. It makes one or
//! two small unauthenticated GET requests.

use std::time::{SystemTime, UNIX_EPOCH};

use kronos_flowhist::fetch_history;
use kronos_flowhist::symbol::DAY_MS;

/// Days of history asked for.
const WINDOW_DAYS: i64 = 30;
/// Pages allowed (30 days of 4h candles is 180 rows, one page).
const LIVE_MAX_PAGES: usize = 2;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[test]
#[ignore = "network: fapi.binance.com"]
fn live_btc_4h_last_30_days() {
    let now = now_ms();
    let from = now - WINDOW_DAYS * DAY_MS;
    let h = fetch_history("BTC", "4h", from, now, LIVE_MAX_PAGES, &[]).unwrap();
    let volume: f64 = h.candles.iter().map(|c| c.volume_coins).sum();
    let buy: f64 = h.candles.iter().map(|c| c.buy_coins).sum();
    let oldest = h.candles.first().map(|c| c.open_ms);
    let newest = h.candles.last().map(|c| c.open_ms);
    println!(
        "now_ms {now} from_ms {from} candles {} skipped {} partial {} oldest_open_ms {oldest:?} \
         newest_open_ms {newest:?} volume_coins {volume:.3} buy_coins {buy:.3} buy_share {:.6}",
        h.candles.len(),
        h.skipped,
        h.partial,
        buy / volume
    );
    assert!(!h.partial && h.candles.len() >= 178);
    assert!(
        h.candles
            .iter()
            .all(|c| c.close_ms < now && c.open_ms >= from)
    );
}
