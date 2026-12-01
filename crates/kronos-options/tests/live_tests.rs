// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Live checks against the public endpoints. Ignored by default; run with
//! `cargo test --test live_tests -- --ignored --nocapture`. Each makes two
//! or three small unauthenticated GET requests.

use std::time::{SystemTime, UNIX_EPOCH};

use kronos_options::drift::net_premium;
use kronos_options::exposure::{flip_level, gex_profile, totals};
use kronos_options::fetch::{fetch_chain, fetch_trades};
use kronos_options::types::Venue;

const HOUR_MS: i64 = 3_600_000;
/// Window asked of Deribit; one page only.
const DERIBIT_WINDOW_HOURS: i64 = 6;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn live(venue: Venue) {
    let chain = fetch_chain(venue, "BTC").unwrap();
    let t = totals(&chain, chain.time_ms, None);
    let flip = flip_level(&gex_profile(&chain, chain.time_ms, None), chain.spot);
    let now = now_ms();
    let page = fetch_trades(venue, "BTC", now - DERIBIT_WINDOW_HOURS * HOUR_MS, now, 1).unwrap();
    let net = net_premium(&page.trades, true);
    println!(
        "{}: rows {} skipped {} spot {:.2} net_gex_usd_per_1pct {:.0} net_dex_usd {:.0} flip {:?} \
         trades {} trade_skipped {} partial {} call_net_usd {:.0} put_net_usd {:.0}",
        venue.name(),
        chain.rows.len(),
        chain.skipped,
        chain.spot,
        t.net_gex_usd_per_1pct,
        t.net_dex_usd,
        flip,
        page.trades.len(),
        page.skipped,
        page.partial,
        net.call_net_usd,
        net.put_net_usd
    );
    assert!(!chain.rows.is_empty() && chain.spot > 0.0);
}

#[test]
#[ignore = "network: api.bybit.com"]
fn live_bybit_btc() {
    live(Venue::Bybit);
}

#[test]
#[ignore = "network: www.deribit.com"]
fn live_deribit_btc() {
    live(Venue::Deribit);
}
