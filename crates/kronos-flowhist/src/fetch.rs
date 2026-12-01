// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! HTTP access to the public Binance USDT-margined futures candle endpoint.
//! No key is used.
//!
//! Limits: every request has a 15 s budget for the whole call, body
//! included, and a body above 16 MiB is refused while it is read. Binance
//! allows 2,400 request weight per minute per IP; over that it answers
//! HTTP 429, and HTTP 418 when the IP is banned for a while. Nothing here
//! retries.

use std::thread::sleep;
use std::time::Duration;

use crate::error::{FlowError, Result};
use crate::pages::collect_pages;
use crate::parse::{MAX_PAGE_ROWS, parse_page};
use crate::symbol::{WEEKLY, interval_ms, source_interval, symbol};
use crate::types::History;
use crate::weekly::weekly_history;

/// Sent as the User-Agent header on every request.
pub const USER_AGENT: &str = "kronos-terminal";
/// Budget for one whole request, response body included.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Largest response body accepted, in bytes (16 MiB).
pub const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
/// Rows asked per page (the documented maximum).
pub const PAGE_LIMIT: usize = MAX_PAGE_ROWS;
/// Pause between two pages.
pub const PAGE_PAUSE: Duration = Duration::from_millis(250);
/// Most pages `fetch_history` reads, whatever the caller asks.
pub const MAX_PAGES: usize = 400;
/// Longest symbol accepted in a URL, in characters.
pub const MAX_SYMBOL_CHARS: usize = 24;
/// HTTP status for too many requests.
pub const STATUS_TOO_MANY: u16 = 429;
/// HTTP status Binance uses when the IP is banned for a while.
pub const STATUS_BANNED: u16 = 418;
/// Characters of an error body kept in an HTTP error message.
const ERROR_SNIPPET_CHARS: usize = 300;

const KLINES_BASE: &str = "https://fapi.binance.com/fapi/v1/klines";

/// URL of one candle page. `symbol` must be upper-case ASCII letters and
/// digits, `interval` one of 1m, 5m, 15m, 1h, 4h, 1d, `limit` 1 to 1,500
/// rows, and `end_ms` (open times at or before it come back) not negative.
pub fn klines_url(
    symbol: &str,
    interval: &str,
    end_ms: Option<i64>,
    limit: usize,
) -> Result<String> {
    let symbol_ok = (1..=MAX_SYMBOL_CHARS).contains(&symbol.len())
        && symbol
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if !symbol_ok {
        return Err(FlowError::BadCoin(symbol.chars().take(32).collect()));
    }
    let source = interval_ms(interval).is_some() && source_interval(interval) == interval;
    if !source {
        return Err(FlowError::BadArgument(format!("interval {interval:?}")));
    }
    if !(1..=MAX_PAGE_ROWS).contains(&limit) {
        return Err(FlowError::BadArgument(format!("limit {limit}")));
    }
    let mut url = format!("{KLINES_BASE}?symbol={symbol}&interval={interval}&limit={limit}");
    match end_ms {
        Some(e) if e < 0 => return Err(FlowError::BadArgument(format!("end time {e} ms"))),
        Some(e) => url.push_str(&format!("&endTime={e}")),
        None => {}
    }
    Ok(url)
}

fn snippet(body: &str) -> String {
    body.chars().take(ERROR_SNIPPET_CHARS).collect()
}

fn body_error(e: ureq::Error) -> FlowError {
    match e {
        ureq::Error::BodyExceedsLimit(n) => FlowError::TooLarge(format!("body above {n} bytes")),
        other => FlowError::Http(format!("reading body: {other}")),
    }
}

/// The error for a non-success status. 429 and 418 are `RateLimited` with
/// the Retry-After header in seconds. Otherwise a body that is the Binance
/// error object becomes `NotListed` or `Exchange`, and any other body an
/// `Http` error that quotes its start.
pub fn status_error(status: u16, retry_after: Option<&str>, body: &str) -> FlowError {
    if status == STATUS_TOO_MANY || status == STATUS_BANNED {
        return FlowError::RateLimited {
            retry_after_s: retry_after.and_then(|v| v.trim().parse().ok()),
            banned: status == STATUS_BANNED,
        };
    }
    let object = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .filter(serde_json::Value::is_object)
        .map(|v| crate::parse::error_object(&v));
    match object {
        Some(e @ (FlowError::NotListed(_) | FlowError::Exchange { .. })) => e,
        _ => FlowError::Http(format!("status {status}: {}", snippet(body))),
    }
}

/// The agent settings: the 15 s budget, https only, no redirect followed
/// (a 3xx answer becomes an `Http` error), and statuses read by `get`.
pub fn agent_config() -> ureq::config::Config {
    ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .http_status_as_error(false)
        .https_only(true)
        .max_redirects(0)
        .build()
}

/// GET with the User-Agent header, the timeout and the size cap.
/// A non-success status becomes the error `status_error` names.
pub fn get(url: &str) -> Result<String> {
    let agent: ureq::Agent = agent_config().into();
    let mut resp = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| FlowError::Http(format!("request failed: {e}")))?;
    let status = resp.status();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let body = resp
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_to_string()
        .map_err(body_error)?;
    if !status.is_success() {
        return Err(status_error(status.as_u16(), retry_after.as_deref(), &body));
    }
    Ok(body)
}

/// Closed candles of one app coin and interval from `from_ms` to `now_ms`
/// (ms). Pages of the source interval are read newest first with a 250 ms
/// pause between them, at most `max_pages` (capped at `MAX_PAGES`). For 1w
/// the daily candles are summed onto `week_opens_ms`; for other intervals
/// `week_opens_ms` is not used. An error on the first page is returned;
/// an error on a later page keeps the candles read so far and sets
/// `partial` and `stop_error`.
pub fn fetch_history(
    coin: &str,
    interval: &str,
    from_ms: i64,
    now_ms: i64,
    max_pages: usize,
    week_opens_ms: &[i64],
) -> Result<History> {
    let sym = symbol(coin)?;
    if interval_ms(interval).is_none() {
        return Err(FlowError::BadArgument(format!("interval {interval:?}")));
    }
    let source = source_interval(interval);
    let source_ms = interval_ms(source).ok_or_else(|| FlowError::BadArgument(source.into()))?;
    let get_page = |end_ms: Option<i64>| {
        let body = get(&klines_url(&sym, source, end_ms, PAGE_LIMIT)?)?;
        parse_page(&body, source_ms, now_ms)
    };
    let pages = max_pages.min(MAX_PAGES);
    let history = collect_pages(from_ms, pages, PAGE_LIMIT, get_page, || sleep(PAGE_PAUSE))?;
    if interval == WEEKLY {
        return Ok(weekly_history(history, week_opens_ms));
    }
    Ok(history)
}
