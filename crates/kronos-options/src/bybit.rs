// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Bybit v5 public option data: `/v5/market/tickers` and `/v5/market/recent-trade`.
//!
//! Every row field arrives as a string. `markIv` is a decimal (0.6791 = 67.91%).
//! `underlyingPrice` is used as the forward of the expiry and `indexPrice` as
//! spot: Black-76 on `underlyingPrice` reproduces Bybit's own delta to a
//! median of 0.00005 on the BTC capture, on `indexPrice` only to 0.005.
//! `openInterest` and trade `size` are in coins (turnover / volume / forward
//! has a median of 1.02). Trade `price` is in USDT per coin. `side` is the
//! taker side.

use serde_json::Value;

use crate::error::{OptionsError, Result};
use crate::fetch::check_coin;
use crate::json::{
    MAX_CHAIN_ROWS, MAX_TRADE_ROWS, array, check_len, parse_body, positive, str_num, text, trade_id,
};
use crate::rows::{Fields, Outcome, assemble, classify, dedup_trades, readable_coin};
use crate::symbol::parse_bybit;
use crate::types::{Chain, OptionTrade, Venue};

/// Settle suffixes whose prices are US dollar stablecoins. `None` is an
/// older symbol without suffix (Bybit USDC options).
const DOLLAR_SETTLES: [&str; 2] = ["USDT", "USDC"];

/// Checks `retCode` and returns `(result.list, time)`. `time` is the
/// response time in ms; trade responses carry it too.
fn envelope(v: &Value) -> Result<(&Vec<Value>, i64)> {
    let code = v
        .get("retCode")
        .and_then(Value::as_i64)
        .ok_or_else(|| OptionsError::BadEnvelope("missing retCode".into()))?;
    if code != 0 {
        let message = text(v, "retMsg").unwrap_or("").to_string();
        return Err(OptionsError::Exchange { code, message });
    }
    let time = v
        .get("time")
        .and_then(Value::as_i64)
        .filter(|t| *t > 0)
        .ok_or_else(|| OptionsError::BadEnvelope("missing time".into()))?;
    let result = v
        .get("result")
        .ok_or_else(|| OptionsError::BadEnvelope("missing result".into()))?;
    Ok((array(result, "list", "result.list")?, time))
}

fn chain_row(row: &Value, time_ms: i64) -> Outcome {
    let fields = Fields {
        inst: text(row, "symbol").and_then(parse_bybit),
        oi_coins: str_num(row, "openInterest"),
        iv: str_num(row, "markIv"),
        forward: str_num(row, "underlyingPrice"),
        index: str_num(row, "indexPrice"),
    };
    classify(fields, time_ms)
}

/// True when the row is of `coin`, or its coin cannot be read at all (a
/// missing, non-string or lower-case symbol): such rows are counted as
/// skipped for whichever coin was asked for.
fn is_mine(row: &Value, coin: &str) -> bool {
    readable_coin(text(row, "symbol")).is_none_or(|c| c == coin)
}

/// Parses a tickers answer into a chain of `coin`. Rows of other coins are
/// left out. Rows with zero open interest are valid but left out of `rows`
/// and not counted in `skipped`. Unusable or expired rows are counted, and
/// so are rows whose symbol cannot be read.
pub fn parse_chain(json: &str, coin: &str) -> Result<Chain> {
    let coin = check_coin(coin)?;
    let v = parse_body(json)?;
    let (list, time_ms) = envelope(&v)?;
    check_len(list, MAX_CHAIN_ROWS)?;
    let outcomes = list
        .iter()
        .filter(|r| is_mine(r, &coin))
        .map(|r| chain_row(r, time_ms))
        .collect();
    assemble(Venue::Bybit, &coin, time_ms, outcomes)
}

fn taker_buy(row: &Value) -> Option<bool> {
    match text(row, "side")? {
        "Buy" => Some(true),
        "Sell" => Some(false),
        _ => None,
    }
}

/// One trade row, or `None` when any field is missing or out of range.
fn trade(row: &Value) -> Option<OptionTrade> {
    let inst = parse_bybit(text(row, "symbol")?)?;
    if inst
        .settle
        .as_deref()
        .is_some_and(|s| !DOLLAR_SETTLES.contains(&s))
    {
        return None;
    }
    let price = str_num(row, "price").filter(|p| positive(*p))?;
    let size = str_num(row, "size").filter(|s| positive(*s))?;
    let index = str_num(row, "iP").filter(|i| positive(*i))?;
    let time_ms: i64 = text(row, "time")?.parse().ok().filter(|t| *t > 0)?;
    let premium_usd = price * size;
    Some(OptionTrade {
        id: trade_id(row, "execId")?,
        time_ms,
        expiry_ms: inst.expiry_ms,
        strike: inst.strike,
        call: inst.call,
        taker_buy: taker_buy(row)?,
        premium_usd: Some(premium_usd).filter(|p| positive(*p))?,
        size_coins: size,
        index,
        block: row.get("isBlockTrade")?.as_bool()?,
    })
}

/// Parses a recent-trade answer. Returns the trades of `coin` and the number
/// of its rows skipped as unusable or as a repeat of an earlier trade id.
/// Rows of other coins are left out; rows with an unreadable symbol count.
pub fn parse_trades(json: &str, coin: &str) -> Result<(Vec<OptionTrade>, usize)> {
    let coin = check_coin(coin)?;
    let v = parse_body(json)?;
    let (list, _) = envelope(&v)?;
    check_len(list, MAX_TRADE_ROWS)?;
    let mine: Vec<&Value> = list.iter().filter(|r| is_mine(r, &coin)).collect();
    let valid: Vec<OptionTrade> = mine.iter().filter_map(|r| trade(r)).collect();
    let bad = mine.len() - valid.len();
    let (trades, repeats) = dedup_trades(valid);
    Ok((trades, bad + repeats))
}

/// Times in ms of every trade row in a recent-trade answer, any coin, valid
/// or not. Used to tell whether the answer reached back to a start time.
pub fn raw_trade_times(json: &str) -> Result<Vec<i64>> {
    let v = parse_body(json)?;
    let (list, _) = envelope(&v)?;
    check_len(list, MAX_TRADE_ROWS)?;
    Ok(list
        .iter()
        .filter_map(|r| text(r, "time")?.parse().ok())
        .collect())
}
