// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The seams of the history link: where history comes from (`Source`) and
//! where a fetch runs (`Runner`), with their live forms. Nothing here is
//! called on the UI thread except `Runner::run`, which only starts a job.

use crate::error::Result;
use crate::fetch::fetch_history;
use crate::types::History;

/// Name of the thread `ThreadRunner` starts for each job.
pub const THREAD_NAME: &str = "flowhist-fetch";

/// A unit of background work.
pub type Job = Box<dyn FnOnce() + Send>;

/// Where flow history comes from.
pub trait Source: Send + Sync + 'static {
    /// Closed candles of one app coin and interval from `from_ms` to
    /// `now_ms` (ms), at most `max_pages` pages. For 1w the daily candles
    /// are summed onto `week_opens_ms`; other intervals get an empty slice.
    fn history(
        &self,
        coin: &str,
        interval: &str,
        from_ms: i64,
        now_ms: i64,
        max_pages: usize,
        week_opens_ms: &[i64],
    ) -> Result<History>;
}

/// The public Binance futures candle endpoint through `fetch_history`.
pub struct LiveSource;

impl Source for LiveSource {
    fn history(
        &self,
        coin: &str,
        interval: &str,
        from_ms: i64,
        now_ms: i64,
        max_pages: usize,
        week_opens_ms: &[i64],
    ) -> Result<History> {
        fetch_history(coin, interval, from_ms, now_ms, max_pages, week_opens_ms)
    }
}

/// Runs a job somewhere. `Err` with a reason when it could not be started.
pub trait Runner: 'static {
    fn run(&self, job: Job) -> std::result::Result<(), String>;
}

/// Runs each job on its own detached, named thread.
pub struct ThreadRunner;

impl Runner for ThreadRunner {
    fn run(&self, job: Job) -> std::result::Result<(), String> {
        std::thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(job)
            .map(|_| ())
            .map_err(|e| format!("could not start a fetch: {e}"))
    }
}
