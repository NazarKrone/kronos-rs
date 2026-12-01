// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! HTTP access to the public endpoints. No key is used.
//!
//! Limits: every request has a 15 s budget for the whole call, body included,
//! and a body above 16 MB is refused while it is read. Bybit allows 600
//! requests per 5 s per IP; over that it answers HTTP 403 and wants a 10
//! minute pause. Deribit publishes no figure for anonymous traffic. Nothing
//! here retries.

use std::collections::HashSet;
use std::thread::sleep;
use std::time::Duration;

use crate::bybit;
use crate::deribit::{self, RawPage};
use crate::error::{OptionsError, Result};
use crate::types::{Chain, OptionTrade, Venue};

/// Sent as the User-Agent header on every request.
pub const USER_AGENT: &str = "kronos-terminal";
/// Budget for one whole request, response body included.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Largest response body accepted, in bytes.
pub const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
/// Rows per trades request (the documented maximum on both venues).
pub const PAGE_LIMIT: usize = 1_000;
/// Pause between two Deribit trade pages.
pub const PAGE_PAUSE: Duration = Duration::from_millis(250);
/// Longest coin name accepted.
pub const MAX_COIN_CHARS: usize = 10;
/// Characters of an error body kept in an HTTP error message.
const ERROR_SNIPPET_CHARS: usize = 300;

const BYBIT_BASE: &str = "https://api.bybit.com/v5/market";
const DERIBIT_BASE: &str = "https://www.deribit.com/api/v2/public";
/// Coins whose Deribit options are inverse, listed under their own currency.
/// Every other coin is read from the USDC linear options.
const DERIBIT_OWN_CURRENCY: [&str; 2] = ["BTC", "ETH"];

/// Upper-cases and checks a coin name: 1 to 10 ASCII letters or digits.
/// This is the only text that goes into a URL.
pub fn check_coin(raw: &str) -> Result<String> {
    let ok =
        (1..=MAX_COIN_CHARS).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_alphanumeric());
    if !ok {
        return Err(OptionsError::BadCoin(raw.chars().take(32).collect()));
    }
    Ok(raw.to_ascii_uppercase())
}

/// The Deribit `currency` parameter for a checked coin.
pub fn deribit_currency(coin: &str) -> &str {
    if DERIBIT_OWN_CURRENCY.contains(&coin) {
        coin
    } else {
        "USDC"
    }
}

/// URL of the option chain snapshot.
pub fn chain_url(venue: Venue, coin: &str) -> Result<String> {
    let coin = check_coin(coin)?;
    Ok(match venue {
        Venue::Bybit => format!("{BYBIT_BASE}/tickers?category=option&baseCoin={coin}"),
        Venue::Deribit => format!(
            "{DERIBIT_BASE}/get_book_summary_by_currency?currency={}&kind=option",
            deribit_currency(&coin)
        ),
    })
}

/// URL of Bybit's most recent option trades (no older history exists there).
pub fn bybit_trades_url(coin: &str) -> Result<String> {
    let coin = check_coin(coin)?;
    Ok(format!(
        "{BYBIT_BASE}/recent-trade?category=option&baseCoin={coin}&limit={PAGE_LIMIT}"
    ))
}

/// URL of one Deribit trade page between two times in ms, both inclusive,
/// oldest first.
pub fn deribit_trades_url(coin: &str, start_ms: i64, end_ms: i64) -> Result<String> {
    let coin = check_coin(coin)?;
    Ok(format!(
        "{DERIBIT_BASE}/get_last_trades_by_currency_and_time?currency={}&kind=option\
         &start_timestamp={start_ms}&end_timestamp={end_ms}&count={PAGE_LIMIT}&sorting=asc",
        deribit_currency(&coin)
    ))
}

fn snippet(body: &str) -> String {
    body.chars().take(ERROR_SNIPPET_CHARS).collect()
}

fn body_error(e: ureq::Error) -> OptionsError {
    match e {
        ureq::Error::BodyExceedsLimit(n) => OptionsError::TooLarge(format!("body above {n} bytes")),
        other => OptionsError::Http(format!("reading body: {other}")),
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
/// A non-success status is an `Http` error that quotes the start of the body.
pub fn get(url: &str) -> Result<String> {
    let agent: ureq::Agent = agent_config().into();
    let mut resp = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| OptionsError::Http(format!("request failed: {e}")))?;
    let status = resp.status();
    let body = resp
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_to_string()
        .map_err(body_error)?;
    if !status.is_success() {
        let code = status.as_u16();
        return Err(OptionsError::Http(format!(
            "status {code}: {}",
            snippet(&body)
        )));
    }
    Ok(body)
}

/// Fetches and parses the chain of one coin.
pub fn fetch_chain(venue: Venue, coin: &str) -> Result<Chain> {
    let body = get(&chain_url(venue, coin)?)?;
    match venue {
        Venue::Bybit => bybit::parse_chain(&body, coin),
        Venue::Deribit => deribit::parse_chain(&body, coin),
    }
}

/// Trades of one coin since a time, with the count of skipped rows.
#[derive(Clone, Debug, PartialEq)]
pub struct TradePage {
    pub trades: Vec<OptionTrade>,
    pub skipped: usize,
    /// True when trades in the window may be missing: the page cap was hit,
    /// Bybit's recent list did not reach back to `since_ms`, or more than one
    /// page of Deribit trades shared one millisecond.
    pub partial: bool,
}

/// Where the next ascending page starts. It restarts at the newest
/// millisecond seen, so trades sharing that millisecond are not lost (the
/// repeats are removed by id later), and always moves at least 1 ms forward.
pub fn next_start_from_times(times: &[i64], prev_start: i64) -> i64 {
    let floor = prev_start.saturating_add(1);
    match times.iter().max() {
        Some(&newest) if newest > prev_start => newest,
        _ => floor,
    }
}

/// `next_start_from_times` over the trades of the last page.
pub fn next_start(last_page: &[OptionTrade], prev_start: i64) -> i64 {
    let times: Vec<i64> = last_page.iter().map(|t| t.time_ms).collect();
    next_start_from_times(&times, prev_start)
}

/// True when a Bybit recent-trade answer was full and its oldest row is still
/// newer than `since_ms`, so older trades in the window were cut off.
pub fn bybit_window_partial(raw_times: &[i64], since_ms: i64) -> bool {
    let full = raw_times.len() >= PAGE_LIMIT;
    full && raw_times.iter().min().is_some_and(|&t| t > since_ms)
}

/// Fetches trades of one coin from `since_ms` to `now_ms` (ms).
/// Bybit: one request for the most recent 1,000, kept from `since_ms` on.
/// Deribit: ascending pages from `since_ms` until `has_more` is false or
/// `max_pages` requests were made.
pub fn fetch_trades(
    venue: Venue,
    coin: &str,
    since_ms: i64,
    now_ms: i64,
    max_pages: usize,
) -> Result<TradePage> {
    let coin = check_coin(coin)?;
    match venue {
        Venue::Bybit => fetch_bybit_trades(&coin, since_ms, max_pages),
        Venue::Deribit => fetch_deribit_trades(&coin, since_ms, now_ms, max_pages),
    }
}

fn fetch_bybit_trades(coin: &str, since_ms: i64, max_pages: usize) -> Result<TradePage> {
    if max_pages == 0 {
        return Ok(TradePage {
            trades: Vec::new(),
            skipped: 0,
            partial: true,
        });
    }
    let body = get(&bybit_trades_url(coin)?)?;
    let (all, skipped) = bybit::parse_trades(&body, coin)?;
    let partial = bybit_window_partial(&bybit::raw_trade_times(&body)?, since_ms);
    let trades = all.into_iter().filter(|t| t.time_ms >= since_ms).collect();
    Ok(TradePage {
        trades,
        skipped,
        partial,
    })
}

fn fetch_deribit_trades(
    coin: &str,
    since_ms: i64,
    now_ms: i64,
    max_pages: usize,
) -> Result<TradePage> {
    let get_page = |start: i64| -> Result<RawPage> {
        deribit::parse_trade_page(&get(&deribit_trades_url(coin, start, now_ms)?)?)
    };
    collect_deribit_pages(coin, since_ms, now_ms, max_pages, get_page, || {
        sleep(PAGE_PAUSE)
    })
}

/// The Deribit pager without the network. `get_page(start_ms)` returns the
/// ascending page that starts at `start_ms`; `pause` runs before every page
/// after the first. Stops when `has_more` is false, the start passes
/// `now_ms`, `max_pages` pages were read, or a page is empty although it
/// claims more (then `partial` is true). `coin` must be checked already.
pub fn collect_deribit_pages(
    coin: &str,
    since_ms: i64,
    now_ms: i64,
    max_pages: usize,
    mut get_page: impl FnMut(i64) -> Result<RawPage>,
    mut pause: impl FnMut(),
) -> Result<TradePage> {
    let mut out = TradePage {
        trades: Vec::new(),
        skipped: 0,
        partial: false,
    };
    let mut seen = HashSet::new();
    let mut start = since_ms;
    let mut more = true;
    for page_no in 0..max_pages {
        if !more || start > now_ms {
            return Ok(out);
        }
        if page_no > 0 {
            pause();
        }
        let page = get_page(start)?;
        if page.times.is_empty() && page.has_more {
            out.partial = true;
            return Ok(out);
        }
        let (trades, skipped) = deribit::filter_page(&page, coin);
        // Rows at the restart millisecond come back on the next page: keep one copy.
        let fresh = trades.into_iter().filter(|t| seen.insert(t.id.clone()));
        out.trades.extend(fresh);
        out.skipped += skipped;
        more = page.has_more;
        // A full page stuck on one millisecond: the rest of it cannot be paged.
        out.partial |= more && page.times.iter().all(|&t| t <= start);
        start = next_start_from_times(&page.times, start);
    }
    out.partial |= more && start <= now_ms;
    Ok(out)
}
