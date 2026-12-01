// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Net drift: running total of taker option premium.
//!
//! A taker buy adds its premium, a taker sell subtracts it. Calls and puts
//! are kept apart. Positive call drift means takers paid more for calls than
//! they received for them since the start time.

use std::collections::{BTreeMap, HashSet};

use crate::types::OptionTrade;

/// Most trades a book keeps; the oldest are dropped first beyond it.
pub const MAX_BOOK_TRADES: usize = 200_000;
/// Milliseconds in a UTC day.
pub const MS_PER_DAY: i64 = 86_400_000;

/// Trades of one venue and coin, unique by id, ordered by time then id.
#[derive(Clone, Debug)]
pub struct TradeBook {
    trades: BTreeMap<(i64, String), OptionTrade>,
    ids: HashSet<String>,
    cap: usize,
    truncated: bool,
}

impl Default for TradeBook {
    fn default() -> Self {
        Self::new()
    }
}

impl TradeBook {
    /// An empty book holding at most `MAX_BOOK_TRADES` trades.
    pub fn new() -> Self {
        Self::with_cap(MAX_BOOK_TRADES)
    }

    /// An empty book holding at most `cap` trades.
    pub fn with_cap(cap: usize) -> Self {
        TradeBook {
            trades: BTreeMap::new(),
            ids: HashSet::new(),
            cap,
            truncated: false,
        }
    }

    /// Adds trades whose id is not in the book yet, then drops the oldest
    /// above the cap. Returns how many ids were new.
    pub fn insert(&mut self, trades: impl IntoIterator<Item = OptionTrade>) -> usize {
        let mut added = 0;
        for t in trades {
            if self.ids.insert(t.id.clone()) {
                self.trades.insert((t.time_ms, t.id.clone()), t);
                added += 1;
            }
        }
        while self.trades.len() > self.cap {
            if let Some(((_, id), _)) = self.trades.pop_first() {
                self.ids.remove(&id);
                self.truncated = true;
            }
        }
        added
    }

    /// Removes every trade older than `ms`.
    pub fn prune_before(&mut self, ms: i64) {
        let keep = self.trades.split_off(&(ms, String::new()));
        let old = std::mem::replace(&mut self.trades, keep);
        for (_, id) in old.into_keys() {
            self.ids.remove(&id);
        }
    }

    pub fn len(&self) -> usize {
        self.trades.len()
    }

    pub fn is_empty(&self) -> bool {
        self.trades.is_empty()
    }

    /// True once the cap has dropped any trade.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Time of the oldest trade, ms.
    pub fn oldest_ms(&self) -> Option<i64> {
        self.trades.keys().next().map(|k| k.0)
    }

    /// Time of the newest trade, ms.
    pub fn newest_ms(&self) -> Option<i64> {
        self.trades.keys().next_back().map(|k| k.0)
    }

    /// Trades in time order.
    pub fn trades(&self) -> impl Iterator<Item = &OptionTrade> {
        self.trades.values()
    }
}

/// Running totals at the end of one bucket.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DriftPoint {
    /// End of the bucket, ms (exclusive): the totals cover trades before it.
    pub time_ms: i64,
    /// Net taker call premium since `from_ms`, USD.
    pub call_net_usd: f64,
    /// Net taker put premium since `from_ms`, USD.
    pub put_net_usd: f64,
    /// Net taker call size since `from_ms`, coins.
    pub call_net_coins: f64,
    /// Net taker put size since `from_ms`, coins.
    pub put_net_coins: f64,
    /// Index price of the last trade in the bucket, USD per coin.
    pub index: f64,
}

/// Net taker premium of a list of trades.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetPremium {
    pub call_net_usd: f64,
    pub put_net_usd: f64,
    pub call_net_coins: f64,
    pub put_net_coins: f64,
    /// Trades counted (blocks left out when asked).
    pub trades_used: usize,
}

fn add_trade(acc: &NetPremium, t: &OptionTrade) -> NetPremium {
    let sign = if t.taker_buy { 1.0 } else { -1.0 };
    let mut out = acc.clone();
    if t.call {
        out.call_net_usd += sign * t.premium_usd;
        out.call_net_coins += sign * t.size_coins;
    } else {
        out.put_net_usd += sign * t.premium_usd;
        out.put_net_coins += sign * t.size_coins;
    }
    out.trades_used += 1;
    out
}

/// Net taker premium over the trades in the order given.
pub fn net_premium(trades: &[OptionTrade], include_blocks: bool) -> NetPremium {
    trades
        .iter()
        .filter(|t| include_blocks || !t.block)
        .fold(NetPremium::default(), |acc, t| add_trade(&acc, t))
}

/// End (exclusive) of the bucket holding `time_ms`, clamped to the i64 range.
fn bucket_end(time_ms: i64, from_ms: i64, bucket_ms: i64) -> i64 {
    let (t, f, b) = (
        i128::from(time_ms),
        i128::from(from_ms),
        i128::from(bucket_ms),
    );
    let end = f + ((t - f) / b + 1) * b;
    i64::try_from(end).unwrap_or(i64::MAX)
}

/// Running net taker premium since `from_ms`, one point per `bucket_ms`
/// bucket that had a trade. Empty when `bucket_ms` is not above zero.
pub fn drift(
    book: &TradeBook,
    from_ms: i64,
    bucket_ms: i64,
    include_blocks: bool,
) -> Vec<DriftPoint> {
    if bucket_ms <= 0 {
        return Vec::new();
    }
    let mut out: Vec<DriftPoint> = Vec::new();
    let mut run = NetPremium::default();
    let used = book
        .trades()
        .filter(|t| t.time_ms >= from_ms && (include_blocks || !t.block));
    for t in used {
        run = add_trade(&run, t);
        let point = DriftPoint {
            time_ms: bucket_end(t.time_ms, from_ms, bucket_ms),
            call_net_usd: run.call_net_usd,
            put_net_usd: run.put_net_usd,
            call_net_coins: run.call_net_coins,
            put_net_coins: run.put_net_coins,
            index: t.index,
        };
        match out.last_mut() {
            Some(last) if last.time_ms == point.time_ms => *last = point,
            _ => out.push(point),
        }
    }
    out
}

/// Start of the UTC day holding `ms` (saturates at `i64::MIN`).
pub fn utc_day_start(ms: i64) -> i64 {
    ms.saturating_sub(ms.rem_euclid(MS_PER_DAY))
}
