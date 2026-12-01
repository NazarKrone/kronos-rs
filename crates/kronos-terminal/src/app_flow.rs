// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Live feed and order flow wiring of the terminal. Each frame drains the feed,
//! hands every message to the recorder with its own receive stamp, and keeps
//! the loaded candles carrying the buy / sell split of the chosen source:
//! Binance futures history (the default) or the recorded split.

use std::path::Path;

use eframe::egui;
use kronos_core::{Bar, Op, Preset};

use super::Terminal;
use crate::data;
use crate::flow::{Recorder, TradeIn};
use crate::flow_history::{self, FlowFrom};
use crate::live::{self, LiveMsg, LiveTrade, Roll};

/// The recorder plus what has already been said about it in the log.
pub struct FlowLink {
    pub rec: Recorder,
    /// `Recorder::version` the candles were last filled for.
    applied_version: u64,
    said_start: bool,
    said_reject: bool,
}

impl FlowLink {
    /// Opens the recorder for `coin` with its file in `dir`; messages from
    /// loading go to `log`.
    pub fn open(coin: &str, dir: Option<&Path>, log: &mut Vec<String>) -> Self {
        let mut rec = Recorder::open(coin, dir);
        log.extend(rec.take_notes());
        Self {
            rec,
            applied_version: 0,
            said_start: false,
            said_reject: false,
        }
    }

    /// One UI frame of the recorder: every message of the feed for
    /// `feed_coin`, in order and with its own receive stamp, then the liveness
    /// check against the local `now_ms` (after the drain, so a UI stall breaks
    /// nothing), then one batch to disk. Log lines go to `log`. True when the
    /// store changed since the candles were last filled.
    pub fn frame(
        &mut self,
        feed_coin: &str,
        msgs: &[LiveMsg],
        now_ms: i64,
        log: &mut Vec<String>,
    ) -> bool {
        for m in msgs {
            feed(&mut self.rec, feed_coin, m);
        }
        self.rec.idle(now_ms);
        log.extend(self.rec.flush_at(now_ms));
        let status = self.rec.status();
        if status.recording_since_ms.is_some() && !self.said_start {
            self.said_start = true;
            log.push(format!(
                "Recording taker buy and sell volume for {}. {} minutes already stored.",
                self.rec.coin(),
                status.minutes
            ));
        }
        self.rec.version() != self.applied_version
    }

    /// A coin switch: one real save attempt for the old coin's closed minutes
    /// and their footprint, then the new coin's own recorder. The old coin's
    /// pending minutes are dropped.
    pub fn reopen(&mut self, coin: &str, dir: Option<&Path>, now_ms: i64, log: &mut Vec<String>) {
        log.extend(self.rec.flush_all(now_ms));
        *self = Self::open(coin, dir, log);
    }
}

/// True when the strategy reads order flow (a Taker delta or Buy ratio card).
pub(super) fn uses_order_flow(p: &Preset) -> bool {
    p.graph
        .nodes
        .iter()
        .any(|n| matches!(n.op, Op::Cvd { .. } | Op::BuyRatio { .. }))
}

/// May a signal on `bar` be acted on? A strategy that reads order flow acts
/// only on a candle whose split was observed in full; otherwise its inputs are
/// missing values and the signal says nothing about the market. The candle's
/// last minute is stored only after the grace, so right at the close this is
/// false and the store change that follows evaluates again.
pub(super) fn signal_bar_observed(uses_flow: bool, bar: &Bar) -> bool {
    !uses_flow || (bar.buy_volume.is_some() && bar.sell_volume.is_some())
}

/// The last closed candle and whether auto mode may act on it: its signal
/// fired and, for a strategy that reads order flow, its split was observed.
/// `uses_flow` is read only when the signal fired.
pub(super) fn auto_signal(
    signal: &[bool],
    bars: &[Bar],
    uses_flow: impl FnOnce() -> bool,
) -> Option<(usize, bool)> {
    let i = signal.len().checked_sub(1)?;
    let bar = bars.get(i)?;
    Some((i, signal[i] && signal_bar_observed(uses_flow(), bar)))
}

/// Longest time after a candle closed that a strategy reading order flow
/// may still act on it. Its split can arrive well after the close, and a
/// paper fill at the next candle's open price that late would be made up.
pub(super) const MAX_LATE_SIGNAL_MS: i64 = 30_000;

/// The log line when a signal on a candle that closed at `close_ms` comes
/// too late to act on at `now_ms`; `None` when it is in time. Only a
/// strategy that reads order flow waits for data after the close.
pub(super) fn late_signal(uses_flow: bool, close_ms: i64, now_ms: i64) -> Option<String> {
    let late_s = (now_ms - close_ms) / 1_000;
    (uses_flow && now_ms - close_ms > MAX_LATE_SIGNAL_MS).then(|| {
        format!(
            "Auto mode skipped a signal. Its order flow came {late_s} s after the candle closed, too late to act on."
        )
    })
}

/// Counts `recompute` calls on this thread, for tests.
#[cfg(test)]
pub(crate) mod recomputes {
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn add() {
        COUNT.with(|c| c.set(c.get() + 1));
    }

    pub(crate) fn count() -> usize {
        COUNT.with(Cell::get)
    }
}

/// One thing to do after the feed was drained, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Put the stored split on the candles (before any evaluation).
    Apply,
    /// Candles were skipped: fetch the history again; nothing else this frame.
    Reload,
    /// `recompute` then `auto_trade`.
    Evaluate,
    /// Record how long the close took to evaluate.
    TimeClose,
}

/// The steps after a drain. A closed candle always evaluates; a store change
/// evaluates only for a strategy that reads order flow, so a strategy without
/// it does no extra work. `uses_flow` is read only when the store changed.
pub(super) fn after_drain_steps(
    closed: bool,
    gap: bool,
    changed: bool,
    uses_flow: impl FnOnce() -> bool,
) -> Vec<Step> {
    let apply = (changed || closed).then_some(Step::Apply);
    if gap {
        return apply.into_iter().chain([Step::Reload]).collect();
    }
    let rest: &[Step] = if closed {
        &[Step::Evaluate, Step::TimeClose]
    } else if changed && uses_flow() {
        &[Step::Evaluate]
    } else {
        &[]
    };
    apply.into_iter().chain(rest.iter().copied()).collect()
}

fn trade_in(t: &LiveTrade) -> TradeIn {
    TradeIn {
        time_ms: t.time_ms,
        sz: t.sz,
        buy: t.buy,
        px: t.px,
    }
}

/// Hands one message of a feed for `feed_coin` to the recorder, with the
/// message's own receive stamp. A feed for another coin never reaches it.
pub(super) fn feed(rec: &mut Recorder, feed_coin: &str, m: &LiveMsg) {
    if feed_coin != rec.coin() {
        return;
    }
    match m {
        LiveMsg::Connected { recv_ms } => rec.connected(*recv_ms),
        LiveMsg::TradesAck { recv_ms } => rec.trades_ack(*recv_ms),
        LiveMsg::Alive { recv_ms } | LiveMsg::Candle { recv_ms, .. } => rec.alive(*recv_ms),
        LiveMsg::Trades {
            recv_ms, trades, ..
        } => {
            let list: Vec<TradeIn> = trades.iter().map(trade_in).collect();
            rec.trades(*recv_ms, &list);
        }
        LiveMsg::Bbo {
            recv_ms, time_ms, ..
        } => rec.bbo(*recv_ms, *time_ms),
        LiveMsg::Disconnected(_) => rec.disconnected(),
    }
}

fn without_split(b: Bar) -> Bar {
    Bar {
        buy_volume: None,
        sell_volume: None,
        ..b
    }
}

impl Terminal {
    /// The market changed: the old feed is gone, and a new coin gets its own recorder.
    pub(super) fn flow_market_changed(&mut self) {
        self.flow.rec.disconnected();
        if self.flow.rec.coin() != self.coin {
            let dir = data::cache_dir();
            self.flow
                .reopen(&self.coin, dir.as_deref(), data::now_ms(), &mut self.log);
        }
    }

    /// Puts the split of the chosen source on the loaded candles and takes
    /// it off every candle that source does not back, so no candle keeps a
    /// split of the other one. The forming candle gets none. Call after any
    /// change to the candles and before `recompute`.
    pub(crate) fn flow_apply(&mut self) {
        // An interval this app does not know has no known candle length: no
        // candle gets a split rather than one for the wrong span.
        let step = data::interval_ms(&self.interval).unwrap_or(0);
        if let Some(snap) = self.snap.as_mut() {
            snap.bars = match self.history.from {
                FlowFrom::Binance => self.history.apply(&self.coin, &self.interval, &snap.bars),
                FlowFrom::Recorded => self.flow.rec.apply(&snap.bars, step),
            };
            snap.forming = snap.forming.map(without_split);
        }
        self.history.mark_applied();
        self.flow.applied_version = self.flow.rec.version();
        self.flow_say_rejects();
    }

    /// One UI frame of the Binance history, with Binance chosen and candles
    /// loaded: the link gets the coin, the interval and the open times of
    /// the closed candles. New history runs the path of a recorder change.
    pub(super) fn history_frame(&mut self, ctx: &egui::Context) {
        self.history_frame_at(ctx, data::now_ms());
    }

    /// `history_frame` at the local time `now_ms`. A market the link cannot
    /// serve gets no open times, so nothing is asked for it.
    pub(crate) fn history_frame_at(&mut self, ctx: &egui::Context, now_ms: i64) {
        if self.history.from != FlowFrom::Binance {
            return;
        }
        let Some(snap) = self.snap.as_ref() else {
            return;
        };
        let served = flow_history::served(&self.coin, &self.interval);
        let opens = if served {
            flow_history::opens(&snap.bars)
        } else {
            Vec::new()
        };
        self.history
            .link
            .frame(&self.coin, &self.interval, &opens, now_ms);
        if self.history.changed() {
            self.history_changed(ctx);
        }
        let status = self.history.link.status();
        if flow_history::wants_repaint(&self.coin, &self.interval, &status) {
            let wait = std::time::Duration::from_millis(flow_history::REPAINT_MS);
            ctx.request_repaint_after(wait);
        }
    }

    /// The link's candles changed. When that moves no split on the loaded
    /// candles (a switch that only dropped the old market's candles), the
    /// candles and the evaluation already match it: nothing runs again.
    fn history_changed(&mut self, ctx: &egui::Context) {
        let moved = self
            .snap
            .as_ref()
            .is_some_and(|s| self.history.apply(&self.coin, &self.interval, &s.bars) != s.bars);
        if moved {
            self.after_drain(ctx, None, false, true);
        } else {
            self.history.mark_applied();
        }
    }

    /// Chooses where the split comes from. The candles change at once and a
    /// strategy that reads order flow is evaluated again.
    pub(crate) fn set_flow_from(&mut self, ctx: &egui::Context, from: FlowFrom) {
        if self.history.from == from {
            return;
        }
        self.history.from = from;
        self.after_drain(ctx, None, false, true);
    }

    /// Starts the WebSocket feed for the current market, once per coin and interval.
    pub(super) fn ensure_live(&mut self, ctx: &egui::Context) {
        let same = self
            .live
            .as_ref()
            .is_some_and(|l| l.coin == self.coin && l.interval == self.interval);
        if same {
            return;
        }
        let ctx = ctx.clone();
        self.live = Some(live::spawn(
            self.coin.clone(),
            self.interval.clone(),
            move |urgent| {
                if urgent {
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            },
        ));
    }

    /// Once per frame: the recorder gets everything the feed sent, in order,
    /// checks the stream is alive and saves a batch; then the tape and candles
    /// get the same messages, and the strategy is re-evaluated when needed. A closed candle re-evaluates the strategy at once; that is
    /// the signal path.
    pub(super) fn drain_live(&mut self, ctx: &egui::Context) {
        let (msgs, feed_coin): (Vec<LiveMsg>, String) = match self.live.as_ref() {
            Some(f) => (f.rx.try_iter().collect(), f.coin.clone()),
            None => (Vec::new(), String::new()),
        };
        self.drain_msgs(ctx, msgs, &feed_coin, data::now_ms());
    }

    /// `drain_live` for the messages `msgs` of a feed for `feed_coin`, at the
    /// local time `now_ms`.
    pub(crate) fn drain_msgs(
        &mut self,
        ctx: &egui::Context,
        msgs: Vec<LiveMsg>,
        feed_coin: &str,
        now_ms: i64,
    ) {
        // The recorder records in both modes; its changes move the candles
        // only while its split is the one shown.
        let changed = self.flow.frame(feed_coin, &msgs, now_ms, &mut self.log)
            && self.history.from == FlowFrom::Recorded;
        self.tape.flow = self.flow.rec.status();
        let step = data::interval_ms(&self.interval).unwrap_or(60_000);
        let (mut closed_at, mut gap) = (None, false);
        for m in msgs {
            match self.on_live(m, step) {
                Some((Roll::Closed, t)) => closed_at = Some(t),
                Some((Roll::Gap, _)) => gap = true,
                _ => {}
            }
        }
        self.after_drain(ctx, closed_at, gap, changed);
    }

    /// The tape and candle side of one message. Returns what a candle did.
    fn on_live(&mut self, m: LiveMsg, step: i64) -> Option<(Roll, i64)> {
        match m {
            LiveMsg::Candle { bar, .. } => {
                let snap = self.snap.as_mut()?;
                let roll = live::apply(&mut snap.bars, &mut snap.forming, bar, step);
                if roll == Roll::Closed {
                    snap.from_cache = false;
                }
                Some((roll, bar.t_ms))
            }
            LiveMsg::Trades {
                recv_ms,
                backlog,
                trades,
            } => {
                self.tape_trades(recv_ms, backlog, &trades);
                None
            }
            LiveMsg::Bbo { bid, ask, .. } => {
                self.tape.bid = bid.or(self.tape.bid);
                self.tape.ask = ask.or(self.tape.ask);
                None
            }
            LiveMsg::Connected { .. } => {
                self.tape.connected = true;
                None
            }
            LiveMsg::Disconnected(e) => {
                if self.tape.connected {
                    self.log
                        .push(format!("Live feed dropped: {e}. Reconnecting."));
                }
                self.tape.connected = false;
                None
            }
            LiveMsg::TradesAck { .. } | LiveMsg::Alive { .. } => None,
        }
    }

    /// Last price, trade count and feed lag. The lag (receive stamp minus
    /// exchange time) is shown on the tape only and includes the clock offset;
    /// the recorder never sees it.
    fn tape_trades(&mut self, recv_ms: i64, backlog: bool, trades: &[LiveTrade]) {
        let t = &mut self.tape;
        for tr in trades {
            t.last_px = Some(tr.px);
            t.ticks += 1;
            if backlog {
                continue;
            }
            t.lags.push_back(recv_ms - tr.time_ms);
            if t.lags.len() > 300 {
                t.lags.pop_front();
            }
        }
    }

    /// Re-applies the split when the candles or the store changed, then
    /// re-evaluates: always on a closed candle, on a store change only for a
    /// strategy that reads order flow.
    fn after_drain(
        &mut self,
        ctx: &egui::Context,
        closed_at: Option<i64>,
        gap: bool,
        changed: bool,
    ) {
        let t0 = std::time::Instant::now();
        let steps = after_drain_steps(closed_at.is_some(), gap, changed, || {
            uses_order_flow(self.preset())
        });
        for step in steps {
            match step {
                Step::Apply => self.flow_apply(),
                Step::Reload => {
                    self.log
                        .push("Live feed skipped candles. Reloading history.".into());
                    self.reload(ctx);
                }
                Step::Evaluate => {
                    self.recompute();
                    self.auto_trade();
                }
                Step::TimeClose => {
                    self.tape.eval_ms = Some(t0.elapsed().as_secs_f64() * 1_000.0);
                    self.tape.close_to_signal_ms = closed_at.map(|t| data::now_ms() - t);
                }
            }
        }
    }

    fn flow_say_rejects(&mut self) {
        let n = self.flow.rec.status().rejected;
        if n > 0 && !self.flow.said_reject {
            self.flow.said_reject = true;
            self.log.push(format!(
                "Order flow split left out for {n} candles. Recorded volume did not match the candle volume."
            ));
        }
    }
}

#[cfg(test)]
#[path = "app_flow_tests.rs"]
mod tests;
