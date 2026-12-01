// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Deribit v2 public option data: `get_book_summary_by_currency` and
//! `get_last_trades_by_currency[_and_time]`.
//!
//! Row fields are JSON numbers. `mark_iv` is in percent (61.37). The docs give
//! no unit; the percent reading reproduces the ticker's delta to 0.00001.
//! `underlying_price` is used as the forward of the expiry and
//! `estimated_delivery_price` as spot. `open_interest` and trade `amount`
//! are in coins (docs: "underlying base currency coin"). Trade `contracts`
//! is not used: amount / contracts was 10 on SOL_USDC and HYPE_USDC and 1 on
//! BTC and ETH. Trade `price` is in
//! coins per coin for inverse options (no `_` in the coin part of the name)
//! and in USDC per coin for `_USDC` options; both were measured, the docs only
//! say "instrument's price units". `direction` is the taker side.

use serde_json::Value;

use crate::error::{OptionsError, Result};
use crate::fetch::check_coin;
use crate::json::{
    MAX_CHAIN_ROWS, MAX_TRADE_ROWS, array, check_len, num, parse_body, positive, text, trade_id,
};
use crate::rows::{Fields, Outcome, assemble, classify, dedup_trades, readable_coin};
use crate::symbol::parse_deribit;
use crate::types::{Chain, OptionTrade, Venue};

/// `mark_iv` and trade `iv` are percent; divide by this for a decimal.
const PERCENT: f64 = 100.0;
/// `usOut` is in microseconds; divide by this for ms.
const US_PER_MS: i64 = 1_000;
/// The only settle suffix whose price unit was measured (USDC per coin).
const USDC: &str = "USDC";

/// Fails with `Exchange` when the body is an error answer.
fn check_error(v: &Value) -> Result<()> {
    let Some(err) = v.get("error") else {
        return Ok(());
    };
    let code = err.get("code").and_then(Value::as_i64);
    let message = err.get("message").and_then(Value::as_str);
    match (code, message) {
        (Some(code), Some(m)) => Err(OptionsError::Exchange {
            code,
            message: m.to_string(),
        }),
        _ => Err(OptionsError::BadEnvelope(format!(
            "unreadable error: {err}"
        ))),
    }
}

fn chain_row(row: &Value, time_ms: i64) -> Outcome {
    let fields = Fields {
        inst: text(row, "instrument_name").and_then(parse_deribit),
        oi_coins: num(row, "open_interest"),
        iv: num(row, "mark_iv").map(|p| p / PERCENT),
        forward: num(row, "underlying_price"),
        index: num(row, "estimated_delivery_price"),
    };
    classify(fields, time_ms)
}

/// `Some(true)` when the row is of `coin` by both its name and its
/// `base_currency`, `Some(false)` when only one says so (a contradiction,
/// skipped and counted) or the name gives no readable coin (counted for
/// whichever coin was asked for), `None` when it is another coin.
fn chain_row_coin(row: &Value, coin: &str) -> Option<bool> {
    let Some(name_coin) = readable_coin(text(row, "instrument_name")) else {
        return Some(false);
    };
    let by_name = name_coin == coin;
    let by_field = text(row, "base_currency") == Some(coin);
    (by_name || by_field).then_some(by_name && by_field)
}

/// Parses a book summary answer into a chain of `coin`. A `currency=USDC`
/// answer holds several coins; only rows of `coin` are used. Rows with zero
/// open interest are valid but left out of `rows` and not counted in
/// `skipped`. Unusable or expired rows are counted.
pub fn parse_chain(json: &str, coin: &str) -> Result<Chain> {
    let coin = check_coin(coin)?;
    let v = parse_body(json)?;
    check_error(&v)?;
    let list = array(&v, "result", "result")?;
    check_len(list, MAX_CHAIN_ROWS)?;
    let us_out = v
        .get("usOut")
        .and_then(Value::as_i64)
        .filter(|t| *t > 0)
        .ok_or_else(|| OptionsError::BadEnvelope("missing usOut".into()))?;
    let time_ms = us_out / US_PER_MS;
    let outcomes = list
        .iter()
        .filter_map(|r| match chain_row_coin(r, &coin)? {
            true => Some(chain_row(r, time_ms)),
            false => Some(Outcome::Skip),
        })
        .collect();
    assemble(Venue::Deribit, &coin, time_ms, outcomes)
}

fn taker_buy(row: &Value) -> Option<bool> {
    match text(row, "direction")? {
        "buy" => Some(true),
        "sell" => Some(false),
        _ => None,
    }
}

/// Block flag: a string `block_trade_id` is a block trade, a missing or null
/// one is not, any other type makes the row unusable.
fn block(row: &Value) -> Option<bool> {
    match row.get("block_trade_id") {
        None | Some(Value::Null) => Some(false),
        Some(Value::String(_)) => Some(true),
        Some(_) => None,
    }
}

/// One trade row, or `None` when any field is missing or out of range.
fn trade(row: &Value) -> Option<OptionTrade> {
    let inst = parse_deribit(text(row, "instrument_name")?)?;
    let price = num(row, "price").filter(|p| positive(*p))?;
    let amount = num(row, "amount").filter(|a| positive(*a))?;
    let index = num(row, "index_price").filter(|i| positive(*i))?;
    let premium_usd = match inst.settle.as_deref() {
        None => price * index * amount,
        Some(USDC) => price * amount,
        Some(_) => return None,
    };
    Some(OptionTrade {
        id: trade_id(row, "trade_id")?,
        time_ms: row.get("timestamp")?.as_i64().filter(|t| *t > 0)?,
        expiry_ms: inst.expiry_ms,
        strike: inst.strike,
        call: inst.call,
        taker_buy: taker_buy(row)?,
        premium_usd: Some(premium_usd).filter(|p| positive(*p))?,
        size_coins: amount,
        index,
        block: block(row)?,
    })
}

/// One page of trades of every coin, as the pager needs it.
pub struct RawPage {
    /// Usable trades with the coin each belongs to.
    pub trades: Vec<(String, OptionTrade)>,
    /// Rows skipped as unusable, with the coin part of their name. `None`
    /// when the name gives no readable coin; such rows count for every coin.
    pub skipped: Vec<Option<String>>,
    /// Timestamps in ms of every row that has an integer one.
    pub times: Vec<i64>,
    /// The exchange says more trades match the window.
    pub has_more: bool,
}

/// Parses a trades answer without filtering by coin.
pub fn parse_trade_page(json: &str) -> Result<RawPage> {
    let v = parse_body(json)?;
    check_error(&v)?;
    let result = v
        .get("result")
        .ok_or_else(|| OptionsError::BadEnvelope("missing result".into()))?;
    let list = array(result, "trades", "result.trades")?;
    check_len(list, MAX_TRADE_ROWS)?;
    let has_more = result
        .get("has_more")
        .and_then(Value::as_bool)
        .ok_or_else(|| OptionsError::BadEnvelope("missing has_more".into()))?;
    let mut page = RawPage {
        trades: Vec::new(),
        skipped: Vec::new(),
        times: list
            .iter()
            .filter_map(|r| r.get("timestamp")?.as_i64())
            .collect(),
        has_more,
    };
    for row in list {
        let coin = readable_coin(text(row, "instrument_name")).map(str::to_string);
        match (trade(row), coin) {
            (Some(t), Some(c)) => page.trades.push((c, t)),
            (_, coin) => page.skipped.push(coin),
        }
    }
    Ok(page)
}

/// Keeps the trades of `coin`, first copy of each id, and counts its skipped
/// rows plus the repeated ids within the page.
pub fn filter_page(page: &RawPage, coin: &str) -> (Vec<OptionTrade>, usize) {
    let mine = page
        .trades
        .iter()
        .filter(|(c, _)| c == coin)
        .map(|(_, t)| t.clone())
        .collect();
    let (trades, repeats) = dedup_trades(mine);
    let bad = page
        .skipped
        .iter()
        .filter(|c| c.as_deref().is_none_or(|c| c == coin))
        .count();
    (trades, bad + repeats)
}

/// Parses a trades answer. Returns the trades of `coin` and the number of its
/// rows skipped as unusable or as a repeat of an earlier id. Rows of other
/// coins are left out; rows with an unreadable name count.
pub fn parse_trades(json: &str, coin: &str) -> Result<(Vec<OptionTrade>, usize)> {
    let coin = check_coin(coin)?;
    let page = parse_trade_page(json)?;
    Ok(filter_page(&page, &coin))
}
