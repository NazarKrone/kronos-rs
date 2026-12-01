// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! What the history link does with a finished job: rate limits from any
//! job, then the candles, holes and errors of a job of the shown coin and
//! interval.

use super::{HistoryLink, MAX_HELD_CANDLES, MAX_OUTSTANDING};
use crate::error::FlowError;
use crate::link_job::{Ask, JobError, Kind};
use crate::link_schedule::{MAX_LOAD_PAGES, error_backoff_ms, rate_limit_wait_ms};
use crate::link_view::merge_by_open;
use crate::link_wait::Wait;
use crate::types::{FlowCandle, History};

impl HistoryLink {
    pub(super) fn drain(&mut self, now_ms: i64) {
        // Bounded: never more answers than jobs that can be outstanding.
        for _ in 0..MAX_OUTSTANDING {
            let Ok(answer) = self.rx.try_recv() else {
                return;
            };
            self.outstanding = self.outstanding.saturating_sub(1);
            // A rate limit is on the IP, whichever coin the job was for.
            self.hold_rate_limit(&answer.result, now_ms);
            if answer.generation == self.generation {
                self.apply(answer.ask, answer.result, now_ms);
            }
        }
    }

    fn hold_rate_limit(&mut self, result: &Result<History, JobError>, now_ms: i64) {
        let error = match result {
            Err(JobError::Flow(e)) => Some(e),
            Ok(h) => h.stop_error.as_ref(),
            Err(JobError::Other(_)) => None,
        };
        if let Some(FlowError::RateLimited {
            retry_after_s,
            banned,
        }) = error
        {
            let wait = Wait::new(now_ms, rate_limit_wait_ms(*retry_after_s, *banned));
            self.rate_wait = Some(Wait::later(self.rate_wait, wait));
        }
    }

    fn apply(&mut self, ask: Ask, result: Result<History, JobError>, now_ms: i64) {
        self.round.in_flight = None;
        let history = match result {
            Ok(h) => h,
            Err(e) => return self.fail(e, now_ms),
        };
        self.round.answered = true;
        let oldest = history.candles.first().map(|c| c.open_ms);
        let trimmed = self.merge(&history.candles, ask.upto_ms);
        let capped = ask.pages >= MAX_LOAD_PAGES && history.stop_error.is_none();
        if history.partial && matches!(ask.kind, Kind::Tail { .. }) {
            self.tail_hole(ask.from_ms, oldest, capped);
        }
        if let Some(e) = history.stop_error {
            // The candles are used; what is missing is asked after the wait.
            self.round.partial = true;
            return self.fail(JobError::Flow(e), now_ms);
        }
        self.round.failures = 0;
        self.round.last_error = None;
        self.round.error_wait = None;
        match ask.kind {
            Kind::Load => self.load_done(ask.from_ms, history.partial, oldest, capped),
            Kind::Tail { target_ms } => {
                self.round.partial |= history.partial;
                let newest = self.newest_ms();
                self.round.tail.answered(target_ms, newest, ask.started_ms);
            }
        }
        if trimmed {
            let oldest_held = self.candles.first().map(|c| c.open_ms);
            self.round.partial = true;
            self.round.known_from_ms = self.round.known_from_ms.max(oldest_held);
        }
    }

    fn load_done(&mut self, from_ms: i64, partial: bool, oldest_ms: Option<i64>, capped: bool) {
        let r = &mut self.round;
        r.done_from_ms = Some(r.done_from_ms.map_or(from_ms, |d| d.min(from_ms)));
        let known = if partial { oldest_ms } else { Some(from_ms) };
        if let Some(k) = known {
            r.known_from_ms = Some(r.known_from_ms.map_or(k, |f| f.min(k)));
        }
        if partial && capped {
            r.floor_ms = r.floor_ms.max(oldest_ms);
        }
        r.partial = partial;
    }

    /// A partial tail whose oldest candle opens after its start left a hole
    /// below it. Only the answer's own range counts as asked. When the page
    /// cap cut it, no request can reach the hole; else a load is due.
    fn tail_hole(&mut self, from_ms: i64, oldest_ms: Option<i64>, capped: bool) {
        let Some(oldest) = oldest_ms.filter(|&o| o > from_ms) else {
            return;
        };
        let r = &mut self.round;
        r.partial = true;
        r.known_from_ms = Some(oldest);
        if capped {
            r.floor_ms = r.floor_ms.max(Some(oldest));
        } else {
            r.done_from_ms = None;
        }
    }

    pub(super) fn fail(&mut self, error: JobError, now_ms: i64) {
        let r = &mut self.round;
        r.failures += 1;
        let mut wait = error_backoff_ms(r.failures);
        match &error {
            JobError::Flow(FlowError::NotListed(_)) => self.not_listed = true,
            JobError::Flow(FlowError::RateLimited {
                retry_after_s,
                banned,
            }) => wait = wait.max(rate_limit_wait_ms(*retry_after_s, *banned)),
            _ => {}
        }
        r.last_error = Some(error.to_string());
        r.error_wait = Some(Wait::new(now_ms, wait));
    }

    /// Adds the candles of `new` that open at or before `upto_ms` to the
    /// held ones (a new candle replaces a held one of the same open time)
    /// and keeps the newest `MAX_HELD_CANDLES`. Bumps the version when
    /// anything changed. True when old candles were cut.
    fn merge(&mut self, new: &[FlowCandle], upto_ms: i64) -> bool {
        let end = new.partition_point(|c| c.open_ms <= upto_ms);
        let new = new.get(..end).unwrap_or_default();
        if new.is_empty() {
            return false;
        }
        let merged = merge_by_open(&self.candles, new);
        let cut = merged.len().saturating_sub(MAX_HELD_CANDLES);
        let kept = merged.get(cut..).unwrap_or_default();
        if kept != self.candles.as_slice() {
            self.candles = kept.to_vec();
            self.version += 1;
        }
        cut > 0
    }
}
