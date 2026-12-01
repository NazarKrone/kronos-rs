// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! How long the history link waits before the next request, and how many
//! pages a request may read. Pure functions, no clock and no network.

use crate::fetch::PAGE_LIMIT;
use crate::symbol::{interval_ms, source_interval};

/// Most pages one request of the link may read.
pub const MAX_LOAD_PAGES: usize = 8;
/// Pages added to a load beyond what the candles on screen need.
pub const EXTRA_LOAD_PAGES: usize = 1;
/// Pages of a request for the newest candles when the gap is small.
pub const TAIL_PAGES: usize = 1;
/// Wait between tries for a new candle the exchange does not show yet, ms.
pub const TAIL_RETRY_MS: i64 = 3_000;
/// Tries after the first one that wait `TAIL_RETRY_MS`.
pub const TAIL_FAST_RETRIES: usize = 5;
/// Wait between later tries for a new candle, ms.
pub const TAIL_SLOW_RETRY_MS: i64 = 60_000;
/// Wait after the 1st, 2nd, 3rd and every later error in a row, ms.
pub const ERROR_BACKOFF_MS: [i64; 4] = [30_000, 60_000, 120_000, 300_000];
/// Least wait after HTTP 429, ms.
pub const RATE_LIMIT_MIN_MS: i64 = 60_000;
/// Least wait after HTTP 418 (the IP is banned for a while), ms.
pub const BANNED_MIN_MS: i64 = 600_000;
/// Most wait after a rate limit, ms, whatever Retry-After says, so one
/// large or garbled header cannot stop the link for good.
pub const RATE_LIMIT_MAX_MS: i64 = 3_600_000;
/// Rows of a tail request beyond the gap: the candle it starts at and the
/// candle still forming.
const TAIL_EXTRA_ROWS: i64 = 2;
/// One second in ms.
const MS_PER_S: i64 = 1_000;

/// Wait after `failures` errors in a row, ms.
pub fn error_backoff_ms(failures: usize) -> i64 {
    let last = ERROR_BACKOFF_MS.len() - 1;
    ERROR_BACKOFF_MS[failures.saturating_sub(1).min(last)]
}

/// Wait after a rate limit, ms: `RATE_LIMIT_MIN_MS`, the Retry-After
/// header (`retry_after_s`, seconds) when longer, and at least
/// `BANNED_MIN_MS` when `banned`; never more than `RATE_LIMIT_MAX_MS`.
pub fn rate_limit_wait_ms(retry_after_s: Option<u64>, banned: bool) -> i64 {
    let asked = retry_after_s
        .map(|s| {
            i64::try_from(s)
                .unwrap_or(i64::MAX)
                .saturating_mul(MS_PER_S)
        })
        .unwrap_or(0);
    let floor = if banned {
        BANNED_MIN_MS
    } else {
        RATE_LIMIT_MIN_MS
    };
    asked.max(floor).min(RATE_LIMIT_MAX_MS)
}

/// Wait before the next try for a new candle after `misses` answers in a
/// row without it, ms.
pub fn tail_retry_ms(misses: usize) -> i64 {
    if misses <= TAIL_FAST_RETRIES {
        TAIL_RETRY_MS
    } else {
        TAIL_SLOW_RETRY_MS
    }
}

/// Source rows per app candle: 7 for 1w (built from 1d), else 1.
fn rows_per_candle(interval: &str) -> usize {
    let app = interval_ms(interval);
    let source = interval_ms(source_interval(interval));
    match (app, source) {
        (Some(a), Some(s)) if s > 0 => usize::try_from(a / s).unwrap_or(1).max(1),
        _ => 1,
    }
}

/// Pages for a load of `candles` app candles: enough at `PAGE_LIMIT` rows
/// per page plus `EXTRA_LOAD_PAGES`, at most `MAX_LOAD_PAGES`.
pub fn load_pages(candles: usize, interval: &str) -> usize {
    let rows = candles.saturating_mul(rows_per_candle(interval));
    let pages = rows.div_ceil(PAGE_LIMIT).saturating_add(EXTRA_LOAD_PAGES);
    pages.min(MAX_LOAD_PAGES)
}

/// Pages for the newest candles from `from_ms` to `to_ms` (open times, ms):
/// `TAIL_PAGES` for a small gap, more when the gap is longer than one page,
/// at most `MAX_LOAD_PAGES`.
pub fn tail_pages(from_ms: i64, to_ms: i64, interval: &str) -> usize {
    let Some(step_ms) = interval_ms(source_interval(interval)) else {
        return TAIL_PAGES;
    };
    let gap = to_ms.saturating_sub(from_ms).max(0) / step_ms;
    let rows = usize::try_from(gap.saturating_add(TAIL_EXTRA_ROWS)).unwrap_or(usize::MAX);
    rows.div_ceil(PAGE_LIMIT).clamp(TAIL_PAGES, MAX_LOAD_PAGES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbol::{DAY_MS, MINUTE_MS};

    #[test]
    fn waits() {
        let backoff: Vec<i64> = (1..=6).map(error_backoff_ms).collect();
        assert_eq!(
            backoff,
            [30_000, 60_000, 120_000, 300_000, 300_000, 300_000]
        );
        assert_eq!(rate_limit_wait_ms(Some(u64::MAX), true), RATE_LIMIT_MAX_MS);
        assert_eq!(rate_limit_wait_ms(Some(3_000), false), 3_000_000);
        let tail: Vec<i64> = (1..=7).map(tail_retry_ms).collect();
        assert_eq!(tail, [3_000, 3_000, 3_000, 3_000, 3_000, 60_000, 60_000]);
    }

    #[test]
    fn pages() {
        assert_eq!(load_pages(0, "4h"), 1);
        assert_eq!(load_pages(300, "1w"), 3, "2,100 daily rows");
        assert_eq!(load_pages(10, "2h"), 2);
        assert_eq!(tail_pages(0, MINUTE_MS, "1m"), 1);
        assert_eq!(tail_pages(0, 1_499 * MINUTE_MS, "1m"), 2);
        assert_eq!(tail_pages(0, 2 * DAY_MS, "1w"), 1);
        assert_eq!(tail_pages(0, i64::MAX, "1m"), MAX_LOAD_PAGES);
        assert_eq!(tail_pages(0, 1, "2h"), TAIL_PAGES);
    }
}
