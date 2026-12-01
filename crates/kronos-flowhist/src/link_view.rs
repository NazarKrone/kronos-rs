// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! What the history link reports, and the small pieces of its state that
//! need no clock: the chase of a new candle, the merge of held candles and
//! the coverage of the app's candles.

use crate::link_schedule::tail_retry_ms;
use crate::link_wait::Wait;
use crate::matching;
use crate::types::FlowCandle;

/// What the link holds and does, for the app to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub coin: String,
    pub interval: String,
    /// Flow candles held.
    pub held: usize,
    /// App candles of the last `frame` that have a flow candle.
    pub covered: usize,
    /// App candles of the last `frame` that can have a flow candle: all of
    /// them except those the exchange was asked for and does not have.
    pub wanted: usize,
    /// Open time of the oldest flow candle held, ms.
    pub oldest_ms: Option<i64>,
    /// Open time of the newest flow candle held, ms.
    pub newest_ms: Option<i64>,
    /// A job of this coin and interval is running.
    pub in_flight: bool,
    /// The first load of this coin and interval is running.
    pub loading_first: bool,
    /// The exchange does not list the coin; nothing more is asked for it.
    pub not_listed: bool,
    /// Older flow candles inside the app's range may be missing.
    pub partial: bool,
    /// Text of the last error; cleared by a good answer.
    pub last_error: Option<String>,
    /// No request before this time, ms; `None` when nothing waits.
    pub next_try_ms: Option<i64>,
}

/// The chase of one new app candle.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tail {
    pub target_ms: Option<i64>,
    misses: usize,
    next: Option<Wait>,
}

impl Tail {
    /// Aims at the app candle opening at `target_ms`. A new target starts
    /// with no misses, so its first try goes out at once.
    pub fn aim(&mut self, target_ms: i64) {
        if self.target_ms != Some(target_ms) {
            *self = Tail {
                target_ms: Some(target_ms),
                ..Tail::default()
            };
        }
    }

    pub fn due(&self, now_ms: i64) -> bool {
        self.next.is_none_or(|w| !w.running(now_ms))
    }

    pub fn rebase(&mut self, now_ms: i64) {
        if let Some(w) = self.next.as_mut() {
            w.rebase(now_ms);
        }
    }

    /// After a good answer for `target_ms` that began at `started_ms`: done
    /// when the newest held candle reached it, else the next try waits
    /// `tail_retry_ms` from the start of this one.
    pub fn answered(&mut self, target_ms: i64, newest_ms: Option<i64>, started_ms: i64) {
        if newest_ms.is_some_and(|n| n >= target_ms) {
            self.misses = 0;
            self.next = None;
        } else if self.target_ms == Some(target_ms) {
            self.misses += 1;
            self.next = Some(Wait::new(started_ms, tail_retry_ms(self.misses)));
        }
    }

    /// The time of the next try while the target is not held, ms.
    pub fn next_try_ms(&self, newest_ms: Option<i64>) -> Option<i64> {
        let chasing = self
            .target_ms
            .is_some_and(|t| newest_ms.is_none_or(|n| n < t));
        self.next.filter(|_| chasing).map(Wait::until_ms)
    }
}

/// Inputs of the cached coverage; it is rebuilt only when one moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ViewKey {
    pub len: usize,
    pub first: Option<i64>,
    pub last: Option<i64>,
    pub version: u64,
    pub generation: u64,
    pub known_from_ms: Option<i64>,
}

/// Coverage of the last app candles given to `frame`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct View {
    key: Option<ViewKey>,
    pub covered: usize,
    pub wanted: usize,
}

impl View {
    /// Rebuilds the counts when `key` moved: O(n + m), else O(1).
    pub fn update(&mut self, key: ViewKey, opens_ms: &[i64], held: &[FlowCandle]) {
        if self.key == Some(key) {
            return;
        }
        let (covered, wanted) = coverage(opens_ms, held, key.known_from_ms);
        *self = View {
            key: Some(key),
            covered,
            wanted,
        };
    }
}

/// Both lists in ascending open time, merged; on equal open times the
/// candle of `new` is kept.
pub(crate) fn merge_by_open(held: &[FlowCandle], new: &[FlowCandle]) -> Vec<FlowCandle> {
    let mut out = Vec::with_capacity(held.len() + new.len());
    let (mut i, mut j) = (0, 0);
    while let (Some(h), Some(n)) = (held.get(i), new.get(j)) {
        if h.open_ms < n.open_ms {
            out.push(*h);
            i += 1;
        } else {
            if h.open_ms == n.open_ms {
                i += 1;
            }
            out.push(*n);
            j += 1;
        }
    }
    out.extend_from_slice(held.get(i..).unwrap_or_default());
    out.extend_from_slice(new.get(j..).unwrap_or_default());
    out
}

/// App candles with a flow candle, and app candles that can have one: all
/// except those from `known_from_ms` to the newest held candle without one,
/// because the exchange was asked for that range and does not have them.
pub(crate) fn coverage(
    opens_ms: &[i64],
    held: &[FlowCandle],
    known_from_ms: Option<i64>,
) -> (usize, usize) {
    let newest = held.last().map(|c| c.open_ms);
    let checked = |o: i64| known_from_ms.is_some_and(|f| o >= f) && newest.is_some_and(|n| o <= n);
    let splits = matching::splits(opens_ms, held);
    let covered = splits.iter().filter(|s| s.is_some()).count();
    let missing = opens_ms
        .iter()
        .zip(&splits)
        .filter(|(o, s)| s.is_none() && checked(**o))
        .count();
    (covered, opens_ms.len() - missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(open_ms: i64, buy: f64) -> FlowCandle {
        FlowCandle {
            open_ms,
            close_ms: open_ms + 9,
            volume_coins: buy,
            buy_coins: buy,
            sell_coins: 0.0,
        }
    }

    #[test]
    fn merge_keeps_order_and_prefers_the_new_candle() {
        let held = [c(10, 1.0), c(20, 1.0), c(40, 1.0)];
        let new = [c(20, 2.0), c(30, 2.0), c(50, 2.0)];
        let got = merge_by_open(&held, &new);
        let opens: Vec<i64> = got.iter().map(|c| c.open_ms).collect();
        assert_eq!(opens, [10, 20, 30, 40, 50]);
        assert_eq!(got[1].buy_coins, 2.0);
        assert_eq!(merge_by_open(&[], &new), new);
        assert_eq!(merge_by_open(&held, &[]), held);
    }

    #[test]
    fn coverage_counts_only_unasked_candles_as_wanted() {
        let held = [c(20, 1.0), c(40, 1.0)];
        let opens = [10, 20, 30, 40, 50];
        assert_eq!(coverage(&opens, &held, None), (2, 5));
        assert_eq!(coverage(&opens, &held, Some(10)), (2, 3));
        assert_eq!(coverage(&opens, &[], Some(10)), (0, 5));
    }
}
