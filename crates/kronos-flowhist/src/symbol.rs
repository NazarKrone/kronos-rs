// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Coin names to Binance USDT perpetual symbols, and candle intervals.

use crate::error::{FlowError, Result};

/// Longest coin name accepted, in characters.
pub const MAX_COIN_CHARS: usize = 12;
/// Quote currency added after the coin.
pub const QUOTE: &str = "USDT";
/// Prefix of Binance symbols whose unit is 1,000 coins.
pub const THOUSAND_PREFIX: &str = "1000";
/// Characters of a bad coin name kept in the error.
const BAD_COIN_ECHO_CHARS: usize = 32;

/// One minute in ms.
pub const MINUTE_MS: i64 = 60_000;
/// One hour in ms.
pub const HOUR_MS: i64 = 60 * MINUTE_MS;
/// One UTC day in ms.
pub const DAY_MS: i64 = 24 * HOUR_MS;
/// One week in ms.
pub const WEEK_MS: i64 = 7 * DAY_MS;

/// The weekly interval name. Binance's own weekly candle opens on Monday,
/// the app's on Thursday, so weeks are built from daily candles.
pub const WEEKLY: &str = "1w";
/// The interval weekly candles are built from.
pub const DAILY: &str = "1d";

/// The Binance symbol of an app coin name.
/// The name must be 1 to 12 ASCII letters or digits. A leading lower-case
/// "k" followed only by upper-case letters means a unit of 1,000 coins:
/// "kPEPE" becomes "1000PEPEUSDT". Any other name is upper-cased and gets
/// "USDT" added: "btc" becomes "BTCUSDT".
pub fn symbol(coin: &str) -> Result<String> {
    let ok = (1..=MAX_COIN_CHARS).contains(&coin.len())
        && coin.bytes().all(|b| b.is_ascii_alphanumeric());
    if !ok {
        return Err(FlowError::BadCoin(
            coin.chars().take(BAD_COIN_ECHO_CHARS).collect(),
        ));
    }
    if let Some(rest) = thousand_rest(coin) {
        return Ok(format!("{THOUSAND_PREFIX}{rest}{QUOTE}"));
    }
    Ok(format!("{}{QUOTE}", coin.to_ascii_uppercase()))
}

/// The part after a leading lower-case "k" when the rest is one or more
/// upper-case ASCII letters.
fn thousand_rest(coin: &str) -> Option<&str> {
    let rest = coin.strip_prefix('k')?;
    let upper = !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_uppercase());
    upper.then_some(rest)
}

/// Length of an interval in ms, for 1m, 5m, 15m, 1h, 4h, 1d and 1w.
/// Every other name is `None`.
pub fn interval_ms(interval: &str) -> Option<i64> {
    match interval {
        "1m" => Some(MINUTE_MS),
        "5m" => Some(5 * MINUTE_MS),
        "15m" => Some(15 * MINUTE_MS),
        "1h" => Some(HOUR_MS),
        "4h" => Some(4 * HOUR_MS),
        DAILY => Some(DAY_MS),
        WEEKLY => Some(WEEK_MS),
        _ => None,
    }
}

/// The interval to download for an app interval: 1w is built from 1d,
/// every other interval is itself.
pub fn source_interval(interval: &str) -> &str {
    if interval == WEEKLY { DAILY } else { interval }
}
