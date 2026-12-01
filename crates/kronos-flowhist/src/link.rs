// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Keeps the order flow history of the candles on screen loaded and current
//! for a charting app that calls `HistoryLink::frame` once per UI frame.
//!
//! Nothing here blocks: every fetch runs on the `Runner` and answers over a
//! channel that `frame` reads without waiting. One job of the current coin
//! and interval runs at once, at most `MAX_OUTSTANDING` counting jobs of a
//! coin or interval left behind; their answers are dropped.
//!
//! Requests: the first load of a coin and interval; the newest candles when
//! the app shows a closed candle the link does not hold (at once, then every
//! 3 s up to 5 times, then every 60 s); older history when the app's first
//! candle moves back past every load so far, unless a load already hit the
//! page cap. Once every app candle that can have a flow candle has one,
//! nothing is requested. After an error the wait is 30 s, 60 s, 120 s, then
//! 300 s; a rate limit waits longer (see `link_schedule`) and also holds
//! after a coin switch, even when it came for a coin left behind, because
//! the limit is on the IP. A coin the exchange does not list is not asked
//! again until the coin changes. Job starts are spaced by `StartBudget`:
//! `START_BURST` back to back, then one per `START_SPACING_MS`. A clock
//! that jumps back never makes a wait longer than its length.

mod answer;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use crate::link_job::{Answer, Ask, JobError, Kind, Target, make_job};
use crate::link_schedule::{load_pages, tail_pages};
use crate::link_source::{LiveSource, Runner, Source, ThreadRunner};
use crate::link_view::{Tail, View, ViewKey};
use crate::link_wait::{StartBudget, Wait};
use crate::matching;
use crate::symbol::WEEKLY;
use crate::types::FlowCandle;

pub use crate::link_job::STOPPED_TEXT;
pub use crate::link_view::Status;
pub use crate::link_wait::{START_BURST, START_SPACING_MS};

/// Jobs that may run at once, counting ones whose answer will be dropped
/// because the coin or interval changed.
pub const MAX_OUTSTANDING: usize = 3;
/// Most flow candles held; the newest are kept.
pub const MAX_HELD_CANDLES: usize = 20_000;

/// State of one coin and interval, dropped as a whole on a switch.
#[derive(Default)]
struct Round {
    in_flight: Option<Ask>,
    answered: bool,
    partial: bool,
    /// Oldest start of a load that finished without an error, ms.
    done_from_ms: Option<i64>,
    /// From here to the newest held candle the exchange has answered, ms.
    known_from_ms: Option<i64>,
    /// Oldest open a load cut by the page cap reached, ms. Nothing older
    /// can be read: every request starts at the newest page.
    floor_ms: Option<i64>,
    tail: Tail,
    failures: usize,
    last_error: Option<String>,
    error_wait: Option<Wait>,
}

/// Loads and keeps the flow history of the app's candles.
pub struct HistoryLink {
    source: Arc<dyn Source>,
    runner: Box<dyn Runner>,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    coin: String,
    interval: String,
    generation: u64,
    candles: Vec<FlowCandle>,
    version: u64,
    outstanding: usize,
    not_listed: bool,
    round: Round,
    /// Kept across switches: a rate limit is on the IP.
    rate_wait: Option<Wait>,
    budget: StartBudget,
    now_ms: i64,
    view: View,
}

impl HistoryLink {
    /// A link that has fetched nothing. Starts no thread and no request.
    pub fn new(source: Arc<dyn Source>, runner: Box<dyn Runner>) -> Self {
        let (tx, rx) = channel();
        Self {
            source,
            runner,
            tx,
            rx,
            coin: String::new(),
            interval: String::new(),
            generation: 0,
            candles: Vec::new(),
            version: 0,
            outstanding: 0,
            not_listed: false,
            round: Round::default(),
            rate_wait: None,
            budget: StartBudget::default(),
            now_ms: 0,
            view: View::default(),
        }
    }

    /// The app's link: the public endpoint, one thread per job.
    pub fn live() -> Self {
        Self::new(Arc::new(LiveSource), Box::new(ThreadRunner))
    }

    /// Call once per UI frame. `opens_ms` are the open times of the app's
    /// closed candles in ascending order, possibly empty; `now_ms` is the
    /// local clock. Reads finished jobs and starts what is due.
    pub fn frame(&mut self, coin: &str, interval: &str, opens_ms: &[i64], now_ms: i64) {
        self.now_ms = now_ms;
        self.drain(now_ms);
        self.switch_if_needed(coin, interval);
        self.rebase_waits(now_ms);
        self.start_due(opens_ms, now_ms);
        let key = ViewKey {
            len: opens_ms.len(),
            first: opens_ms.first().copied(),
            last: opens_ms.last().copied(),
            version: self.version,
            generation: self.generation,
            known_from_ms: self.round.known_from_ms,
        };
        self.view.update(key, opens_ms, &self.candles);
    }

    /// Changes exactly when the held candles change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// For each app open time, `(buy coins, sell coins)` of the held flow
    /// candle with that open time, or `None`. Call `frame` first in each UI
    /// frame, so the held candles are those of the coin and interval shown.
    pub fn splits(&self, opens_ms: &[i64]) -> Vec<Option<(f64, f64)>> {
        matching::splits(opens_ms, &self.candles)
    }

    /// As `splits`, but all `None` unless `coin` and `interval` are those
    /// of the held candles, so the order of calls in a UI frame does not
    /// matter.
    pub fn splits_for(
        &self,
        coin: &str,
        interval: &str,
        opens_ms: &[i64],
    ) -> Vec<Option<(f64, f64)>> {
        if coin == self.coin && interval == self.interval {
            self.splits(opens_ms)
        } else {
            vec![None; opens_ms.len()]
        }
    }

    /// What the link holds and does, as of the last `frame`.
    pub fn status(&self) -> Status {
        let r = &self.round;
        Status {
            coin: self.coin.clone(),
            interval: self.interval.clone(),
            held: self.candles.len(),
            covered: self.view.covered,
            wanted: self.view.wanted,
            oldest_ms: self.candles.first().map(|c| c.open_ms),
            newest_ms: self.newest_ms(),
            in_flight: r.in_flight.is_some(),
            loading_first: !r.answered && r.in_flight.is_some_and(|a| a.kind == Kind::Load),
            not_listed: self.not_listed,
            partial: r.partial,
            last_error: r.last_error.clone(),
            next_try_ms: self.next_try_ms(),
        }
    }

    fn newest_ms(&self) -> Option<i64> {
        self.candles.last().map(|c| c.open_ms)
    }

    /// The latest of the waits still running at the last frame.
    fn next_try_ms(&self) -> Option<i64> {
        if self.not_listed {
            return None;
        }
        let tail = self.round.tail.next_try_ms(self.newest_ms());
        let waits = [self.round.error_wait, self.rate_wait];
        let ends = waits.into_iter().flatten().map(Wait::until_ms);
        ends.chain(tail).filter(|&t| t > self.now_ms).max()
    }

    /// A new coin or interval: a new generation, nothing held, errors
    /// forgotten. "Not listed" is kept when only the interval changed.
    fn switch_if_needed(&mut self, coin: &str, interval: &str) {
        let same_coin = self.coin == coin;
        if self.generation > 0 && same_coin && self.interval == interval {
            return;
        }
        if !same_coin {
            self.coin = coin.to_string();
            self.not_listed = false;
        }
        self.interval = interval.to_string();
        self.generation += 1;
        if !self.candles.is_empty() {
            self.candles = Vec::new();
            self.version += 1;
        }
        self.round = Round::default();
    }

    fn rebase_waits(&mut self, now_ms: i64) {
        let waits = [&mut self.round.error_wait, &mut self.rate_wait];
        for w in waits.into_iter().flatten() {
            w.rebase(now_ms);
        }
        self.round.tail.rebase(now_ms);
        self.budget.rebase(now_ms);
    }

    fn waiting(&self, now_ms: i64) -> bool {
        let waits = [self.round.error_wait, self.rate_wait];
        waits.into_iter().flatten().any(|w| w.running(now_ms))
    }

    fn start_due(&mut self, opens_ms: &[i64], now_ms: i64) {
        let busy = self.round.in_flight.is_some() || self.outstanding >= MAX_OUTSTANDING;
        let held_back = self.not_listed || !self.budget.ready(now_ms);
        if busy || held_back || self.waiting(now_ms) {
            return;
        }
        let (Some(&first), Some(&last)) = (opens_ms.first(), opens_ms.last()) else {
            return;
        };
        let load = Ask {
            kind: Kind::Load,
            from_ms: first,
            pages: load_pages(opens_ms.len(), &self.interval),
            started_ms: now_ms,
            upto_ms: last,
        };
        let r = &self.round;
        // After a load cut by the page cap, an older start reads nothing new.
        let older = r
            .done_from_ms
            .is_none_or(|d| first < d && r.floor_ms.is_none());
        let ask = if older {
            Some(load)
        } else {
            self.tail_ask(load, last)
        };
        if let Some(ask) = ask {
            self.start(ask, opens_ms);
        }
    }

    /// The request for the newest app candle `last_ms` when it is not held
    /// and its next try is due. With nothing held it asks what `load` asks.
    fn tail_ask(&mut self, load: Ask, last_ms: i64) -> Option<Ask> {
        let newest = self.newest_ms();
        if newest.is_some_and(|h| h >= last_ms) {
            return None;
        }
        self.round.tail.aim(last_ms);
        if !self.round.tail.due(load.started_ms) {
            return None;
        }
        let (from_ms, pages) = match newest {
            Some(h) => (h, tail_pages(h, last_ms, &self.interval)),
            None => (load.from_ms, load.pages),
        };
        let kind = Kind::Tail { target_ms: last_ms };
        Some(Ask {
            kind,
            from_ms,
            pages,
            ..load
        })
    }

    fn start(&mut self, ask: Ask, opens_ms: &[i64]) {
        let weekly = self.interval == WEEKLY;
        let target = Target {
            generation: self.generation,
            coin: self.coin.clone(),
            interval: self.interval.clone(),
            week_opens_ms: if weekly {
                opens_ms.to_vec()
            } else {
                Vec::new()
            },
        };
        let job = make_job(self.source.clone(), self.tx.clone(), target, ask);
        self.budget.spend(ask.started_ms);
        self.round.in_flight = Some(ask);
        self.outstanding += 1;
        if let Err(e) = self.runner.run(job) {
            self.outstanding = self.outstanding.saturating_sub(1);
            self.round.in_flight = None;
            self.fail(JobError::Other(e), ask.started_ms);
        }
    }
}
