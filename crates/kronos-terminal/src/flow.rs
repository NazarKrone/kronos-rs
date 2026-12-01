// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Taker buy / sell volume recorded from the live trade stream.
//!
//! The exchange offers no history of trades, so the split can only be recorded
//! while the app runs. A minute is stored only when the trades stream was
//! subscribed, connected and alive for all of it. Everything else stays "no
//! data" and is never estimated.
//!
//! Two clocks, never mixed:
//! - Exchange time (the `time` of a trade or a bbo message) says when something
//!   happened. Minutes are bucketed and closed by exchange time only.
//! - Receive time (`recv_ms`, stamped on the socket thread when a frame is
//!   read) says whether the stream was alive. Only differences between receive
//!   times, or between a receive time and the UI thread's `now`, are used.
//!   A local time is never compared with an exchange time.
//!
//! The recorder is pure: it has no clock and is driven by one method per event.
//!
//! Where coverage starts: a subscription's first message (the trades backlog
//! and the first bbo after subscribing) is a snapshot. Its exchange time says
//! when its content happened, which can be well before the live stream began
//! (the backlog was 11 s old in the capture), so trades in between were seen
//! by neither. Such a message only proves the socket alive. Coverage starts at
//! the first live message after the trades backlog: trades and quotes that the
//! exchange produced after the subscription took effect. Quotes qualify only
//! when the bbo subscription is younger than the trades subscription. That
//! holds after the connection's first trades ack, because the bbo subscribe is
//! written after the trades one. A repeated trades ack renews the trades
//! subscription alone, so after it a quote can predate the new subscription
//! and only a live trades frame may start coverage again.
//!
//! Every start, the first one and each restart after a break, counts from the
//! minute after the newest exchange time this connection has heard, not only
//! after the starting message's own time. Trades heard and then dropped (the
//! backlog, a pending minute a break threw away, an unreadable frame) are all
//! at or before that time, so no minute that held them is ever stored.
//!
//! The footprint (volume per price level, `flow_footprint`) is filled from the
//! same pending minutes: a minute's price rows live beside its totals, close
//! with them, are dropped with them on a break and are amended with them by a
//! late trade. A minute closed before the coin's price step is known (no trade
//! recorded yet) is stored without being covered by the footprint.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use kronos_core::Bar;

use crate::flow_footprint::{Footprint, FpCell, PriceRows, PriceStep, same_volume};
use crate::flow_store::Store;
pub use crate::flow_store::{MINUTE_MS, Minute, floor_minute};

/// A minute is closed once exchange time is this far past its end, so trades
/// stamped just before the minute ended still land in it.
pub const GRACE_MS: i64 = 2_000;
/// No message of any kind for this long (receive time): the stream is not
/// proven alive. The feed pings every 30 s, so a live socket never goes this
/// quiet.
pub const SILENCE_MS: i64 = 40_000;
/// An exchange time this far ahead of the watermark is not believed.
pub const MAX_AHEAD_MS: i64 = 10 * MINUTE_MS;
/// An exchange time this far behind the watermark is not believed either: a
/// live stream does not deliver anything ten minutes late. It also ends a
/// coverage whose starting input carried a bogus far-future time, which would
/// otherwise hold the watermark where no honest input can move it.
pub const MAX_BEHIND_MS: i64 = 10 * MINUTE_MS;
/// How much faster than receive time the exchange watermark may move in one
/// step. Exchange time and receive time advance together while the stream is
/// alive; they differ only by the delivery delay, which can shrink by at most
/// its own size. The trades backlog sent after subscribing was 11 s old in the
/// capture, and a delay above 75 s ends the socket (no frame for 75 s), so
/// 90 s covers every honest catch-up. A larger jump means the exchange stamps
/// jumped, or frames were held back while receive time stood still: the minutes
/// in between could have had trades this program never saw, so they are not
/// closed as zeros.
pub const JUMP_SLACK_MS: i64 = 90_000;
/// No trade and no quote (receive time) for this long while coverage is
/// active: coverage breaks, even when pongs keep the socket alive. Pongs prove
/// the socket, not the trades subscription, so they may carry minutes across
/// a quiet stretch only this long. A quiet market with pongs alone must still
/// close its minutes after about three minutes (12:01:59 to 12:05:03 in the
/// spec), so the limit sits above that; past four minutes without a single
/// trade or quote on a coin subscribed to both, a dead subscription is more
/// likely than a market that quiet, and the minutes would be closed as zeros
/// although their trades could have been missed.
pub const WITNESS_GAP_MS: i64 = 4 * MINUTE_MS;

/// One trade of a trades frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TradeIn {
    /// Exchange time.
    pub time_ms: i64,
    pub sz: f64,
    /// The buyer was the taker.
    pub buy: bool,
    pub px: f64,
}

impl TradeIn {
    fn readable(&self) -> bool {
        self.sz.is_finite() && self.sz >= 0.0 && self.px.is_finite() && self.px > 0.0
    }
}

/// Trades of one minute not closed yet, or late trades of a closed one.
#[derive(Clone, Debug, Default, PartialEq)]
struct Pend {
    buy: f64,
    sell: f64,
    /// By price key; empty while the footprint is not recording.
    rows: PriceRows,
}

impl Pend {
    /// Adds one trade. The totals add exactly as they did before the footprint.
    fn add(&mut self, buy: f64, sell: f64, key: Option<i64>) {
        (self.buy, self.sell) = (self.buy + buy, self.sell + sell);
        if let Some(k) = key {
            let slot = self.rows.entry(k).or_insert((0.0, 0.0));
            *slot = (slot.0 + buy, slot.1 + sell);
        }
    }
}

/// The running numbers of a candle that is still forming. Always partial.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Partial {
    pub buy: f64,
    pub sell: f64,
    /// Closed minutes inside the candle so far.
    pub covered_minutes: usize,
    pub total_minutes: usize,
}

/// What the UI shows about the recording.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlowStatus {
    pub minutes: usize,
    pub first_minute_ms: Option<i64>,
    /// First minute (exchange time) of the current coverage; None while not recording.
    pub recording_since_ms: Option<i64>,
    /// Candles whose split was thrown away because it did not match their volume.
    pub rejected: usize,
    /// Trades that arrived after their minute was closed and were added to it.
    pub late_trades: usize,
    /// Minutes the footprint covers.
    pub footprint_minutes: usize,
}

/// An unbroken stretch in which the trades stream is proven alive.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cover {
    /// First minute that counts (exchange time).
    first_minute: i64,
    /// First minute not closed yet.
    next_minute: i64,
    /// Largest exchange time seen in this coverage.
    xnow: i64,
    /// Receive time of the input that last moved `xnow`.
    xnow_recv: i64,
    /// Receive time of the latest trade or quote this coverage accepted.
    witness_recv: i64,
}

impl Cover {
    /// Coverage started by an input with exchange time `x0`, on a connection
    /// that has heard exchange times up to `heard`.
    fn starting_at(recv_ms: i64, x0: i64, heard: i64) -> Self {
        let top = x0.max(heard);
        let first = floor_minute(top) + MINUTE_MS;
        Self {
            first_minute: first,
            next_minute: first,
            xnow: top,
            xnow_recv: recv_ms,
            witness_recv: recv_ms,
        }
    }

    /// An input whose exchange times run from `lo` to `hi` and cannot be
    /// believed (R3: the jump rule on the newest time, the far-behind rule on
    /// every time), or one that came after too long a stretch without any
    /// trade or quote.
    fn anomalous(&self, recv_ms: i64, lo: i64, hi: i64) -> bool {
        let jump = hi - self.xnow;
        let waited = (recv_ms - self.xnow_recv).max(0);
        jump > MAX_AHEAD_MS
            || jump > waited + JUMP_SLACK_MS
            || self.xnow - lo > MAX_BEHIND_MS
            || !self.witnessed_within(recv_ms)
    }

    /// The latest trade or quote came less than `WITNESS_GAP_MS` before `local_ms`.
    fn witnessed_within(&self, local_ms: i64) -> bool {
        local_ms - self.witness_recv < WITNESS_GAP_MS
    }
}

/// What the current connection has shown so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Link {
    /// A `connected` came and no `disconnected` since.
    up: bool,
    /// The trades subscription of this coin was acknowledged on this connection.
    acked: bool,
    /// The first trades frame after the ack (the backlog snapshot) has passed.
    trades_live: bool,
    /// The first bbo after the ack (a snapshot) has passed.
    bbo_live: bool,
    /// The trades subscription was acknowledged again on this connection. The
    /// bbo subscription is then older than the trades one, so no quote may
    /// start coverage until the next connection.
    bbo_older: bool,
    /// Newest exchange time heard on this connection (trades of every kind,
    /// quotes), whatever happened to the input. A value more than
    /// `MAX_AHEAD_MS` past everything believed so far does not count.
    heard_x: Option<i64>,
}

impl Link {
    /// Coverage may start: subscribed, acknowledged, and the trades backlog is
    /// behind us, so the next exchange time comes from the live stream.
    fn armed(&self) -> bool {
        self.up && self.acked && self.trades_live
    }
}

/// The next `Recorder::id`.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub struct Recorder {
    /// Different for every recorder this program makes.
    id: u64,
    store: Store,
    fp: Footprint,
    link: Link,
    /// Receive time of the latest input on this connection.
    last_recv_ms: Option<i64>,
    cover: Option<Cover>,
    /// Trades of minutes not closed yet, by minute.
    pending: BTreeMap<i64, Pend>,
    late_trades: usize,
    notes: Vec<String>,
}

impl Recorder {
    /// A recorder with no file.
    #[cfg(test)]
    pub fn new(coin: &str) -> Self {
        Self::with_parts(Store::new(coin), Footprint::new(coin))
    }

    /// A recorder over these two stores. The footprint must only cover
    /// minutes the store holds with the same sums; `open` makes sure of that.
    pub(crate) fn with_parts(store: Store, fp: Footprint) -> Self {
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            store,
            fp,
            link: Link::default(),
            last_recv_ms: None,
            cover: None,
            pending: BTreeMap::new(),
            late_trades: 0,
            notes: Vec::new(),
        }
    }

    /// Loads `flow-<coin>.csv` and `footprint-<coin>.csv` from `dir` (missing
    /// files are fine) and keeps recording into them. A footprint minute that
    /// does not match the stored minute (one file saved and the other not
    /// before the program stopped) is left out.
    pub fn open(coin: &str, dir: Option<&Path>) -> Self {
        let mut r = Self::with_parts(Store::open(coin, dir), Footprint::open(coin, dir));
        r.leave_out_mismatches();
        r
    }

    fn leave_out_mismatches(&mut self) {
        let bad: Vec<i64> = self
            .fp
            .covered()
            .iter()
            .copied()
            .filter(|t| !self.fp_matches(*t))
            .collect();
        // `covered` is sorted, so `bad` is too.
        self.fp.uncover_all(&bad);
        if !bad.is_empty() {
            self.notes.push(format!(
                "Footprint for {}: left out {} minutes that did not match the stored minutes.",
                self.coin(),
                bad.len()
            ));
        }
    }

    /// The footprint's rows of a minute sum to the stored minute.
    fn fp_matches(&self, minute_ms: i64) -> bool {
        let Some(m) = self.store.get(minute_ms) else {
            return false;
        };
        let (buy, sell) = self.fp.minute_sum(minute_ms);
        same_volume(buy, m.buy) && same_volume(sell, m.sell)
    }

    pub fn coin(&self) -> &str {
        self.store.coin()
    }

    /// Messages for the log. Empties the list.
    pub fn take_notes(&mut self) -> Vec<String> {
        let mut out = self.store.take_notes();
        out.extend(self.fp.take_notes());
        out.append(&mut self.notes);
        out
    }

    /// Tells this recorder apart from every other one (another coin, or the
    /// same coin opened again), whose versions count from zero too.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Grows each time a minute or its footprint is stored or changed.
    pub fn version(&self) -> u64 {
        self.store.version().wrapping_add(self.fp.version())
    }

    #[cfg(test)]
    pub fn store(&self) -> &Store {
        &self.store
    }

    #[cfg(test)]
    pub fn fp(&self) -> &Footprint {
        &self.fp
    }

    /// The price step of this coin's footprint, once known.
    pub fn fp_step(&self) -> Option<f64> {
        self.fp.step().map(|s| s.value())
    }

    pub fn status(&self) -> FlowStatus {
        FlowStatus {
            minutes: self.store.minutes().len(),
            first_minute_ms: self.store.minutes().first().map(|m| m.t_ms),
            recording_since_ms: self.cover.map(|c| c.first_minute),
            rejected: self.store.rejected(),
            late_trades: self.late_trades,
            footprint_minutes: self.fp.covered().len(),
        }
    }

    /// Socket up, subscribe frames written. Nothing counts until the trades ack.
    pub fn connected(&mut self, recv_ms: i64) {
        self.break_cover();
        self.link = Link {
            up: true,
            ..Link::default()
        };
        self.last_recv_ms = Some(recv_ms);
    }

    /// Socket error or close.
    pub fn disconnected(&mut self) {
        self.break_cover();
        self.link = Link::default();
        self.last_recv_ms = None;
    }

    /// The server confirmed the trades subscription of this coin. A new
    /// snapshot follows every ack, so a repeated ack starts over; what the
    /// connection has already heard stays heard. A repeated ack renews the
    /// trades subscription only, so quotes no longer start coverage.
    pub fn trades_ack(&mut self, recv_ms: i64) {
        self.heard(recv_ms);
        self.break_cover();
        self.link = Link {
            up: self.link.up,
            acked: self.link.up,
            bbo_older: self.link.acked || self.link.bbo_older,
            heard_x: self.link.heard_x,
            ..Link::default()
        };
    }

    /// A frame that proves the socket alive but carries no exchange time.
    pub fn alive(&mut self, recv_ms: i64) {
        self.heard(recv_ms);
    }

    /// A best bid / offer message: an exchange-time witness.
    pub fn bbo(&mut self, recv_ms: i64, time_ms: i64) {
        self.heard(recv_ms);
        // The first bbo after the ack may be a stale snapshot: it never starts
        // coverage, though active coverage may use it like any other quote.
        // After a repeated trades ack no quote starts coverage.
        let may_start = self.link.bbo_live;
        self.link.bbo_live |= self.link.acked && !self.link.bbo_older;
        if self.witness(recv_ms, time_ms, time_ms, may_start) {
            self.advance(recv_ms, time_ms);
        }
    }

    /// One trades frame, trades in arrival order. The trades are bucketed
    /// before exchange time moves, so a frame never closes its own minute early.
    pub fn trades(&mut self, recv_ms: i64, trades: &[TradeIn]) {
        self.heard(recv_ms);
        // The first frame after the ack is the backlog, even an empty one: it
        // never starts coverage, and coverage cannot be active before it has passed.
        let may_start = self.link.trades_live;
        self.link.trades_live |= self.link.acked;
        let Some(x0) = trades.iter().map(|t| t.time_ms).max() else {
            return;
        };
        let x_min = trades.iter().map(|t| t.time_ms).min().unwrap_or(x0);
        if trades.iter().any(|t| !t.readable()) {
            self.hear_x(x0);
            self.break_cover();
            return;
        }
        if self.witness(recv_ms, x_min, x0, may_start) {
            if !self.bucket(trades) {
                self.break_cover();
                return;
            }
            self.advance(recv_ms, x0);
        }
    }

    /// The UI thread, once per frame after the queue was drained. The socket
    /// stamps every frame, so only a socket that really went quiet breaks here;
    /// a UI stall does not.
    pub fn idle(&mut self, now_local_ms: i64) {
        let Some(c) = self.cover else { return };
        let silent = self
            .last_recv_ms
            .is_some_and(|last| !alive_gap(now_local_ms - last));
        if silent || !c.witnessed_within(now_local_ms) {
            self.break_cover();
        }
    }

    /// R2: a receive gap too long, negative or huge breaks coverage before the
    /// input that shows it is handled.
    fn heard(&mut self, recv_ms: i64) {
        if self.cover.is_some()
            && let Some(last) = self.last_recv_ms
            && !alive_gap(recv_ms - last)
        {
            self.break_cover();
        }
        self.last_recv_ms = Some(recv_ms);
    }

    /// An input with exchange times from `lo` to `x`. Starts coverage when
    /// armed and the input is live, not a snapshot (R1); breaks it on an
    /// anomaly (R3). True when the input may be used by active coverage.
    fn witness(&mut self, recv_ms: i64, lo: i64, x: i64, may_start: bool) -> bool {
        self.hear_x(x);
        match self.cover {
            None => {
                if may_start && self.link.armed() {
                    let heard = self.link.heard_x.unwrap_or(x);
                    self.cover = Some(Cover::starting_at(recv_ms, x, heard));
                }
                false
            }
            Some(c) if c.anomalous(recv_ms, lo, x) => {
                self.break_cover();
                false
            }
            Some(c) => {
                self.cover = Some(Cover {
                    witness_recv: recv_ms,
                    ..c
                });
                true
            }
        }
    }

    /// Raises the newest exchange time heard on this connection. A time more
    /// than `MAX_AHEAD_MS` past both that value and the active coverage's
    /// watermark is not believed and leaves it alone; it can still start a
    /// coverage, which then begins after it.
    fn hear_x(&mut self, x: i64) {
        let believed = match (self.link.heard_x, self.cover.map(|c| c.xnow)) {
            (Some(h), Some(w)) => Some(h.max(w)),
            (h, w) => h.or(w),
        };
        if believed.is_none_or(|b| x - b <= MAX_AHEAD_MS) {
            self.link.heard_x = Some(self.link.heard_x.map_or(x, |h| h.max(x)));
        }
    }

    /// R4: each trade to its open minute, or added to its closed minute,
    /// with its price row. False, with nothing changed, when a price cannot
    /// be keyed: the frame's volume per price would be incomplete.
    fn bucket(&mut self, trades: &[TradeIn]) -> bool {
        let Some(c) = self.cover else { return true };
        self.restep_if_far(trades, c);
        let Some((step, keys)) = self.price_keys(trades, c.first_minute) else {
            return false;
        };
        if let Some(s) = step {
            self.fp.adopt_step(s);
        }
        let mut late: BTreeMap<i64, (Pend, usize)> = BTreeMap::new();
        for (t, key) in trades.iter().zip(keys) {
            let minute = floor_minute(t.time_ms);
            if minute < c.first_minute {
                continue;
            }
            let (buy, sell) = if t.buy { (t.sz, 0.0) } else { (0.0, t.sz) };
            if minute >= c.next_minute {
                self.pending.entry(minute).or_default().add(buy, sell, key);
            } else {
                let slot = late.entry(minute).or_default();
                slot.0.add(buy, sell, key);
                slot.1 += 1;
            }
        }
        for (minute, (p, n)) in late {
            self.amend(minute, p, n);
        }
        true
    }

    /// The first trade that counts is priced more than tenfold away from
    /// what the footprint's step was chosen for: the footprint starts over
    /// with a step for that price. Every minute that may already hold rows of
    /// the old step (all pending minutes, and every minute up to the newest
    /// exchange time, this frame's included) is left uncovered, so a covered
    /// minute only ever holds keys of one step.
    fn restep_if_far(&mut self, trades: &[TradeIn], c: Cover) {
        let first = trades
            .iter()
            .find(|t| floor_minute(t.time_ms) >= c.first_minute);
        let (Some(old), Some(t)) = (self.fp.step().filter(|_| self.fp.recording()), first) else {
            return;
        };
        let Some(new) = PriceStep::for_price(t.px).filter(|_| old.far_from(t.px)) else {
            return;
        };
        let newest = trades.iter().map(|t| t.time_ms).fold(c.xnow, i64::max);
        let pending = self.pending.keys().next_back().copied();
        let last = pending.map_or(floor_minute(newest), |p| p.max(floor_minute(newest)));
        self.fp.restep(new, last + MINUTE_MS);
    }

    /// The price key of each trade that counts (None for the others), and
    /// the step to use: the footprint's, or one picked from the first trade
    /// that counts when the footprint has none yet. All None while the
    /// footprint cannot record. None when a price cannot be keyed.
    fn price_keys(
        &self,
        trades: &[TradeIn],
        first_minute: i64,
    ) -> Option<(Option<PriceStep>, Vec<Option<i64>>)> {
        let counts = |t: &TradeIn| floor_minute(t.time_ms) >= first_minute;
        let step = match (self.fp.blocked(), self.fp.step()) {
            (true, _) => None,
            (false, Some(s)) => Some(s),
            (false, None) => match trades.iter().find(|t| counts(t)) {
                Some(t) => Some(PriceStep::for_price(t.px)?),
                None => None,
            },
        };
        let keys = trades
            .iter()
            .map(|t| match step {
                Some(s) if counts(t) => s.key(t.px).map(Some),
                _ => Some(None),
            })
            .collect::<Option<Vec<_>>>()?;
        Some((step, keys))
    }

    /// Late trades of a closed minute: the minute and its price rows are
    /// changed in the same step and saved once.
    fn amend(&mut self, minute: i64, late: Pend, n: usize) {
        let Some(m) = self.store.get(minute) else {
            return;
        };
        self.store.put(Minute {
            t_ms: minute,
            buy: m.buy + late.buy,
            sell: m.sell + late.sell,
        });
        self.fp.amend(minute, &late.rows);
        self.late_trades += n;
    }

    /// R5: moves the exchange watermark and closes every minute it has passed,
    /// in order and without holes. A minute without trades is stored as zeros.
    fn advance(&mut self, recv_ms: i64, x: i64) {
        let Some(mut c) = self.cover else { return };
        if x > c.xnow {
            c.xnow = x;
            c.xnow_recv = recv_ms;
        }
        // Bounded: the watermark moves at most MAX_AHEAD_MS per step.
        let due = (c.xnow - GRACE_MS - MINUTE_MS - c.next_minute).div_euclid(MINUTE_MS) + 1;
        for _ in 0..due.max(0) {
            let p = self.pending.remove(&c.next_minute).unwrap_or_default();
            self.store.put(Minute {
                t_ms: c.next_minute,
                buy: p.buy,
                sell: p.sell,
            });
            self.fp.close(c.next_minute, p.rows);
            c.next_minute += MINUTE_MS;
        }
        self.cover = Some(c);
    }

    /// R6: every minute not closed yet is dropped with its price rows;
    /// closed minutes stay.
    fn break_cover(&mut self) {
        self.cover = None;
        self.pending.clear();
    }

    /// Recorded (buy, sell) of a candle, only when every one of its minutes is
    /// stored. The app reads it through `apply`.
    #[cfg(test)]
    pub fn candle_flow(&self, open_ms: i64, step_ms: i64) -> Option<(f64, f64)> {
        self.store.candle_flow(open_ms, step_ms)
    }

    /// R7: the candles with the split the store backs, and no split anywhere else.
    pub fn apply(&self, bars: &[Bar], step_ms: i64) -> Vec<Bar> {
        self.store.apply(bars, step_ms)
    }

    /// Bid x ask volume per price inside a candle, in rows of `row_step` (a
    /// whole multiple of the footprint step), highest price first, rows with
    /// no volume left out. Some only when the candle's split would be shown
    /// (every minute stored, the 2% check against its volume passes) and the
    /// footprint covers every minute; the cells then sum to that split.
    pub fn footprint(&self, bar: &Bar, step_ms: i64, row_step: f64) -> Option<Vec<FpCell>> {
        let (buy, sell) = self.store.checked_split(bar, step_ms)?;
        let minutes = usize::try_from(step_ms / MINUTE_MS).ok()?;
        let cells = self.fp.cells(bar.t_ms, minutes, row_step)?;
        let (b, s) = cells
            .iter()
            .fold((0.0, 0.0), |(b, s), c| (b + c.buy, s + c.sell));
        (same_volume(b, buy) && same_volume(s, sell)).then_some(cells)
    }

    /// R8: running numbers of a candle still forming. Some only while recording
    /// has been unbroken since before the candle opened.
    pub fn forming(&self, open_ms: i64, step_ms: i64) -> Option<Partial> {
        let c = self.cover?;
        let aligned = step_ms > 0 && step_ms % MINUTE_MS == 0 && open_ms % MINUTE_MS == 0;
        if !aligned || c.first_minute > open_ms {
            return None;
        }
        let end = open_ms + step_ms;
        let (buy, sell, n) = self.store.sum(open_ms, end.min(c.next_minute));
        let (pb, ps) = self
            .pending
            .range(open_ms..end)
            .fold((0.0, 0.0), |(b, s), (_, v)| (b + v.buy, s + v.sell));
        Some(Partial {
            buy: buy + pb,
            sell: sell + ps,
            covered_minutes: n,
            total_minutes: (step_ms / MINUTE_MS) as usize,
        })
    }

    /// Buy minus sell volume recorded so far in a candle still forming.
    pub fn forming_delta(&self, open_ms: i64, step_ms: i64) -> Option<f64> {
        self.forming(open_ms, step_ms).map(|p| p.buy - p.sell)
    }

    /// Writes the next batch of closed minutes and of their footprint;
    /// `now_ms` is the local clock, used only for the retry wait after a
    /// failed write. Returns log lines.
    pub fn flush_at(&mut self, now_ms: i64) -> Vec<String> {
        let minutes = self.store.flush_at(now_ms);
        minutes
            .into_iter()
            .chain(self.fp.flush_at(now_ms))
            .collect()
    }

    /// Writes everything closed, minutes and footprint, for a coin switch.
    /// Pending minutes are not closed and are never written.
    pub fn flush_all(&mut self, now_ms: i64) -> Vec<String> {
        let minutes = self.store.flush_all(now_ms);
        minutes
            .into_iter()
            .chain(self.fp.flush_all(now_ms))
            .collect()
    }
}

/// A gap between two receive times (or a receive time and `now`) that a live
/// stream can show. A negative gap means the local clock stepped back; a
/// forward step of the clock shows as a gap of `SILENCE_MS` or more, so the
/// ten-minute jump of R2 is caught by the same test.
fn alive_gap(gap_ms: i64) -> bool {
    (0..SILENCE_MS).contains(&gap_ms)
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "flow_start_tests.rs"]
mod start_tests;

#[cfg(test)]
#[path = "flow_model_tests.rs"]
mod model_tests;

#[cfg(test)]
#[path = "flow_fp_upkeep_tests.rs"]
mod fp_upkeep_tests;
