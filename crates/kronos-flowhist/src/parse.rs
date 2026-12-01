// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Reads one Binance klines answer into closed flow candles.
//!
//! A row is `[open time ms, open, high, low, close, volume, close time ms,
//! quote volume, trades, taker buy volume, taker buy quote volume, unused]`.
//! Prices and volumes are decimal strings; the times and the trade count are
//! JSON integers. A row with any of the first eleven fields missing, of the
//! wrong JSON type, unparsable, non-finite or impossible (its close time
//! must be open time + interval - 1) is skipped and counted. A JSON number beyond the f64 range (1e999) anywhere in the
//! answer makes the whole answer `BadShape`, because the JSON reader refuses
//! it before rows exist.

use serde_json::Value;

use crate::error::{FlowError, Result};
use crate::types::{FlowCandle, Page};

/// Most rows accepted from one answer (Binance caps a page at 1,500).
pub const MAX_PAGE_ROWS: usize = 1_500;
/// Fields read from each row.
pub const ROW_FIELDS: usize = 11;
/// Relative tolerance for taker buy above volume, as a fraction of volume.
/// Within it the sell side is set to 0; beyond it the row is skipped.
pub const BUY_OVER_VOLUME_TOLERANCE: f64 = 1e-9;
/// A candle counts as closed only when its end (open time + interval) is
/// at least this many ms before `now_ms`. A local clock up to 5 s ahead of
/// the exchange clock then cannot pass the forming candle off as closed.
pub const CLOSE_MARGIN_MS: i64 = 5_000;
/// Binance error code for an unknown symbol.
pub const CODE_INVALID_SYMBOL: i64 = -1121;

const I_OPEN_MS: usize = 0;
const I_PRICES: [usize; 4] = [1, 2, 3, 4];
const I_VOLUME: usize = 5;
const I_CLOSE_MS: usize = 6;
const I_QUOTE_VOLUME: usize = 7;
const I_TRADES: usize = 8;
const I_BUY: usize = 9;
const I_BUY_QUOTE: usize = 10;

/// Closed candles of one answer in ascending open time, and the count of
/// skipped rows (bad rows plus repeats of one open time; the first row of
/// an open time is kept). A candle is closed when open time + interval +
/// `CLOSE_MARGIN_MS` is at or before `now_ms` (all in ms); a later one is
/// still forming: it is left out and not counted. An empty array gives
/// zero candles. The error object `{"code":..,"msg":..}` gives `NotListed`
/// for code -1121 and `Exchange` for any other code.
pub fn parse_klines(json: &str, interval_ms: i64, now_ms: i64) -> Result<(Vec<FlowCandle>, usize)> {
    let page = parse_page(json, interval_ms, now_ms)?;
    Ok((page.candles, page.skipped))
}

/// `parse_klines` plus the raw row count of the answer, which the pager
/// uses to tell a full page from the end of history.
pub fn parse_page(json: &str, interval_ms: i64, now_ms: i64) -> Result<Page> {
    if interval_ms <= 0 {
        return Err(FlowError::BadArgument(format!(
            "interval of {interval_ms} ms"
        )));
    }
    let value: Value =
        serde_json::from_str(json).map_err(|e| FlowError::BadShape(format!("not JSON: {e}")))?;
    let rows = match &value {
        Value::Array(rows) => rows,
        Value::Object(_) => return Err(error_object(&value)),
        _ => return Err(FlowError::BadShape("neither an array nor an object".into())),
    };
    if rows.len() > MAX_PAGE_ROWS {
        return Err(FlowError::TooLarge(format!(
            "{} rows, cap {MAX_PAGE_ROWS}",
            rows.len()
        )));
    }
    let (candles, skipped) = closed_candles(rows, interval_ms, now_ms);
    Ok(Page {
        candles,
        skipped,
        rows: rows.len(),
    })
}

/// The error an object answer stands for. An object without an integer
/// `code` and a string `msg` is `BadShape`.
pub fn error_object(value: &Value) -> FlowError {
    let code = value.get("code").and_then(Value::as_i64);
    let msg = value.get("msg").and_then(Value::as_str);
    match (code, msg) {
        (Some(CODE_INVALID_SYMBOL), Some(m)) => FlowError::NotListed(m.to_string()),
        (Some(code), Some(m)) => FlowError::Exchange {
            code,
            message: m.to_string(),
        },
        _ => FlowError::BadShape("object without code and msg".into()),
    }
}

fn closed_candles(rows: &[Value], interval_ms: i64, now_ms: i64) -> (Vec<FlowCandle>, usize) {
    let mut skipped = 0;
    let mut candles = Vec::with_capacity(rows.len());
    for row in rows {
        match read_row(row, interval_ms) {
            Some(c) if is_closed(&c, interval_ms, now_ms) => candles.push(c),
            Some(_) => {}
            None => skipped += 1,
        }
    }
    // A stable sort keeps the first row of each open time first.
    candles.sort_by_key(|c| c.open_ms);
    let before = candles.len();
    candles.dedup_by_key(|c| c.open_ms);
    let repeats = before - candles.len();
    (candles, skipped + repeats)
}

/// True when the candle ended at least `CLOSE_MARGIN_MS` before `now_ms`.
fn is_closed(c: &FlowCandle, interval_ms: i64, now_ms: i64) -> bool {
    c.open_ms
        .checked_add(interval_ms)
        .and_then(|end| end.checked_add(CLOSE_MARGIN_MS))
        .is_some_and(|safe| safe <= now_ms)
}

/// One row as a candle, or `None` when any field is missing or bad.
fn read_row(row: &Value, interval_ms: i64) -> Option<FlowCandle> {
    let f = row.as_array().filter(|f| f.len() >= ROW_FIELDS)?;
    let open_ms = f[I_OPEN_MS].as_i64()?;
    let close_ms = f[I_CLOSE_MS].as_i64()?;
    let aligned = open_ms.rem_euclid(interval_ms) == 0;
    let expected_close = open_ms.checked_add(interval_ms - 1)?;
    if !aligned || close_ms != expected_close {
        return None;
    }
    let prices_ok = I_PRICES
        .iter()
        .all(|&i| str_num(&f[i]).is_some_and(|p| p > 0.0));
    let others_ok = [I_QUOTE_VOLUME, I_BUY_QUOTE]
        .iter()
        .all(|&i| str_num(&f[i]).is_some_and(|v| v >= 0.0));
    if !prices_ok || !others_ok || f[I_TRADES].as_u64().is_none() {
        return None;
    }
    let volume_coins = str_num(&f[I_VOLUME]).filter(|v| *v >= 0.0)?;
    let raw_buy_coins = str_num(&f[I_BUY]).filter(|v| *v >= 0.0)?;
    let (buy_coins, sell_coins) = taker_split(volume_coins, raw_buy_coins)?;
    Some(FlowCandle {
        open_ms,
        close_ms,
        volume_coins,
        buy_coins,
        sell_coins,
    })
}

/// Taker buy and taker sell volume in coins, as `(buy, sell)`; sell is
/// volume minus buy. When buy is above volume by at most
/// `BUY_OVER_VOLUME_TOLERANCE` of the volume, the pair is `(volume, 0)`, so
/// buy + sell always equals volume. A larger excess is `None`.
pub fn taker_split(volume_coins: f64, buy_coins: f64) -> Option<(f64, f64)> {
    let sell = volume_coins - buy_coins;
    if sell >= 0.0 {
        return Some((buy_coins, sell));
    }
    (-sell <= BUY_OVER_VOLUME_TOLERANCE * volume_coins).then_some((volume_coins, 0.0))
}

/// A JSON string holding a finite decimal number. Numbers sent as JSON
/// numbers are refused, because Binance sends these fields as strings.
fn str_num(v: &Value) -> Option<f64> {
    let n: f64 = v.as_str()?.trim().parse().ok()?;
    n.is_finite().then_some(n)
}
