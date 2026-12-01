// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! One fetch of the history link as a background job, and its answer.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use crate::error::FlowError;
use crate::link_source::{Job, Source};
use crate::types::History;

/// The error text of a job whose source panicked.
pub const STOPPED_TEXT: &str = "the fetch stopped unexpectedly";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    /// From the app's first candle to now.
    Load,
    /// The newest candles, until the app candle at `target_ms` is held.
    Tail { target_ms: i64 },
}

/// What one job asks for. `started_ms` is also the `now_ms` it passes on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ask {
    pub kind: Kind,
    pub from_ms: i64,
    pub pages: usize,
    pub started_ms: i64,
    /// Open time of the app's newest candle when the job began, ms. Flow
    /// candles after it are not kept: the app does not count them closed.
    pub upto_ms: i64,
}

pub(crate) enum JobError {
    Flow(FlowError),
    Other(String),
}

impl fmt::Display for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JobError::Flow(e) => e.fmt(f),
            JobError::Other(text) => f.write_str(text),
        }
    }
}

pub(crate) struct Answer {
    pub generation: u64,
    pub ask: Ask,
    pub result: Result<History, JobError>,
}

/// The coin and interval a job is for, with their generation.
pub(crate) struct Target {
    pub generation: u64,
    pub coin: String,
    pub interval: String,
    pub week_opens_ms: Vec<i64>,
}

/// A job that asks `source` and sends the answer on `tx`. A panic inside
/// the source becomes an error answer, so no job stays in flight for good.
pub(crate) fn make_job(
    source: Arc<dyn Source>,
    tx: Sender<Answer>,
    target: Target,
    ask: Ask,
) -> Job {
    Box::new(move || {
        let fetch = || {
            source.history(
                &target.coin,
                &target.interval,
                ask.from_ms,
                ask.started_ms,
                ask.pages,
                &target.week_opens_ms,
            )
        };
        let result = match catch_unwind(AssertUnwindSafe(fetch)) {
            Ok(r) => r.map_err(JobError::Flow),
            Err(_) => Err(JobError::Other(STOPPED_TEXT.to_string())),
        };
        let generation = target.generation;
        // A closed receiver means the link is gone: nobody waits.
        tx.send(Answer {
            generation,
            ask,
            result,
        })
        .ok();
    })
}
