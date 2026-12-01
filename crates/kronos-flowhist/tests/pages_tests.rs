// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The pager against a fake server. Nothing here touches the network.

use std::cell::RefCell;

use kronos_flowhist::error::FlowError;
use kronos_flowhist::{FlowCandle, Page, collect_pages};

const STEP_MS: i64 = 1_000;

fn candle(open_ms: i64) -> FlowCandle {
    FlowCandle {
        open_ms,
        close_ms: open_ms + STEP_MS - 1,
        volume_coins: 2.0,
        buy_coins: 1.0,
        sell_coins: 1.0,
    }
}

/// A server holding candles at opens 0, 1000, ... (n - 1) * 1000, the last
/// one still forming. Like Binance it returns the newest `limit` rows that
/// open at or before `end_ms`, and the parser drops the forming one.
struct Fake {
    n: i64,
    limit: usize,
    calls: RefCell<Vec<Option<i64>>>,
}

impl Fake {
    fn new(n: i64, limit: usize) -> Fake {
        Fake {
            n,
            limit,
            calls: RefCell::new(Vec::new()),
        }
    }

    fn page(&self, end_ms: Option<i64>) -> Result<Page, FlowError> {
        self.calls.borrow_mut().push(end_ms);
        let newest = end_ms.map_or(self.n - 1, |e| (e.div_euclid(STEP_MS)).min(self.n - 1));
        let oldest = (newest - self.limit as i64 + 1).max(0);
        let forming = self.n - 1;
        let kept = (oldest..=newest).filter(|&i| i != forming);
        Ok(page(kept.collect(), 0, (newest - oldest + 1) as usize))
    }
}

/// A page of candles at the given open indexes.
fn page(indexes: Vec<i64>, skipped: usize, rows: usize) -> Page {
    Page {
        candles: indexes.into_iter().map(|i| candle(i * STEP_MS)).collect(),
        skipped,
        rows,
    }
}

fn opens(c: &[FlowCandle]) -> Vec<i64> {
    c.iter().map(|c| c.open_ms).collect()
}

#[test]
fn stops_at_from_ms_and_pauses_between_pages_only() {
    let fake = Fake::new(100, 10);
    let mut pauses = 0;
    let h = collect_pages(55 * STEP_MS, 50, 10, |e| fake.page(e), || pauses += 1).unwrap();
    // Pages: 90..=98, 80..=89, 70..=79, 60..=69, 50..=59 (reaches 55).
    assert_eq!(fake.calls.borrow().len(), 5);
    assert_eq!(pauses, 4);
    assert_eq!(
        fake.calls.borrow().clone(),
        [None, Some(89_999), Some(79_999), Some(69_999), Some(59_999)]
    );
    assert_eq!(
        opens(&h.candles),
        (55..=98).map(|i| i * STEP_MS).collect::<Vec<_>>()
    );
    assert!(!h.partial);
    assert_eq!(h.skipped, 0);
}

#[test]
fn stops_on_a_short_page() {
    let fake = Fake::new(25, 10);
    let h = collect_pages(0, 50, 10, |e| fake.page(e), || {}).unwrap();
    // Pages: 15..=23 (forming 24 dropped), 5..=14, 0..=4 (short, also reaches 0).
    assert_eq!(fake.calls.borrow().len(), 3);
    assert_eq!(h.candles.len(), 24);
    assert!(!h.partial);
    // History older than any candle: stops on the short page, not partial.
    let fake = Fake::new(25, 10);
    let h = collect_pages(-1_000_000, 50, 10, |e| fake.page(e), || {}).unwrap();
    assert_eq!(fake.calls.borrow().len(), 3);
    assert_eq!(h.candles.len(), 24);
    assert!(!h.partial);
}

#[test]
fn honours_max_pages_and_reports_partial() {
    let fake = Fake::new(1_000, 10);
    let mut pauses = 0;
    let h = collect_pages(0, 3, 10, |e| fake.page(e), || pauses += 1).unwrap();
    assert_eq!(fake.calls.borrow().len(), 3);
    assert_eq!(pauses, 2);
    assert_eq!(h.candles.len(), 29);
    assert!(h.partial);
    let mut called = false;
    let h = collect_pages(
        0,
        0,
        10,
        |_| {
            called = true;
            Ok(page(Vec::new(), 0, 0))
        },
        || {},
    )
    .unwrap();
    assert!(!called && h.partial && h.candles.is_empty());
}

#[test]
fn stops_on_a_page_that_adds_nothing() {
    // A server that ignores endTime and always sends the same full page.
    let same = page((100..110).collect(), 0, 10);
    let mut calls = 0;
    let h = collect_pages(
        0,
        1_000,
        10,
        |_| {
            calls += 1;
            Ok(same.clone())
        },
        || {},
    )
    .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(h.candles.len(), 10);
    assert!(h.partial, "from_ms was not reached");
}

#[test]
fn deduplicates_overlapping_pages_and_keeps_order() {
    // Pages overlap by 3 candles and arrive in mixed order.
    let pages = [
        (20..30).rev().collect::<Vec<i64>>(),
        (13..23).collect(),
        (5..15).rev().collect(),
    ];
    let mut n = 0;
    let h = collect_pages(
        5 * STEP_MS,
        10,
        10,
        |_| {
            let p = pages.get(n).cloned().unwrap_or_default();
            n += 1;
            Ok(page(p, 1, 11))
        },
        || {},
    )
    .unwrap();
    assert_eq!(
        opens(&h.candles),
        (5..30).map(|i| i * STEP_MS).collect::<Vec<_>>()
    );
    assert_eq!(h.skipped, 3);
    assert!(!h.partial);
}

const LIMITED: FlowError = FlowError::RateLimited {
    retry_after_s: Some(7),
    banned: false,
};

#[test]
fn an_error_on_the_first_page_is_the_result() {
    let r = collect_pages(0, 10, 10, |_| Err(LIMITED), || {});
    assert_eq!(r, Err(LIMITED));
}

#[test]
fn an_error_on_a_later_page_keeps_what_was_read() {
    // Review problem 5: a rate limit on page 3 must not drop pages 1 and 2.
    let fake = Fake::new(100, 10);
    let mut n = 0;
    let h = collect_pages(
        0,
        50,
        10,
        |e| {
            n += 1;
            if n == 3 { Err(LIMITED) } else { fake.page(e) }
        },
        || {},
    )
    .unwrap();
    assert_eq!(n, 3);
    assert_eq!(
        opens(&h.candles),
        (80..=98).map(|i| i * STEP_MS).collect::<Vec<_>>()
    );
    assert!(h.partial);
    assert_eq!(h.stop_error, Some(LIMITED));
}

#[test]
fn a_first_page_that_loses_several_rows_to_now_is_not_short() {
    // Review problem 1: the caller's clock is behind the exchange, so the
    // newest full page loses 3 rows (the forming one and 2 that closed on
    // the exchange after now_ms). It is still a full page of 10 raw rows.
    let mut calls = Vec::new();
    let h = collect_pages(
        0,
        50,
        10,
        |end_ms| {
            calls.push(end_ms);
            let newest = end_ms.map_or(99, |e| e.div_euclid(STEP_MS));
            let oldest = (newest - 9).max(0);
            let kept_newest = if end_ms.is_none() { newest - 3 } else { newest };
            Ok(page((oldest..=kept_newest).collect(), 0, 10))
        },
        || {},
    )
    .unwrap();
    assert_eq!(calls.len(), 10, "every page down to open 0 is read");
    assert_eq!(h.candles.len(), 97);
    assert!(!h.partial);
}
