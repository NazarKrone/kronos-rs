// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! State and background work of the Options page.
//!
//! Nothing here touches the network on the UI thread. `frame` runs once per
//! UI frame while the page is open: it reads finished jobs, drops answers of
//! an older coin or venue, and starts what is due on the `Runner` (a detached
//! thread in the app, inline in tests). `frame_chain` does the same for the
//! chain only, while the chart shows the GEX levels. Otherwise nothing runs.
//!
//! Schedule: the chain every 60 s and the trades every 30 s (none while the
//! coin is not listed), counted from the start of the last good fetch; after
//! an error 60 s, 120 s, 240 s, then 600 s from the error, and nothing from
//! Bybit for 10 minutes after its 403. Refresh never cuts a wait short. One
//! chain and one trades job of the current coin and venue at once, at most
//! `MAX_OUTSTANDING` of each kind counting those of a coin or venue left.
//!
//! The exposure maths uses the exchange's snapshot time as "now", never the
//! local clock.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use kronos_options::fetch::check_coin;
use kronos_options::{
    Chain, DriftPoint, NetPremium, StrikeRow, Totals, TradeBook, TradePage, Venue, by_strike,
    drift, flip_level, gex_profile, totals, utc_day_start,
};

/// Chain refresh interval, ms.
pub const CHAIN_EVERY_MS: i64 = 60_000;
/// Trades refresh interval, ms.
pub const TRADES_EVERY_MS: i64 = 30_000;
/// Wait after the 1st, 2nd, 3rd and every later error in a row, ms.
pub const BACKOFF_MS: [i64; 4] = [60_000, 120_000, 240_000, 600_000];
/// Refresh does nothing when a fetch began less than this ago, ms.
pub const REFRESH_GUARD_MS: i64 = 5_000;
/// Pages of the first trades request of a coin and venue (the whole UTC day).
pub const FIRST_PAGES: usize = 40;
/// Pages of every later trades request (what is new since the newest trade).
pub const NEXT_PAGES: usize = 3;
/// Added to the local clock as the end of a trades request, ms, so a slow
/// local clock cannot hide the newest trades.
pub const END_SLACK_MS: i64 = 60_000;
/// Drift bucket, ms (5 minutes).
pub const BUCKET_MS: i64 = 300_000;
/// Jobs of one kind that may run at once, including ones whose answer will be
/// dropped because the coin or venue changed.
pub const MAX_OUTSTANDING: usize = 3;
#[cfg(test)]
pub use crate::options_source::{BYBIT_BAN_MS, deribit_pages_with_reach};
pub use crate::options_source::{
    Job, LiveSource, NOT_LISTED, Runner, Source, ThreadRunner, TradesAnswer, min_wait_ms,
};

/// State of one kind of job. Times are local clock ms.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobStatus {
    /// Start of the job still running, if one is.
    pub in_flight_since_ms: Option<i64>,
    /// Start of the last job.
    pub last_start_ms: Option<i64>,
    /// When the last good answer came back.
    pub last_ok_ms: Option<i64>,
    /// Text of the last error; cleared by a good answer.
    pub last_error: Option<String>,
    /// When the next fetch is due; `None` means at once.
    pub next_due_ms: Option<i64>,
    /// Errors in a row.
    pub failures: usize,
}

/// Wait before the next try after `failures` errors in a row, ms.
pub fn backoff_ms(failures: usize) -> i64 {
    BACKOFF_MS[failures.saturating_sub(1).min(BACKOFF_MS.len() - 1)]
}

impl JobStatus {
    fn due(&self, now_ms: i64) -> bool {
        self.in_flight_since_ms.is_none() && self.next_due_ms.is_none_or(|t| now_ms >= t)
    }

    fn started(&mut self, now_ms: i64) {
        self.in_flight_since_ms = Some(now_ms);
        self.last_start_ms = Some(now_ms);
    }

    fn succeeded(&mut self, now_ms: i64, every_ms: i64) {
        let start = self.in_flight_since_ms.take().unwrap_or(now_ms);
        self.last_ok_ms = Some(now_ms);
        self.last_error = None;
        self.failures = 0;
        self.next_due_ms = Some(start.saturating_add(every_ms));
    }

    /// Waits the backoff, or `min_wait_ms` when that is longer.
    fn failed(&mut self, now_ms: i64, error: String, min_wait_ms: i64) {
        self.in_flight_since_ms = None;
        self.last_error = Some(error);
        self.failures += 1;
        let wait = backoff_ms(self.failures).max(min_wait_ms);
        self.next_due_ms = Some(now_ms.saturating_add(wait));
    }

    /// An error backoff that has not run out yet.
    fn backing_off(&self, now_ms: i64) -> bool {
        self.failures > 0 && self.next_due_ms.is_some_and(|t| now_ms < t)
    }
}

/// Exposure of the last chain, with its exchange time as "now".
#[derive(Clone, Debug, Default)]
pub struct ChainData {
    pub strikes: Vec<StrikeRow>,
    pub totals: Totals,
    /// Price where net GEX changes sign, USD: the zero crossing of the net
    /// GEX profile (spot moved from -30% to +30%) nearest to spot.
    pub flip: Option<f64>,
    /// Spot, USD per coin.
    pub spot: f64,
    /// Exchange time of the snapshot, ms.
    pub time_ms: i64,
    /// Option lines in the snapshot (open interest above zero).
    pub options: usize,
    /// Lines the parser dropped.
    pub chain_skipped: usize,
}

/// Taker flow of the trades held since the UTC day start.
#[derive(Clone, Debug, Default)]
pub struct FlowData {
    /// Running net premium in 5 minute buckets since the day start.
    pub drift: Vec<DriftPoint>,
    /// Net premium of all trades used (the last drift point).
    pub net: NetPremium,
    /// Where the drift line starts: the day start when the day is loaded in
    /// full, else the oldest trade held, ms.
    pub from_ms: i64,
    /// Trades held since the day start, blocks included.
    pub trades: usize,
    /// Block trades among them.
    pub block_trades: usize,
    /// True when the last answer said trades may be missing.
    pub partial: bool,
    /// Set when a later Bybit answer did not reach back to the trades held:
    /// trades before this time may be missing, so the line and the totals
    /// start here, ms.
    pub gap_before_ms: Option<i64>,
    /// Newest trade counted in the drift, ms.
    pub newest_ms: Option<i64>,
    /// True when the line starts at the UTC day start with nothing missing.
    pub full_day: bool,
}

/// Everything the page draws, recomputed only when an input changed.
#[derive(Clone, Debug, Default)]
pub struct OptionsData {
    pub chain: Option<ChainData>,
    /// `None` until the first trades answer of this coin and venue.
    pub flow: Option<FlowData>,
}

enum Answer {
    Chain {
        generation: u64,
        result: Result<Chain, String>,
    },
    Trades {
        generation: u64,
        result: Result<TradesAnswer, String>,
    },
}

/// The UTC day the trades are counted from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Day {
    start_ms: i64,
    /// False while it came from the local clock (no exchange time yet).
    from_exchange: bool,
}

/// What a trades request asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TradesAsk {
    since_ms: i64,
    end_ms: i64,
    max_pages: usize,
}

pub struct OptionsLink {
    source: Arc<dyn Source>,
    runner: Box<dyn Runner>,
    venue: Venue,
    max_days: Option<f64>,
    include_blocks: bool,
    coin: Option<String>,
    bad_coin: bool,
    not_listed: bool,
    generation: u64,
    chain: Option<Chain>,
    book: TradeBook,
    trades_answered: bool,
    from_day_start: bool,
    partial: bool,
    /// Newest exchange time the trades pages reached, ms.
    reached_ms: Option<i64>,
    /// Trades before this time may be missing (a Bybit gap), ms.
    gap_end_ms: Option<i64>,
    /// No Bybit request before this local time, ms. Kept across coin and
    /// venue switches: the ban is on the IP.
    bybit_ban_until_ms: Option<i64>,
    day: Option<Day>,
    chain_job: JobStatus,
    trades_job: JobStatus,
    outstanding: [usize; 2],
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    inputs: u64,
    derived_at: u64,
    recomputes: u64,
    data: OptionsData,
}

const CHAIN: usize = 0;
const TRADES: usize = 1;

impl OptionsLink {
    /// A link that has fetched nothing. Starts no thread and no request.
    pub fn new(source: Arc<dyn Source>, runner: Box<dyn Runner>) -> Self {
        let (tx, rx) = channel();
        Self {
            source,
            runner,
            venue: Venue::Bybit,
            max_days: None,
            include_blocks: true,
            coin: None,
            bad_coin: false,
            not_listed: false,
            generation: 0,
            chain: None,
            book: TradeBook::new(),
            trades_answered: false,
            from_day_start: false,
            partial: false,
            reached_ms: None,
            gap_end_ms: None,
            bybit_ban_until_ms: None,
            day: None,
            chain_job: JobStatus::default(),
            trades_job: JobStatus::default(),
            outstanding: [0; 2],
            tx,
            rx,
            inputs: 0,
            derived_at: 0,
            recomputes: 0,
            data: OptionsData::default(),
        }
    }

    /// The app's link: the public endpoints, one thread per job.
    pub fn live() -> Self {
        Self::new(Arc::new(LiveSource), Box::new(ThreadRunner))
    }

    /// Call once per frame while the Options page is open, never otherwise.
    pub fn frame(&mut self, coin: &str, now_ms: i64) {
        self.frame_for(coin, now_ms, true);
    }

    /// Call once per frame while the chart shows the GEX levels and the
    /// Options page is closed. The same as `frame`, but it starts no trades
    /// job: the chart needs the chain only.
    pub fn frame_chain(&mut self, coin: &str, now_ms: i64) {
        self.frame_for(coin, now_ms, false);
    }

    /// One frame; `trades` false leaves the trades job alone.
    fn frame_for(&mut self, coin: &str, now_ms: i64, trades: bool) {
        self.drain(now_ms);
        if self.coin.as_deref() != Some(coin) {
            self.coin = Some(coin.to_string());
            self.reset();
            self.bad_coin = check_coin(coin).is_err();
            self.not_listed = self.bad_coin;
        }
        self.roll_day(now_ms);
        self.start_due(now_ms, trades);
        self.recompute_if_needed();
    }

    pub fn set_venue(&mut self, venue: Venue) {
        if venue != self.venue {
            self.venue = venue;
            self.reset();
            self.not_listed = self.bad_coin;
        }
    }

    /// Expiries within this many days of the snapshot; `None` = all.
    pub fn set_expiries(&mut self, max_days: Option<f64>) {
        if max_days != self.max_days {
            self.max_days = max_days;
            self.inputs += 1;
        }
    }

    pub fn set_blocks(&mut self, include: bool) {
        if include != self.include_blocks {
            self.include_blocks = include;
            self.inputs += 1;
        }
    }

    /// Makes both fetches due at once, except a job in flight, one that
    /// began less than 5 s ago, or one waiting out an error backoff. Nothing
    /// during a Bybit ban. True when anything was made due.
    pub fn refresh(&mut self, now_ms: i64) -> bool {
        if self.coin.is_none() || self.bad_coin || self.banned(now_ms) {
            return false;
        }
        let mut any = false;
        for job in [&mut self.chain_job, &mut self.trades_job] {
            let recent = job
                .last_start_ms
                .is_some_and(|t| now_ms.saturating_sub(t) < REFRESH_GUARD_MS);
            if job.in_flight_since_ms.is_none() && !recent && !job.backing_off(now_ms) {
                job.next_due_ms = None;
                any = true;
            }
        }
        any
    }

    pub fn data(&self) -> &OptionsData {
        &self.data
    }

    pub fn chain(&self) -> Option<&Chain> {
        self.chain.as_ref()
    }

    #[cfg(test)]
    pub fn coin(&self) -> Option<&str> {
        self.coin.as_deref()
    }

    pub fn venue(&self) -> Venue {
        self.venue
    }

    pub fn max_days(&self) -> Option<f64> {
        self.max_days
    }

    pub fn include_blocks(&self) -> bool {
        self.include_blocks
    }

    /// The coin name cannot be an option coin, or the exchange lists none.
    pub fn not_listed(&self) -> bool {
        self.not_listed
    }

    /// How many times the derived data was rebuilt.
    #[cfg(test)]
    pub fn recomputes(&self) -> u64 {
        self.recomputes
    }

    pub fn chain_status(&self) -> &JobStatus {
        &self.chain_job
    }

    pub fn trades_status(&self) -> &JobStatus {
        &self.trades_job
    }

    /// New coin or venue: forget everything and fetch at once. Jobs still
    /// running answer with the old generation and are dropped.
    fn reset(&mut self) {
        self.generation += 1;
        self.chain = None;
        self.book = TradeBook::new();
        self.trades_answered = false;
        self.from_day_start = false;
        self.partial = false;
        self.reached_ms = None;
        self.gap_end_ms = None;
        self.day = None;
        self.not_listed = false;
        self.chain_job = JobStatus::default();
        self.trades_job = JobStatus::default();
        self.data = OptionsData::default();
        self.inputs += 1;
    }

    fn drain(&mut self, now_ms: i64) {
        // Bounded: never more answers than jobs that can be running.
        let answers: Vec<Answer> = self.rx.try_iter().take(2 * MAX_OUTSTANDING).collect();
        for a in answers {
            match a {
                Answer::Chain { generation, result } => {
                    self.outstanding[CHAIN] = self.outstanding[CHAIN].saturating_sub(1);
                    if generation == self.generation {
                        self.apply_chain(result, now_ms);
                    }
                }
                Answer::Trades { generation, result } => {
                    self.outstanding[TRADES] = self.outstanding[TRADES].saturating_sub(1);
                    if generation == self.generation {
                        self.apply_trades(result, now_ms);
                    }
                }
            }
        }
    }

    fn apply_chain(&mut self, result: Result<Chain, String>, now_ms: i64) {
        match result {
            Ok(chain) if !chain.rows.is_empty() => {
                self.chain = Some(chain);
                self.not_listed = false;
            }
            Ok(_) => self.mark_not_listed(),
            Err(e) if e == NOT_LISTED => self.mark_not_listed(),
            Err(e) => return self.job_failed(CHAIN, now_ms, e),
        }
        self.chain_job.succeeded(now_ms, CHAIN_EVERY_MS);
        self.inputs += 1;
    }

    /// Records an error of one job, with Bybit's 10 minute ban after a 403.
    fn job_failed(&mut self, kind: usize, now_ms: i64, error: String) {
        let min_wait = min_wait_ms(self.venue, &error);
        if min_wait > 0 {
            let until = now_ms.saturating_add(min_wait);
            self.bybit_ban_until_ms = self.bybit_ban_until_ms.max(Some(until));
        }
        let job = if kind == CHAIN {
            &mut self.chain_job
        } else {
            &mut self.trades_job
        };
        job.failed(now_ms, error, min_wait);
    }

    /// True while Bybit asked for a pause and Bybit is the source.
    fn banned(&self, now_ms: i64) -> bool {
        self.venue == Venue::Bybit && self.bybit_ban_until_ms.is_some_and(|t| now_ms < t)
    }

    fn mark_not_listed(&mut self) {
        self.chain = None;
        self.not_listed = true;
    }

    fn apply_trades(&mut self, result: Result<TradesAnswer, String>, now_ms: i64) {
        let answer = match result {
            Ok(answer) => answer,
            Err(e) => return self.job_failed(TRADES, now_ms, e),
        };
        self.trades_job.succeeded(now_ms, TRADES_EVERY_MS);
        let (page, first) = (answer.page, !self.trades_answered);
        self.reached_ms = self.reached_ms.max(answer.reached_ms);
        let gap = if first { None } else { self.gap_end(&page) };
        self.gap_end_ms = self.gap_end_ms.max(gap);
        let added = self.book.insert(page.trades);
        if first {
            self.trades_answered = true;
            self.from_day_start = !page.partial;
        }
        if first || added > 0 || gap.is_some() || page.partial != self.partial {
            self.partial = page.partial;
            self.inputs += 1;
        }
    }

    /// Where the gap ends that a later partial answer leaves: Bybit sends
    /// only its latest 1,000 trades, so a full list that does not reach back
    /// to the request start misses the trades in between. Deribit pages
    /// forward from the start, so a partial answer there is unfinished, not a
    /// gap. Without a usable trade the gap runs to the chain's time.
    fn gap_end(&self, page: &TradePage) -> Option<i64> {
        if self.venue != Venue::Bybit || !page.partial {
            return None;
        }
        let oldest = page.trades.iter().map(|t| t.time_ms).min();
        oldest.or_else(|| self.chain.as_ref().map(|c| c.time_ms))
    }

    /// Newest exchange time known: the chain snapshot or the newest trade.
    fn exchange_now(&self) -> Option<i64> {
        let chain = self.chain.as_ref().map(|c| c.time_ms);
        chain.max(self.book.newest_ms())
    }

    /// Sets the UTC day from the newest exchange time (the local clock until
    /// one is known). A later day prunes the book before its start.
    fn roll_day(&mut self, now_ms: i64) {
        let known = self.exchange_now();
        let today = Day {
            start_ms: utc_day_start(known.unwrap_or(now_ms)),
            from_exchange: known.is_some(),
        };
        let Some(day) = self.day else {
            self.day = Some(today);
            return;
        };
        if today.start_ms > day.start_ms {
            let before = self.book.len();
            self.book.prune_before(today.start_ms);
            let carried = self.book.len() < before;
            self.from_day_start = carried && self.covered_after_roll();
            self.day = Some(today);
            self.inputs += 1;
        } else if today.start_ms < day.start_ms && !day.from_exchange && today.from_exchange {
            // The local clock was ahead of the exchange: follow the exchange.
            self.day = Some(today);
            self.inputs += 1;
        }
    }

    /// After a roll the new day is covered from its start when the book
    /// reached into the old day and the trades since then came in without a gap.
    fn covered_after_roll(&self) -> bool {
        !self.partial && !self.book.truncated()
    }

    fn day_start(&self, now_ms: i64) -> i64 {
        self.day
            .map_or_else(|| utc_day_start(now_ms), |d| d.start_ms)
    }

    fn trades_ask(&self, now_ms: i64) -> TradesAsk {
        let day_start = self.day_start(now_ms);
        let end_ms = now_ms.saturating_add(END_SLACK_MS);
        if !self.trades_answered {
            return TradesAsk {
                since_ms: day_start,
                end_ms,
                max_pages: FIRST_PAGES,
            };
        }
        // Deribit pages every USDC coin together: start where the pages
        // reached, not at this coin's newest trade, or a coin that trades
        // rarely re-reads the same pages for ever.
        let newest = self.book.newest_ms().max(self.reached_ms);
        TradesAsk {
            since_ms: newest.map_or(day_start, |t| t.max(day_start)),
            end_ms,
            max_pages: NEXT_PAGES,
        }
    }

    /// Starts the chain when due, and the trades when due and `trades`.
    fn start_due(&mut self, now_ms: i64, trades: bool) {
        let Some(coin) = self.coin.clone().filter(|_| !self.bad_coin) else {
            return;
        };
        if self.banned(now_ms) {
            return;
        }
        if self.chain_job.due(now_ms) && self.outstanding[CHAIN] < MAX_OUTSTANDING {
            self.start_chain(&coin, now_ms);
        }
        // No trades for a coin the exchange lists no options for.
        let listed = !self.not_listed;
        if trades
            && listed
            && self.trades_job.due(now_ms)
            && self.outstanding[TRADES] < MAX_OUTSTANDING
        {
            self.start_trades(&coin, now_ms);
        }
    }

    fn start_chain(&mut self, coin: &str, now_ms: i64) {
        let (source, tx, generation) = (self.source.clone(), self.tx.clone(), self.generation);
        let (venue, coin) = (self.venue, coin.to_string());
        let job: Job = Box::new(move || {
            let result = guarded(|| source.chain(venue, &coin));
            // A closed receiver means the app is shutting down: nobody waits.
            tx.send(Answer::Chain { generation, result }).ok();
        });
        self.chain_job.started(now_ms);
        self.outstanding[CHAIN] += 1;
        if let Err(e) = self.runner.run(job) {
            self.outstanding[CHAIN] -= 1;
            self.job_failed(CHAIN, now_ms, e);
        }
    }

    fn start_trades(&mut self, coin: &str, now_ms: i64) {
        let (source, tx, generation) = (self.source.clone(), self.tx.clone(), self.generation);
        let (venue, coin) = (self.venue, coin.to_string());
        let ask = self.trades_ask(now_ms);
        let job: Job = Box::new(move || {
            let result =
                guarded(|| source.trades(venue, &coin, ask.since_ms, ask.end_ms, ask.max_pages));
            // A closed receiver means the app is shutting down: nobody waits.
            tx.send(Answer::Trades { generation, result }).ok();
        });
        self.trades_job.started(now_ms);
        self.outstanding[TRADES] += 1;
        if let Err(e) = self.runner.run(job) {
            self.outstanding[TRADES] -= 1;
            self.job_failed(TRADES, now_ms, e);
        }
    }

    fn recompute_if_needed(&mut self) {
        if self.inputs == self.derived_at {
            return;
        }
        self.derived_at = self.inputs;
        self.recomputes += 1;
        let chain = self.chain.as_ref().map(|c| chain_data(c, self.max_days));
        let flow = self.trades_answered.then(|| self.flow_data());
        self.data = OptionsData { chain, flow };
    }

    fn flow_data(&self) -> FlowData {
        let day_start = self.day.map_or(0, |d| d.start_ms);
        // After a gap only the trades since its end are counted.
        let gap = self.gap_end_ms.filter(|&g| g > day_start);
        let start = gap.unwrap_or(day_start);
        let points = drift(&self.book, start, BUCKET_MS, self.include_blocks);
        let held: Vec<_> = self.book.trades().filter(|t| t.time_ms >= start).collect();
        let blocks = held.iter().filter(|t| t.block).count();
        let counted = held.iter().filter(|t| self.include_blocks || !t.block);
        let newest_ms = counted.map(|t| t.time_ms).max();
        let used = if self.include_blocks {
            held.len()
        } else {
            held.len() - blocks
        };
        let net = points
            .last()
            .map_or_else(NetPremium::default, |p| NetPremium {
                call_net_usd: p.call_net_usd,
                put_net_usd: p.put_net_usd,
                call_net_coins: p.call_net_coins,
                put_net_coins: p.put_net_coins,
                trades_used: used,
            });
        let full = self.from_day_start && !self.book.truncated() && gap.is_none();
        let oldest_ms = held.first().map(|t| t.time_ms);
        FlowData {
            drift: points,
            net,
            from_ms: if full {
                day_start
            } else {
                oldest_ms.unwrap_or(start)
            },
            trades: held.len(),
            block_trades: blocks,
            partial: self.partial,
            gap_before_ms: gap,
            newest_ms,
            full_day: full,
        }
    }
}

/// Runs a fetch; a panic inside it becomes an error answer, so the job is
/// never left in flight for good.
fn guarded<T>(fetch: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(fetch))
        .unwrap_or_else(|_| Err("the fetch stopped unexpectedly".to_string()))
}

/// Exposure of a chain with its own exchange time as "now".
pub fn chain_data(chain: &Chain, max_days: Option<f64>) -> ChainData {
    let now = chain.time_ms;
    let profile = gex_profile(chain, now, max_days);
    ChainData {
        strikes: by_strike(chain, now, max_days),
        totals: totals(chain, now, max_days),
        flip: flip_level(&profile, chain.spot),
        spot: chain.spot,
        time_ms: chain.time_ms,
        options: chain.rows.len(),
        chain_skipped: chain.skipped,
    }
}

#[cfg(test)]
#[path = "options_link_tests.rs"]
pub(crate) mod tests;
