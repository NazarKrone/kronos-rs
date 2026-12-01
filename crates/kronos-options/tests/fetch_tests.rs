// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Offline tests of the fetch helpers. Nothing here touches the network.
//! tests/fixtures/deribit-trades-history-btc.json: the first 12 rows of
//! the full capture deribit-trades-history-btc-sample.json (sorting=asc).
//! The full captures (public responses saved on 2026-11-30) are not part of this
//! repository.

use kronos_options::deribit::parse_trades;
use kronos_options::error::OptionsError;
use kronos_options::fetch::{
    PAGE_LIMIT, bybit_trades_url, bybit_window_partial, chain_url, check_coin, deribit_currency,
    deribit_trades_url, next_start, next_start_from_times,
};
use kronos_options::types::{OptionTrade, Venue};

#[test]
fn coin_names() {
    assert_eq!(check_coin("btc").unwrap(), "BTC");
    assert_eq!(check_coin("1000PEPE").unwrap(), "1000PEPE");
    assert_eq!(check_coin("ABCDEFGHIJ").unwrap(), "ABCDEFGHIJ");
    for bad in [
        "",
        "ABCDEFGHIJK",
        "BTC&x=1",
        "B C",
        "BTC-USD",
        "ÉTH",
        "BTC\n",
        "../",
    ] {
        assert!(
            matches!(check_coin(bad), Err(OptionsError::BadCoin(_))),
            "{bad:?}"
        );
    }
}

#[test]
fn urls() {
    assert_eq!(
        chain_url(Venue::Bybit, "btc").unwrap(),
        "https://api.bybit.com/v5/market/tickers?category=option&baseCoin=BTC"
    );
    assert_eq!(
        bybit_trades_url("ETH").unwrap(),
        "https://api.bybit.com/v5/market/recent-trade?category=option&baseCoin=ETH&limit=1000"
    );
    assert_eq!(
        chain_url(Venue::Deribit, "BTC").unwrap(),
        "https://www.deribit.com/api/v2/public/get_book_summary_by_currency?currency=BTC&kind=option"
    );
    assert_eq!(
        chain_url(Venue::Deribit, "sol").unwrap(),
        "https://www.deribit.com/api/v2/public/get_book_summary_by_currency?currency=USDC&kind=option"
    );
    assert_eq!(
        deribit_trades_url("ETH", 5, 9).unwrap(),
        "https://www.deribit.com/api/v2/public/get_last_trades_by_currency_and_time?currency=ETH&kind=option&start_timestamp=5&end_timestamp=9&count=1000&sorting=asc"
    );
    assert_eq!(deribit_currency("BTC"), "BTC");
    assert_eq!(deribit_currency("ETH"), "ETH");
    assert_eq!(deribit_currency("XRP"), "USDC");
    assert!(chain_url(Venue::Bybit, "BTC&category=spot").is_err());
    assert_eq!(PAGE_LIMIT, 1_000);
}

fn trade_at(time_ms: i64) -> OptionTrade {
    OptionTrade {
        id: format!("t{time_ms}"),
        time_ms,
        expiry_ms: time_ms + 1,
        strike: 1.0,
        call: true,
        taker_buy: true,
        premium_usd: 1.0,
        size_coins: 1.0,
        index: 1.0,
        block: false,
    }
}

#[test]
fn next_start_restarts_at_the_last_millisecond() {
    let page: Vec<OptionTrade> = [100, 105, 105, 130].map(trade_at).to_vec();
    assert_eq!(next_start(&page, 50), 130);
}

#[test]
fn next_start_always_advances() {
    // Every trade shares one timestamp equal to the start: move on by 1 ms.
    let same: Vec<OptionTrade> = vec![trade_at(500); 1_000];
    assert_eq!(next_start(&same, 500), 501);
    assert_eq!(next_start(&[], 500), 501);
    // Trades older than the start (should not happen) still move it forward.
    assert_eq!(next_start(&[trade_at(10)], 500), 501);
    assert_eq!(next_start(&[], i64::MAX), i64::MAX);
}

#[test]
fn paging_a_stuck_window_terminates() {
    // A window where every page answers the same trades at one millisecond.
    let mut start = 1_000;
    let end = 1_200;
    let mut pages = 0;
    while start <= end {
        let page = vec![trade_at(1_000); 1_000];
        let next = next_start(&page, start);
        assert!(next > start);
        start = next;
        pages += 1;
        assert!(pages <= 201);
    }
}

#[test]
fn next_start_on_the_captured_ascending_page() {
    let raw = include_str!("fixtures/deribit-trades-history-btc.json");
    let (trades, skipped) = parse_trades(raw, "BTC").unwrap();
    assert_eq!((trades.len(), skipped), (12, 0));
    let last = trades.iter().map(|t| t.time_ms).max().unwrap();
    let first = trades.iter().map(|t| t.time_ms).min().unwrap();
    assert_eq!(next_start(&trades, first), last);
    assert_eq!(next_start_from_times(&[first, last], first), last);
}

#[test]
fn bybit_partial_window() {
    let full: Vec<i64> = (0..1_000).map(|i| 2_000 + i).collect();
    // A full page that starts after `since` may have missed older trades.
    assert!(bybit_window_partial(&full, 1_000));
    // A full page that reaches back to `since` covers the window.
    assert!(!bybit_window_partial(&full, 2_000));
    // A short page is everything the exchange still holds.
    assert!(!bybit_window_partial(&full[..10], 0));
}

// Scripted pages for the Deribit pager. Nothing here touches the network.

use kronos_options::deribit::RawPage;
use kronos_options::fetch::{agent_config, collect_deribit_pages};

fn page(times: &[i64], has_more: bool) -> RawPage {
    RawPage {
        trades: times
            .iter()
            .map(|&t| ("BTC".to_string(), trade_at(t)))
            .collect(),
        skipped: Vec::new(),
        times: times.to_vec(),
        has_more,
    }
}

/// Runs the pager over scripted pages. Returns the result, the start of
/// every request and the number of pauses.
fn run_pages(
    script: Vec<RawPage>,
    since: i64,
    now: i64,
    max_pages: usize,
) -> (kronos_options::TradePage, Vec<i64>, usize) {
    let mut script = script.into_iter();
    let mut starts = Vec::new();
    let mut pauses = 0;
    let out = collect_deribit_pages(
        "BTC",
        since,
        now,
        max_pages,
        |start| {
            starts.push(start);
            Ok(script.next().unwrap_or_else(|| page(&[], false)))
        },
        || pauses += 1,
    )
    .unwrap();
    (out, starts, pauses)
}

#[test]
fn pager_stops_when_the_exchange_has_no_more() {
    let script = vec![
        page(&[10, 20], true),
        page(&[20, 30], true),
        page(&[40], false),
    ];
    let (out, starts, pauses) = run_pages(script, 0, 1_000, 10);
    assert_eq!(starts, vec![0, 20, 30]);
    assert_eq!(pauses, 2);
    assert!(!out.partial);
    // The trade at 20 came twice (restart millisecond) and is kept once.
    let times: Vec<i64> = out.trades.iter().map(|t| t.time_ms).collect();
    assert_eq!(times, vec![10, 20, 30, 40]);
}

#[test]
fn pager_honours_max_pages() {
    let script = (0..10).map(|i| page(&[i * 10 + 5], true)).collect();
    let (out, starts, pauses) = run_pages(script, 0, 1_000, 3);
    assert_eq!((starts.len(), pauses), (3, 2));
    assert!(out.partial);
    let (out, starts, pauses) = run_pages(vec![], 0, 1_000, 0);
    assert_eq!((starts.len(), pauses), (0, 0));
    assert!(out.partial);
}

#[test]
fn pager_stops_on_an_empty_page_that_claims_more() {
    let script = vec![page(&[5], true), page(&[], true), page(&[700], false)];
    let (out, starts, _) = run_pages(script, 0, 1_000, 100);
    assert_eq!(starts.len(), 2);
    assert!(out.partial);
}

#[test]
fn pager_stops_past_now_and_flags_a_stuck_millisecond() {
    let (out, starts, _) = run_pages(vec![page(&[1_500], true)], 0, 1_000, 100);
    assert_eq!(starts, vec![0]);
    assert!(!out.partial);
    let stuck = vec![page(&[0; 5], true), page(&[2], false)];
    let (out, starts, _) = run_pages(stuck, 0, 1_000, 100);
    assert_eq!(starts, vec![0, 1]);
    assert!(out.partial);
}

#[test]
fn agent_follows_no_redirect_and_only_https() {
    let c = agent_config();
    assert_eq!(c.max_redirects(), 0);
    assert!(c.https_only());
}
