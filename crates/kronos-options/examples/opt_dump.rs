// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Prints one JSON object of chain and trade figures from saved responses.
//!
//! `cargo run --release --example opt_dump -- <bybit|deribit> <COIN> <chain.json> [trades.json]`
//!
//! Greeks are taken at the snapshot time of the chain, over every expiry.
//! Trade premium counts block trades too.

use std::process::ExitCode;

use kronos_options::exposure::{by_strike, column_sum, flip_level, gex_profile, totals};
use kronos_options::{Chain, OptionTrade, Result, Venue, bybit, deribit, net_premium};
use serde_json::{Value, json};

const USAGE: &str = "usage: opt_dump <bybit|deribit> <COIN> <chain.json> [trades.json]";

fn read(path: &str) -> std::result::Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

fn parse_chain(venue: Venue, json: &str, coin: &str) -> Result<Chain> {
    match venue {
        Venue::Bybit => bybit::parse_chain(json, coin),
        Venue::Deribit => deribit::parse_chain(json, coin),
    }
}

fn parse_trades(venue: Venue, json: &str, coin: &str) -> Result<(Vec<OptionTrade>, usize)> {
    match venue {
        Venue::Bybit => bybit::parse_trades(json, coin),
        Venue::Deribit => deribit::parse_trades(json, coin),
    }
}

fn chain_json(chain: &Chain) -> Value {
    let now = chain.time_ms;
    let t = totals(chain, now, None);
    let strikes = by_strike(chain, now, None);
    let call_dex = column_sum(&strikes, |r| r.call_dex_usd);
    let put_dex = column_sum(&strikes, |r| r.put_dex_usd);
    let flip = flip_level(&gex_profile(chain, now, None), chain.spot);
    json!({
        "rows": chain.rows.len(),
        "skipped": chain.skipped,
        "time_ms": chain.time_ms,
        "spot": chain.spot,
        "call_oi_coins": t.call_oi_coins,
        "put_oi_coins": t.put_oi_coins,
        "net_gex_usd_per_1pct": t.net_gex_usd_per_1pct,
        "net_dex_usd": t.net_dex_usd,
        "call_dex_usd": call_dex,
        "put_dex_usd": put_dex,
        "flip_level": flip,
        "top_call_gamma_strike": t.top_call_gamma_strike,
        "top_put_gamma_strike": t.top_put_gamma_strike,
        "greek_rows_skipped": t.rows_skipped,
    })
}

fn run(args: &[String]) -> std::result::Result<Value, String> {
    let (venue, coin, chain_path) = match args {
        [v, c, p] | [v, c, p, _] => (Venue::from_name(v).ok_or(USAGE)?, c, p),
        _ => return Err(USAGE.to_string()),
    };
    let chain = parse_chain(venue, &read(chain_path)?, coin).map_err(|e| e.to_string())?;
    let mut out = chain_json(&chain);
    if let Some(path) = args.get(3) {
        let (trades, skipped) =
            parse_trades(venue, &read(path)?, coin).map_err(|e| e.to_string())?;
        let net = net_premium(&trades, true);
        out["trades"] = json!({
            "count": trades.len(),
            "skipped": skipped,
            "call_net_usd": net.call_net_usd,
            "put_net_usd": net.put_net_usd,
        });
    }
    Ok(out)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(v) => {
            println!("{v}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("opt_dump: {e}");
            ExitCode::FAILURE
        }
    }
}
