// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Waits of the history link that do not stretch when the local clock
//! jumps back, and the budget that spaces the start of jobs.

/// Jobs that may start back to back after a quiet spell.
pub const START_BURST: usize = 4;
/// After a burst, at most one job starts per this time, ms.
pub const START_SPACING_MS: i64 = 3_000;
/// The whole burst as time, ms.
const BURST_MS: i64 = START_BURST as i64 * START_SPACING_MS;

/// A wait of `len_ms` that began at `from_ms`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wait {
    from_ms: i64,
    len_ms: i64,
}

impl Wait {
    pub fn new(from_ms: i64, len_ms: i64) -> Self {
        Self { from_ms, len_ms }
    }

    /// End of the wait, ms.
    pub fn until_ms(self) -> i64 {
        self.from_ms.saturating_add(self.len_ms)
    }

    pub fn running(self, now_ms: i64) -> bool {
        now_ms < self.until_ms()
    }

    /// A clock that went back before the start starts the wait again at
    /// `now_ms`, so no wait runs longer than its length.
    pub fn rebase(&mut self, now_ms: i64) {
        if now_ms < self.from_ms {
            self.from_ms = now_ms;
        }
    }

    /// The one of `held` and `new` that ends later.
    pub fn later(held: Option<Wait>, new: Wait) -> Wait {
        match held {
            Some(h) if h.until_ms() >= new.until_ms() => h,
            _ => new,
        }
    }
}

/// Spaces job starts: `START_BURST` back to back, then one per
/// `START_SPACING_MS`. Kept as the time when every start so far is paid
/// back (a token bucket in one number).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct StartBudget {
    paid_ms: Option<i64>,
}

impl StartBudget {
    pub fn ready(self, now_ms: i64) -> bool {
        let slack = BURST_MS - START_SPACING_MS;
        self.paid_ms
            .is_none_or(|p| now_ms >= p.saturating_sub(slack))
    }

    pub fn spend(&mut self, now_ms: i64) {
        let base = self.paid_ms.map_or(now_ms, |p| p.max(now_ms));
        self.paid_ms = Some(base.saturating_add(START_SPACING_MS));
    }

    /// A clock that went back keeps at most one burst of debt.
    pub fn rebase(&mut self, now_ms: i64) {
        let most = now_ms.saturating_add(BURST_MS);
        self.paid_ms = self.paid_ms.map(|p| p.min(most));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_restarts_when_the_clock_goes_back() {
        let mut w = Wait::new(1_000, 500);
        assert!(w.running(1_499) && !w.running(1_500));
        w.rebase(2_000);
        assert_eq!(w.until_ms(), 1_500, "a forward clock changes nothing");
        w.rebase(0);
        assert_eq!(w.until_ms(), 500);
        assert_eq!(Wait::later(Some(w), Wait::new(0, 100)), w);
        assert_eq!(Wait::later(None, w), w);
    }

    #[test]
    fn the_budget_allows_a_burst_then_one_start_per_spacing() {
        let mut b = StartBudget::default();
        let mut starts = Vec::new();
        for t in (0..30_000).step_by(100) {
            if b.ready(t) {
                b.spend(t);
                starts.push(t);
            }
        }
        assert_eq!(starts[..START_BURST], [0, 100, 200, 300]);
        assert_eq!(starts.len(), START_BURST + 30_000 / 3_000 - 1);
        b.rebase(-1_000_000);
        assert!(!b.ready(-1_000_000));
        assert!(b.ready(-1_000_000 + START_SPACING_MS));
    }
}
