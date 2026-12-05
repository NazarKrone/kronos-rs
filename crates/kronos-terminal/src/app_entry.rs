// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Entries: paper by default, real only while real orders are armed and the
//! chart shows the market now. Both share one sizing rule. A child module of
//! `app`.

use std::time::Duration;

use eframe::egui;
use kronos_core::{
    OrderIntent, Side, Tif,
    exchange::{Executor, PaperExecutor},
};
use kronos_hyperliquid::Network;

use super::{Feed, Terminal};
use crate::chart::ManualMark;
use crate::trade_link::{MAX_REAL_SIGNAL_AGE_MS, TradeEvent, side};

/// How often the screen refreshes while a check or an order is out.
const BUSY_REPAINT: Duration = Duration::from_millis(200);

impl Terminal {
    /// Why an entry cannot be real right now, even when armed. None means
    /// the chart shows the market now.
    pub(crate) fn real_block(&self) -> Option<&'static str> {
        if self.replay.is_some() {
            return Some("replay is open");
        }
        let Some(snap) = self.snap.as_ref() else {
            return Some("no market data yet");
        };
        if snap.from_cache {
            return Some("the chart shows saved data, not the market now");
        }
        if matches!(self.feed, Feed::Failed(_)) {
            return Some("the market feed is down");
        }
        None
    }

    /// True when an entry from `who` goes to Hyperliquid.
    pub(crate) fn real_route(&self, who: &str) -> bool {
        self.trade.wants(who) && self.real_block().is_none()
    }

    /// The order and its stop for an entry at `px` on candle `idx`, sized by
    /// the strategy's Risk box.
    fn entry_order(&self, idx: usize, px: f64) -> (OrderIntent, f64) {
        let p = self.preset().clone();
        let atr = self
            .eval
            .as_ref()
            .and_then(|e| e.atr.get(idx).copied())
            .unwrap_or(f64::NAN);
        let stop = px - p.side.sign() * p.exit.stop_atr * atr;
        let qty = kronos_core::size_position(
            self.cfg.start_equity,
            px,
            stop,
            self.cfg.fees.taker + self.cfg.slippage_bps / 10_000.0,
            &p.risk,
        );
        let order = OrderIntent {
            coin: self.coin.clone(),
            is_buy: p.side == Side::Long,
            px,
            sz: qty,
            reduce_only: false,
            tif: Tif::Ioc,
        };
        (order, stop)
    }

    /// An entry from a click or from Auto: real when armed for `who` and the
    /// chart is current, else a paper trade.
    pub fn paper_entry(&mut self, idx: usize, px: f64, who: &str) {
        if self.real_route(who) {
            return self.real_entry(idx, px, who);
        }
        let (order, stop) = self.entry_order(idx, px);
        let mut ex = PaperExecutor {
            fees: self.cfg.fees,
            slippage_bps: self.cfg.slippage_bps,
            sz_decimals: self.cfg.sz_decimals,
        };
        match ex.place(&order) {
            Ok(f) => {
                let t_ms = self.bars()[idx].t_ms;
                self.manual.push(ManualMark { t_ms, px: f.px });
                self.log.push(format!(
                    "paper {} {} {} @ {} ({who}), stop {}",
                    if order.is_buy { "buy" } else { "sell" },
                    f.sz,
                    order.coin,
                    crate::fmt::px(f.px),
                    crate::fmt::px(stop)
                ));
            }
            Err(e) => self.log.push(format!("paper order refused: {e}")),
        }
    }

    fn real_entry(&mut self, idx: usize, px: f64, who: &str) {
        let (order, _stop) = self.entry_order(idx, px);
        let t_ms = self.bars()[idx].t_ms;
        match self.trade.submit(order, t_ms, who) {
            Ok(line) => self.log.push(line),
            Err(e) => self.log.push(format!("real order refused: {e}")),
        }
    }

    /// For Auto: a skip line when this entry would be real and its candle
    /// closed more than a minute before now.
    pub(crate) fn real_signal_late(&self, close_ms: i64, now_ms: i64) -> Option<String> {
        let age = now_ms - close_ms;
        (self.real_route("auto") && age > MAX_REAL_SIGNAL_AGE_MS).then(|| {
            format!(
                "Auto mode skipped a real order. Its candle closed {} s ago, more than 60 s, too late to send.",
                age / 1_000
            )
        })
    }

    /// Reads the real-order answers; called every frame from `tick`.
    pub(crate) fn trade_frame(&mut self, ctx: &egui::Context) {
        for ev in self.trade.drain() {
            match ev {
                TradeEvent::Filled { pending, fill } => {
                    self.log.push(format!(
                        "real {} {} {} filled @ {} on {} ({}), fee about ${:.2}",
                        side(pending.is_buy),
                        fill.sz,
                        pending.coin,
                        crate::fmt::px(fill.px),
                        pending.network.name(),
                        pending.who,
                        fill.fee
                    ));
                    // Testnet prices do not belong on the mainnet candles.
                    if pending.network == Network::Mainnet && pending.coin == self.coin {
                        self.manual.push(ManualMark {
                            t_ms: pending.t_ms,
                            px: fill.px,
                        });
                    }
                }
                TradeEvent::Log(s) => self.log.push(s),
            }
        }
        if self.trade.busy() {
            ctx.request_repaint_after(BUSY_REPAINT);
        }
    }
}
