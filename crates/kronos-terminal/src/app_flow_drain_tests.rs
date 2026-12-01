// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The terminal's drain with the order flow source: a recorder change moves
//! the candles only while Recorded here is chosen, a closed candle waits for
//! its Binance split before the paper auto trade acts, and a split that
//! arrives too late never trades. Messages go in directly; no feed, no
//! network.

use std::sync::Arc;

use super::*;
use crate::app::recomputes;
use crate::flow_history::tests::{
    FakeSource, flow_strategy, flows, frames, load, paper_lines, recent_flow_terminal, splits,
    terminal_on,
};

/// The flow strategy on four BTC 1m candles from 12:00 of volume 1, so the
/// recorded 12:01 split (0.75 bought, 0.25 sold) passes the volume check;
/// Binance has 5 bought and 2 sold on each, already on the candles when
/// `from` is Binance futures.
fn session_terminal(src: &Arc<FakeSource>, from: FlowFrom) -> Terminal {
    let opens: Vec<i64> = (0..4).map(|k| at(k, 0)).collect();
    src.set("BTC", "1m", flows(&opens, flow::MINUTE_MS, 5.0));
    let mut t = terminal_on(src, "1m");
    t.presets.push(flow_strategy());
    t.active = t.presets.len() - 1;
    t.flow.rec = Recorder::new("BTC");
    t.history.from = from;
    load(&mut t, opens[0], 4, flow::MINUTE_MS);
    if let Some(snap) = t.snap.as_mut() {
        snap.bars.iter_mut().for_each(|b| b.volume = 1.0);
    }
    t.flow_apply();
    frames(&mut t, 2);
    t
}

#[test]
fn a_recorder_change_moves_the_candles_only_while_recorded_here_is_chosen() {
    let ctx = egui::Context::default();
    let src: Arc<FakeSource> = Arc::default();
    let mut t = session_terminal(&src, FlowFrom::Binance);
    let binance = splits(&t);
    assert!(binance.iter().all(|s| *s == Some((5.0, 2.0))));
    let (c0, v0) = (recomputes::count(), t.flow.rec.version());
    t.drain_msgs(&ctx, session("BTC", "BTC"), "BTC", at(2, 10_300));
    assert!(t.flow.rec.version() > v0, "the recorder kept recording");
    assert_eq!(splits(&t), binance, "no recorded split on the candles");
    assert_eq!(recomputes::count(), c0, "nothing ran again");

    let mut t = session_terminal(&src, FlowFrom::Recorded);
    assert!(splits(&t).iter().all(Option::is_none));
    let c0 = recomputes::count();
    t.drain_msgs(&ctx, session("BTC", "BTC"), "BTC", at(2, 10_300));
    assert_eq!(splits(&t), [None, Some((0.75, 0.25)), None, None]);
    assert_eq!(recomputes::count(), c0 + 1, "the flow strategy ran once");
}

#[test]
fn a_live_close_waits_for_the_binance_split_then_trades_once() {
    let ctx = egui::Context::default();
    let src: Arc<FakeSource> = Arc::default();
    let mut t = recent_flow_terminal(&src);
    frames(&mut t, 2);
    t.mode = crate::app::Mode::Auto;
    let forming = t.snap.as_ref().and_then(|s| s.forming).expect("forming");
    // Binance has the candle that is about to close as well.
    let mut opens = crate::flow_history::opens(t.bars());
    opens.push(forming.t_ms);
    src.set("BTC", "1m", flows(&opens, flow::MINUTE_MS, 5.0));
    let next = Bar::ohlcv(forming.t_ms + flow::MINUTE_MS, 1.0, 1.0, 1.0, 1.0, 1.0);
    let now = data::now_ms();
    let close = vec![LiveMsg::Candle {
        recv_ms: now,
        bar: next,
    }];
    t.drain_msgs(&ctx, close, "BTC", now);
    assert_eq!(
        t.bars().last().map(|b| b.t_ms),
        Some(forming.t_ms),
        "closed"
    );
    assert_eq!(splits(&t).last(), Some(&None), "no split yet");
    assert_eq!(paper_lines(&t), 0, "no trade without the split");
    frames(&mut t, 2);
    assert_eq!(splits(&t).last(), Some(&Some((5.0, 2.0))));
    assert_eq!(paper_lines(&t), 1, "{:?}", t.log);
    frames(&mut t, 10);
    assert_eq!(paper_lines(&t), 1, "the same candle is never traded twice");
}

#[test]
fn only_a_flow_signal_can_be_too_late_to_act_on() {
    let close = at(5, 0);
    assert_eq!(late_signal(true, close, close + MAX_LATE_SIGNAL_MS), None);
    let late = late_signal(true, close, close + MAX_LATE_SIGNAL_MS + 1);
    assert_eq!(
        late.as_deref(),
        Some(
            "Auto mode skipped a signal. Its order flow came 30 s after the candle closed, too late to act on."
        )
    );
    assert_eq!(late_signal(false, close, close + 3_600_000), None);
}
