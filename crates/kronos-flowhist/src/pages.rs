// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The pager without the network: walks back from the newest candle until
//! the start time is reached.

use std::collections::BTreeMap;

use crate::error::Result;
use crate::types::{FlowCandle, History, Page};

/// Why the pager stopped after a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Keep going with the next older page.
    More,
    /// History is complete for the asked range, or there is no older history.
    Done,
    /// Nothing new came back before the start time was reached.
    Stuck,
}

/// Collects pages, newest first. `get_page(None)` is the newest page;
/// after it `get_page(Some(end_ms))` asks for candles that open at or before
/// `end_ms`, which is set to the oldest open time so far minus 1 ms. Each
/// page returns its closed candles, its skipped row count and its raw row
/// count. `limit` is the row count asked per page. The pager stops when the
/// oldest candle opens at or before `from_ms`, when a page is short (fewer
/// than `limit` raw rows: no older history), when a page adds no new open
/// time (`partial` unless `from_ms` was reached), or after `max_pages`
/// pages (`partial`). An error on the first page is returned as the error.
/// An error on a later page ends the walk: the candles read so far are
/// kept, `partial` is set and the error goes in `stop_error`. `pause` runs
/// between pages, never before the first. Candles that open before
/// `from_ms` are dropped.
pub fn collect_pages(
    from_ms: i64,
    max_pages: usize,
    limit: usize,
    mut get_page: impl FnMut(Option<i64>) -> Result<Page>,
    mut pause: impl FnMut(),
) -> Result<History> {
    let mut by_open: BTreeMap<i64, FlowCandle> = BTreeMap::new();
    let mut skipped = 0;
    let mut end_ms = None;
    let mut partial = true;
    let mut stop_error = None;
    for page_no in 0..max_pages {
        if page_no > 0 {
            pause();
        }
        let page = match get_page(end_ms) {
            Ok(page) => page,
            Err(e) if page_no == 0 => return Err(e),
            Err(e) => {
                stop_error = Some(e);
                break;
            }
        };
        skipped += page.skipped;
        let added = add_new(&mut by_open, &page.candles);
        match next_step(&by_open, from_ms, limit, page.rows, added) {
            Step::More => {}
            Step::Done => {
                partial = false;
                break;
            }
            Step::Stuck => break,
        }
        end_ms = oldest_open(&by_open).map(|o| o.saturating_sub(1));
    }
    let candles = by_open
        .into_values()
        .filter(|c| c.open_ms >= from_ms)
        .collect();
    Ok(History {
        candles,
        skipped,
        partial,
        stop_error,
    })
}

/// Adds candles whose open time is not yet known. Returns how many.
fn add_new(by_open: &mut BTreeMap<i64, FlowCandle>, page: &[FlowCandle]) -> usize {
    let before = by_open.len();
    for c in page {
        by_open.entry(c.open_ms).or_insert(*c);
    }
    by_open.len() - before
}

fn oldest_open(by_open: &BTreeMap<i64, FlowCandle>) -> Option<i64> {
    by_open.keys().next().copied()
}

/// The decision after one page. `page_rows` is the page's raw row count.
fn next_step(
    by_open: &BTreeMap<i64, FlowCandle>,
    from_ms: i64,
    limit: usize,
    page_rows: usize,
    added: usize,
) -> Step {
    let reached = oldest_open(by_open).is_some_and(|o| o <= from_ms);
    let short = page_rows < limit;
    if reached || short {
        Step::Done
    } else if added == 0 {
        Step::Stuck
    } else {
        Step::More
    }
}
