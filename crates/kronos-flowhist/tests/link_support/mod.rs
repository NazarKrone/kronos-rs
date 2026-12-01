// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Shared helpers of the link tests: a scripted source, runners that run
//! jobs inline, hold them or refuse them, and a frame driver. No network,
//! no threads, no sleeping.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kronos_flowhist::fetch::PAGE_LIMIT;
use kronos_flowhist::link::HistoryLink;
use kronos_flowhist::link_source::{Job, Runner, Source};
use kronos_flowhist::symbol::HOUR_MS;
use kronos_flowhist::{FlowCandle, History, Result};

/// 2026-11-30 12:00:00 UTC, on a 4h boundary.
pub const T0: i64 = 1_796_040_000_000;
/// Four hours in ms.
pub const H4: i64 = 4 * HOUR_MS;
/// Time between two driven frames, ms.
pub const STEP_MS: i64 = 100;

/// `n` open times from `first`, `step_ms` apart.
pub fn opens(first: i64, n: usize, step_ms: i64) -> Vec<i64> {
    (0..n as i64).map(|i| first + i * step_ms).collect()
}

/// `n` closed 4h opens, the newest at `T0 - H4`.
pub fn opens_4h(n: usize) -> Vec<i64> {
    opens(T0 - n as i64 * H4, n, H4)
}

/// A flow candle with `buy` coins bought and 1 coin sold.
pub fn flow(open_ms: i64, step_ms: i64, buy: f64) -> FlowCandle {
    FlowCandle {
        open_ms,
        close_ms: open_ms + step_ms - 1,
        volume_coins: buy + 1.0,
        buy_coins: buy,
        sell_coins: 1.0,
    }
}

pub fn candles(opens: &[i64], step_ms: i64, buy: f64) -> Vec<FlowCandle> {
    opens.iter().map(|&o| flow(o, step_ms, buy)).collect()
}

pub fn history(candles: Vec<FlowCandle>) -> History {
    History {
        candles,
        skipped: 0,
        partial: false,
        stop_error: None,
    }
}

/// One call the link made.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub coin: String,
    pub interval: String,
    pub from_ms: i64,
    pub now_ms: i64,
    pub max_pages: usize,
    pub week_opens_ms: Vec<i64>,
}

enum Reply {
    Answer(Result<History>),
    Panic,
}

#[derive(Default)]
struct Script {
    replies: VecDeque<Reply>,
    calls: Vec<Call>,
    exchange: HashMap<(String, String), Vec<FlowCandle>>,
}

/// Answers from a script. With the script empty it answers what a pager
/// would read from its exchange for the coin and interval (see `paged`).
#[derive(Default)]
pub struct FakeSource {
    script: Mutex<Script>,
}

impl FakeSource {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn push(&self, r: Result<History>) {
        self.script
            .lock()
            .unwrap()
            .replies
            .push_back(Reply::Answer(r));
    }

    pub fn push_panic(&self) {
        self.script.lock().unwrap().replies.push_back(Reply::Panic);
    }

    pub fn set_exchange(&self, coin: &str, interval: &str, candles: Vec<FlowCandle>) {
        let key = (coin.to_string(), interval.to_string());
        self.script.lock().unwrap().exchange.insert(key, candles);
    }

    pub fn calls(&self) -> Vec<Call> {
        self.script.lock().unwrap().calls.clone()
    }

    pub fn count(&self) -> usize {
        self.script.lock().unwrap().calls.len()
    }

    pub fn call_times(&self) -> Vec<i64> {
        self.calls().iter().map(|c| c.now_ms).collect()
    }
}

impl Source for FakeSource {
    fn history(
        &self,
        coin: &str,
        interval: &str,
        from_ms: i64,
        now_ms: i64,
        max_pages: usize,
        week_opens_ms: &[i64],
    ) -> Result<History> {
        let reply = {
            let mut s = self.script.lock().unwrap();
            s.calls.push(Call {
                coin: coin.to_string(),
                interval: interval.to_string(),
                from_ms,
                now_ms,
                max_pages,
                week_opens_ms: week_opens_ms.to_vec(),
            });
            let key = (coin.to_string(), interval.to_string());
            let held = s.exchange.get(&key).cloned().unwrap_or_default();
            let fallback = paged(held, interval, from_ms, now_ms, max_pages);
            s.replies.pop_front().unwrap_or(Reply::Answer(Ok(fallback)))
        };
        match reply {
            Reply::Answer(r) => r,
            Reply::Panic => panic!("scripted panic"),
        }
    }
}

/// What a newest-first pager would read: the candles closed by `now_ms`
/// that open at or after `from_ms`, at most `max_pages` pages of
/// `PAGE_LIMIT` source rows (7 rows per 1w candle), newest kept. `partial`
/// when the page cap cut older candles off.
fn paged(
    held: Vec<FlowCandle>,
    interval: &str,
    from_ms: i64,
    now_ms: i64,
    max_pages: usize,
) -> History {
    let per = if interval == "1w" { 7 } else { 1 };
    let rows = max_pages * PAGE_LIMIT / per;
    let mut got: Vec<FlowCandle> = held
        .into_iter()
        .filter(|c| c.open_ms >= from_ms && c.close_ms < now_ms)
        .collect();
    let cut = got.len().saturating_sub(rows);
    got.drain(..cut);
    History {
        partial: cut > 0,
        ..history(got)
    }
}

/// Runs each job at once on the calling thread.
pub struct InlineRunner;

impl Runner for InlineRunner {
    fn run(&self, job: Job) -> std::result::Result<(), String> {
        job();
        Ok(())
    }
}

/// Keeps jobs until the test runs them.
#[derive(Clone, Default)]
pub struct HeldRunner {
    jobs: Arc<Mutex<Vec<Job>>>,
}

impl HeldRunner {
    pub fn held(&self) -> usize {
        self.jobs.lock().unwrap().len()
    }

    /// Runs the held jobs, newest first.
    pub fn run_newest_first(&self) {
        let jobs: Vec<Job> = std::mem::take(&mut *self.jobs.lock().unwrap());
        for job in jobs.into_iter().rev() {
            job();
        }
    }
}

impl Runner for HeldRunner {
    fn run(&self, job: Job) -> std::result::Result<(), String> {
        self.jobs.lock().unwrap().push(job);
        Ok(())
    }
}

/// Never starts a job; counts the tries.
#[derive(Clone, Default)]
pub struct FailingRunner {
    pub tries: Arc<AtomicUsize>,
}

impl FailingRunner {
    pub fn tries(&self) -> usize {
        self.tries.load(Ordering::SeqCst)
    }
}

impl Runner for FailingRunner {
    fn run(&self, _job: Job) -> std::result::Result<(), String> {
        self.tries.fetch_add(1, Ordering::SeqCst);
        Err("no thread".into())
    }
}

pub fn inline_link(src: &Arc<FakeSource>) -> HistoryLink {
    HistoryLink::new(src.clone(), Box::new(InlineRunner))
}

pub fn held_link(src: &Arc<FakeSource>) -> (HistoryLink, HeldRunner) {
    let runner = HeldRunner::default();
    let link = HistoryLink::new(src.clone(), Box::new(runner.clone()));
    (link, runner)
}

/// Frames from `from_ms` up to but not including `to_ms`, `STEP_MS` apart.
pub fn drive(
    l: &mut HistoryLink,
    coin: &str,
    interval: &str,
    opens: &[i64],
    from_ms: i64,
    to_ms: i64,
) {
    let mut t = from_ms;
    while t < to_ms {
        l.frame(coin, interval, opens, t);
        t += STEP_MS;
    }
}

/// A BTC 4h link that has loaded `opens` from its exchange; the load went
/// out at `T0` and was read at `T0 + 1`.
pub fn loaded(src: &Arc<FakeSource>, opens: &[i64]) -> HistoryLink {
    src.set_exchange("BTC", "4h", candles(opens, H4, 1.0));
    let mut l = inline_link(src);
    l.frame("BTC", "4h", opens, T0);
    l.frame("BTC", "4h", opens, T0 + 1);
    l
}
