// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The order flow source: the pure split helpers, the texts, and the wiring
//! of the Binance history into the terminal with a scripted source and a
//! runner that runs jobs inline. No network, no threads, no sleeping.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use eframe::egui;
use kronos_core::{Op, Preset};
use kronos_flowhist::{FlowCandle, FlowError, History, Job, Runner, Source};

use super::*;
use crate::app::Terminal;
use crate::chart_flow::{EMPTY_TEXT, EMPTY_TEXT_SHORT};
use crate::flow::Recorder;
use crate::flow_footprint::Footprint;
use crate::flow_store::{Minute, Store};

#[path = "flow_history_view_tests.rs"]
mod view_tests;

#[path = "flow_history_more_tests.rs"]
mod more_tests;

pub(crate) const MIN: i64 = 60_000;
pub(crate) const HOUR: i64 = 3_600_000;
/// Far after every candle of the tests, so all of them are closed.
pub(crate) const NOW: i64 = 1_900_000_000_000;
/// 2025-11-24 16:00 UTC, on an hour: the first candle of most tests.
pub(crate) const BASE: i64 = 1_764_000_000_000;

/// What the scripted exchange answers for one coin and interval.
#[derive(Clone)]
pub(crate) enum Market {
    Candles(Vec<FlowCandle>),
    NotListed,
    Down,
    /// HTTP 429 with a wait of this many seconds.
    RateLimited(u64),
}

/// A scripted Binance: candles, "not listed" or an error per coin and
/// interval, and a count of the calls.
#[derive(Default)]
pub(crate) struct FakeSource {
    markets: Mutex<HashMap<(String, String), Market>>,
    calls: Mutex<usize>,
}

impl FakeSource {
    pub(crate) fn set(&self, coin: &str, interval: &str, m: Market) {
        let key = (coin.to_string(), interval.to_string());
        self.markets.lock().unwrap().insert(key, m);
    }

    pub(crate) fn calls(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}

impl Source for FakeSource {
    fn history(
        &self,
        coin: &str,
        interval: &str,
        from_ms: i64,
        now_ms: i64,
        _max_pages: usize,
        _week_opens_ms: &[i64],
    ) -> kronos_flowhist::Result<History> {
        *self.calls.lock().unwrap() += 1;
        let key = (coin.to_string(), interval.to_string());
        let market = self.markets.lock().unwrap().get(&key).cloned();
        let candles = match market {
            Some(Market::NotListed) => return Err(FlowError::NotListed(coin.into())),
            Some(Market::Down) => return Err(FlowError::Http("down".into())),
            Some(Market::RateLimited(s)) => {
                return Err(FlowError::RateLimited {
                    retry_after_s: Some(s),
                    banned: false,
                });
            }
            Some(Market::Candles(c)) => c,
            None => Vec::new(),
        };
        let candles = candles
            .into_iter()
            .filter(|c| c.open_ms >= from_ms && c.close_ms < now_ms)
            .collect();
        Ok(History {
            candles,
            skipped: 0,
            partial: false,
            stop_error: None,
        })
    }
}

/// Runs each job at once on the calling thread; its answer is read on the
/// next frame.
pub(crate) struct Inline;

impl Runner for Inline {
    fn run(&self, job: Job) -> Result<(), String> {
        job();
        Ok(())
    }
}

/// Starts jobs that never run.
struct Never;

impl Runner for Never {
    fn run(&self, _job: Job) -> Result<(), String> {
        Ok(())
    }
}

/// The history of `Terminal::for_test`: nothing is ever fetched.
pub(crate) fn quiet_history() -> FlowHistory {
    let src: Arc<FakeSource> = Arc::default();
    FlowHistory::new(HistoryLink::new(src, Box::new(Never)))
}

/// A terminal on BTC `interval` whose history comes from `src`, inline.
pub(crate) fn terminal_on(src: &Arc<FakeSource>, interval: &str) -> Terminal {
    let mut t = crate::guide::tests::terminal();
    t.history = FlowHistory::new(HistoryLink::new(src.clone(), Box::new(Inline)));
    t.coin = "BTC".into();
    t.interval = interval.into();
    t
}

/// `n` candles from `first`, `step` apart, volume 10, with a split of 9 and
/// 1 already on them (as if from another source) and on the forming one.
pub(crate) fn load(t: &mut Terminal, first: i64, n: usize, step: i64) {
    let stale = |t_ms: i64| Bar {
        buy_volume: Some(9.0),
        sell_volume: Some(1.0),
        ..Bar::ohlcv(t_ms, 100.0, 101.0, 99.0, 100.5, 10.0)
    };
    let bars = (0..n as i64).map(|k| stale(first + k * step)).collect();
    t.snap = Some(crate::data::Snapshot {
        bars,
        forming: Some(stale(first + n as i64 * step)),
        ctx: None,
        fetched_ms: 0,
        from_cache: false,
        warning: None,
    });
    t.feed = crate::app::Feed::Ready;
    t.flow_apply();
    t.recompute();
}

/// Flow candles at `opens` with `buy` coins bought and 2 sold.
pub(crate) fn flows(opens: &[i64], step: i64, buy: f64) -> Market {
    let c = |o: i64| FlowCandle {
        open_ms: o,
        close_ms: o + step - 1,
        volume_coins: buy + 2.0,
        buy_coins: buy,
        sell_coins: 2.0,
    };
    Market::Candles(opens.iter().map(|&o| c(o)).collect())
}

/// `frames` UI frames of the history at `NOW`.
pub(crate) fn frames(t: &mut Terminal, n: usize) {
    let ctx = egui::Context::default();
    for _ in 0..n {
        t.history_frame_at(&ctx, NOW);
    }
}

pub(crate) fn splits(t: &Terminal) -> Vec<Option<(f64, f64)>> {
    t.bars()
        .iter()
        .map(|b| b.buy_volume.zip(b.sell_volume))
        .collect()
}

fn forming_split(t: &Terminal) -> Option<(f64, f64)> {
    let f = t.snap.as_ref().and_then(|s| s.forming)?;
    f.buy_volume.zip(f.sell_volume)
}

fn bar(t_ms: i64) -> Bar {
    Bar::ohlcv(t_ms, 1.0, 1.0, 1.0, 1.0, 1.0)
}

// ------------------------------------------------------------------ pure

#[test]
fn apply_splits_sets_and_clears_exactly() {
    let mut old = bar(0);
    old.buy_volume = Some(9.0);
    old.sell_volume = Some(1.0);
    let bars = [old, old, bar(2)];
    let got = apply_splits(&bars, &[Some((3.0, 4.0)), None, Some((5.0, 0.0))]);
    let pairs: Vec<_> = got.iter().map(|b| (b.buy_volume, b.sell_volume)).collect();
    assert_eq!(
        pairs,
        [(Some(3.0), Some(4.0)), (None, None), (Some(5.0), Some(0.0))]
    );
    assert!(
        got.iter()
            .zip(&bars)
            .all(|(g, b)| g.t_ms == b.t_ms && g.close == b.close)
    );
    for short in [&[Some((3.0, 4.0))][..], &[], &[Some((1.0, 1.0)); 4]] {
        let got = apply_splits(&bars, short);
        assert_eq!(got.len(), 3);
        assert!(
            got.iter()
                .all(|b| b.buy_volume.is_none() && b.sell_volume.is_none())
        );
    }
    assert!(apply_splits(&[], &[]).is_empty());
}

#[test]
fn the_default_source_is_binance_futures() {
    assert_eq!(FlowFrom::default(), FlowFrom::Binance);
    assert_eq!(quiet_history().from, FlowFrom::Binance);
    assert_eq!(
        crate::guide::tests::terminal().history.from,
        FlowFrom::Binance
    );
}

#[test]
fn the_setting_texts_read_as_asked() {
    assert_eq!(
        FlowFrom::Binance.about(),
        "The buy and sell volume of every past candle, from Binance futures for the same coin. A bigger market than the one the candles come from, with full history."
    );
    assert_eq!(
        FlowFrom::Recorded.about(),
        "Only what this app saw on Hyperliquid while it was open. No history before that."
    );
    assert_eq!(FlowFrom::Binance.feed(), "Binance futures");
    assert_eq!(FlowFrom::Recorded.feed(), "recorded here");
    let rows = |f| crate::nodes::info_rows(&Op::Cvd { len: 30 }, f);
    assert_eq!(
        rows(FlowFrom::Binance),
        vec![("Feed", "Binance futures".into())]
    );
    assert_eq!(
        rows(FlowFrom::Recorded),
        vec![("Feed", "recorded here".into())]
    );
    let ratio = crate::nodes::info_rows(&Op::BuyRatio { len: 30 }, FlowFrom::Recorded);
    assert_eq!(ratio, vec![("Feed", "recorded here".into())]);
    let texts = [FlowFrom::Binance.about(), FlowFrom::Recorded.about()];
    crate::help::tests::assert_plain(texts.map(|t| ("about", t)));
}

fn status(coin: &str) -> Status {
    Status {
        coin: coin.into(),
        interval: "1h".into(),
        ..Status::default()
    }
}

fn texts(from: FlowFrom, s: &Status) -> DeltaText {
    delta_text(from, "BTC", "1h", s, NOW)
}

#[test]
fn the_delta_strip_names_its_source_and_says_why_it_is_empty() {
    let rec = texts(FlowFrom::Recorded, &status("BTC"));
    assert_eq!(rec.label, "Delta, taker buy minus sell. Recorded here.");
    assert_eq!(
        (rec.empty.as_str(), rec.empty_short.as_str()),
        (EMPTY_TEXT, EMPTY_TEXT_SHORT)
    );
    assert_eq!(rec, DeltaText::recorded());
    let label = texts(FlowFrom::Binance, &status("BTC")).label;
    assert_eq!(label, "Delta, taker buy minus sell. Binance futures.");
    let empty = |s: &Status| texts(FlowFrom::Binance, s).empty;
    let loading = "Loading order flow from Binance.";
    assert_eq!(
        empty(&status("ETH")),
        loading,
        "the link is on another coin"
    );
    let in_flight = Status {
        in_flight: true,
        loading_first: true,
        ..status("BTC")
    };
    assert_eq!(empty(&in_flight), loading);
    let hidden = Status {
        not_listed: true,
        ..status("BTC")
    };
    assert_eq!(
        empty(&hidden),
        "Binance has no futures market for BTC. Choose Recorded here in Bot settings."
    );
    let failed = Status {
        last_error: Some("http: down".into()),
        next_try_ms: Some(NOW + 29_001),
        ..status("BTC")
    };
    assert_eq!(
        empty(&failed),
        "Could not load order flow from Binance. Next try in 30 s."
    );
    let some_held = Status {
        held: 5,
        ..failed.clone()
    };
    assert_eq!(empty(&some_held), NONE_TEXT, "an error with candles held");
    let none_in_view = Status {
        held: 5,
        ..status("BTC")
    };
    assert_eq!(empty(&none_in_view), NONE_TEXT);
    assert_eq!(empty(&status("BTC")), loading, "not answered yet");
}

#[test]
fn the_short_empty_texts_fit_a_narrow_strip() {
    let short = |s: &Status| texts(FlowFrom::Binance, s).empty(300.0).to_string();
    assert_eq!(short(&status("ETH")), LOADING_SHORT);
    let hidden = Status {
        not_listed: true,
        ..status("BTC")
    };
    assert_eq!(short(&hidden), "No Binance market for BTC.");
    let failed = Status {
        last_error: Some("x".into()),
        ..status("BTC")
    };
    assert_eq!(short(&failed), FAILED_SHORT);
    assert_eq!(
        texts(FlowFrom::Binance, &failed).empty(1_000.0),
        "Could not load order flow from Binance.",
        "no retry time known: no made-up countdown"
    );
    for s in [status("ETH"), hidden, failed, status("BTC")] {
        let t = texts(FlowFrom::Binance, &s);
        assert!(t.empty_short.len() < t.empty.len(), "{t:?}");
    }
}

#[test]
fn the_feed_hover_line_names_the_source_and_the_coverage() {
    let s = Status {
        covered: 3,
        wanted: 5,
        ..status("BTC")
    };
    assert_eq!(
        hover_line(FlowFrom::Binance, "BTC", "1h", &s),
        "Order flow: Binance futures, 3 of 5 candles."
    );
    assert_eq!(
        hover_line(FlowFrom::Recorded, "BTC", "1h", &s),
        "Order flow: recorded here."
    );
    assert_eq!(
        hover_line(FlowFrom::Binance, "BTC", "30m", &s),
        "Order flow: Binance futures, none for BTC 30m candles."
    );
}

#[test]
fn a_repaint_is_wanted_only_while_the_link_has_work() {
    let repaint = |s: &Status| wants_repaint("BTC", "1h", s);
    assert!(!repaint(&status("BTC")));
    assert!(repaint(&Status {
        in_flight: true,
        ..status("BTC")
    }));
    assert!(repaint(&Status {
        next_try_ms: Some(NOW),
        ..status("BTC")
    }));
    let missing = Status {
        covered: 1,
        wanted: 2,
        ..status("BTC")
    };
    assert!(repaint(&missing), "a start the link holds back");
    let stopped_short = Status {
        partial: true,
        ..missing.clone()
    };
    assert!(!repaint(&stopped_short), "the link asks nothing more");
    assert!(!wants_repaint("BTC", "30m", &missing), "never served");
    let hidden = Status {
        not_listed: true,
        covered: 0,
        wanted: 9,
        ..status("BTC")
    };
    assert!(!wants_repaint("BTC", "1h", &hidden));
}

// -------------------------------------------------------------- terminal

#[test]
fn with_binance_the_candles_get_its_splits_and_the_forming_one_none() {
    let src: Arc<FakeSource> = Arc::default();
    let opens: Vec<i64> = (0..6).map(|k| BASE + k * HOUR).collect();
    src.set("BTC", "1h", flows(&opens[1..], HOUR, 5.0));
    let mut t = terminal_on(&src, "1h");
    load(&mut t, opens[0], 6, HOUR);
    assert!(
        splits(&t).iter().all(Option::is_none),
        "the stale split is gone"
    );
    assert_eq!(forming_split(&t), None);
    frames(&mut t, 2);
    let mut want = vec![Some((5.0, 2.0)); 6];
    want[0] = None;
    assert_eq!(splits(&t), want, "the first candle has no match");
    assert_eq!(forming_split(&t), None);
    let s = t.history.link.status();
    assert_eq!(
        (s.covered, s.wanted),
        (5, 5),
        "the first candle was asked for"
    );
    let calls = src.calls();
    frames(&mut t, 50);
    assert_eq!(src.calls(), calls, "nothing more is asked once covered");
}

/// A recorder of BTC that holds 6 coins bought and 4 sold in each of `minutes`.
fn recorder(minutes: &[i64]) -> Recorder {
    let m = minutes.iter().map(|&t_ms| Minute {
        t_ms,
        buy: 6.0,
        sell: 4.0,
    });
    Recorder::with_parts(
        Store::from_minutes("BTC", m.collect()),
        Footprint::new("BTC"),
    )
}

#[test]
fn with_recorded_here_the_link_is_never_asked_and_the_recorder_decides() {
    let src: Arc<FakeSource> = Arc::default();
    let opens: Vec<i64> = (0..5).map(|k| BASE + k * MIN).collect();
    src.set("BTC", "1m", flows(&opens, MIN, 5.0));
    let mut t = terminal_on(&src, "1m");
    t.history.from = FlowFrom::Recorded;
    t.flow.rec = recorder(&opens[..2]);
    load(&mut t, opens[0], 5, MIN);
    let before = t.bars().to_vec();
    frames(&mut t, 20);
    assert_eq!(src.calls(), 0, "the link's frame is never called");
    t.flow_apply();
    let want = t.flow.rec.apply(&before, MIN);
    assert_eq!(t.bars(), want.as_slice());
    let some = [Some((6.0, 4.0)), Some((6.0, 4.0)), None, None, None];
    assert_eq!(splits(&t), some);
    assert_eq!(forming_split(&t), None);
}

#[test]
fn switching_the_source_replaces_every_split_at_once() {
    let src: Arc<FakeSource> = Arc::default();
    let opens: Vec<i64> = (0..6).map(|k| BASE + k * MIN).collect();
    src.set("BTC", "1m", flows(&opens[2..], MIN, 50.0));
    let mut t = terminal_on(&src, "1m");
    t.flow.rec = recorder(&opens[..3]);
    load(&mut t, opens[0], 6, MIN);
    frames(&mut t, 2);
    let binance = [
        None,
        None,
        Some((50.0, 2.0)),
        Some((50.0, 2.0)),
        Some((50.0, 2.0)),
        Some((50.0, 2.0)),
    ];
    assert_eq!(splits(&t), binance);
    let ctx = egui::Context::default();
    t.set_flow_from(&ctx, FlowFrom::Recorded);
    let recorded = [
        Some((6.0, 4.0)),
        Some((6.0, 4.0)),
        Some((6.0, 4.0)),
        None,
        None,
        None,
    ];
    assert_eq!(splits(&t), recorded, "no candle keeps a Binance split");
    t.set_flow_from(&ctx, FlowFrom::Binance);
    assert_eq!(splits(&t), binance, "no candle keeps a recorded split");
    assert_eq!(forming_split(&t), None);
}

#[test]
fn a_market_switch_never_shows_the_old_markets_splits() {
    let src: Arc<FakeSource> = Arc::default();
    let opens: Vec<i64> = (0..4).map(|k| BASE + k * HOUR).collect();
    src.set("BTC", "1h", flows(&opens, HOUR, 7.0));
    src.set("ETH", "1h", flows(&opens[..1], HOUR, 3.0));
    src.set("ETH", "4h", flows(&opens[1..2], HOUR, 4.0));
    let mut t = terminal_on(&src, "1h");
    load(&mut t, opens[0], 4, HOUR);
    frames(&mut t, 2);
    assert!(splits(&t).iter().all(|s| *s == Some((7.0, 2.0))));
    // ETH candles arrive with the same open times; the link still holds BTC.
    t.coin = "ETH".into();
    load(&mut t, opens[0], 4, HOUR);
    assert!(splits(&t).iter().all(Option::is_none));
    for _ in 0..3 {
        frames(&mut t, 1);
        assert!(splits(&t).iter().all(|s| *s != Some((7.0, 2.0))));
    }
    assert_eq!(splits(&t), [Some((3.0, 2.0)), None, None, None]);
    // The same coin on another interval with the same open times.
    t.interval = "4h".into();
    load(&mut t, opens[0], 4, HOUR);
    assert!(splits(&t).iter().all(Option::is_none));
    frames(&mut t, 2);
    assert_eq!(splits(&t), [None, Some((4.0, 2.0)), None, None]);
}

/// A long strategy whose one condition is Taker delta 1 above -1e12: true
/// exactly on the candles that have a split.
pub(crate) fn flow_strategy() -> Preset {
    let mut p = Preset::blank("Flow test", "BTC", "1h");
    let node = |id: &str, op: Op, inputs: &[&str]| kronos_core::graph::Node {
        id: id.into(),
        op,
        inputs: inputs.iter().map(|s| s.to_string()).collect(),
        label: id.into(),
        pos: [0.0, 0.0],
    };
    p.graph.nodes.push(node("cvd", Op::Cvd { len: 1 }, &[]));
    p.graph
        .nodes
        .push(node("floor", Op::Const { value: -1e12 }, &[]));
    p.graph.nodes.push(node("gt", Op::Gt, &["cvd", "floor"]));
    p.conditions = vec!["gt".into()];
    p
}

/// A terminal on 300 BTC 1h candles whose history `src` has, loaded with
/// no split yet.
pub(crate) fn loaded_flow_terminal(src: &Arc<FakeSource>, flow: bool) -> Terminal {
    let opens: Vec<i64> = (0..300).map(|k| BASE + k * HOUR).collect();
    src.set("BTC", "1h", flows(&opens, HOUR, 5.0));
    let mut t = terminal_on(src, "1h");
    if flow {
        t.presets.push(flow_strategy());
        t.active = t.presets.len() - 1;
    }
    load(&mut t, opens[0], 300, HOUR);
    t
}

#[test]
fn a_strategy_without_order_flow_is_not_evaluated_again_when_history_arrives() {
    let src: Arc<FakeSource> = Arc::default();
    let mut t = loaded_flow_terminal(&src, false);
    let reads_flow =
        |n: &kronos_core::graph::Node| matches!(n.op, Op::Cvd { .. } | Op::BuyRatio { .. });
    assert!(!t.preset().graph.nodes.iter().any(reads_flow));
    t.eval = None;
    let v = t.history.link.version();
    frames(&mut t, 2);
    assert!(t.history.link.version() > v, "the history arrived");
    assert!(
        splits(&t).iter().all(Option::is_some),
        "and is on the candles"
    );
    assert!(
        t.eval.is_none(),
        "no recompute for a strategy without order flow"
    );
    t.set_flow_from(&egui::Context::default(), FlowFrom::Recorded);
    assert!(t.eval.is_none(), "nor when the source changes");
}

#[test]
fn a_strategy_with_order_flow_is_evaluated_once_per_new_history() {
    let src: Arc<FakeSource> = Arc::default();
    let mut t = loaded_flow_terminal(&src, true);
    t.eval = None;
    frames(&mut t, 1);
    assert!(t.eval.is_none(), "the load is out, nothing new yet");
    frames(&mut t, 1);
    let ev = t.eval.take().expect("evaluated when the history arrived");
    assert!(
        ev.signal.iter().all(|s| *s),
        "every candle now has its split"
    );
    frames(&mut t, 30);
    assert!(t.eval.is_none(), "no new history, no evaluation");
}

pub(crate) fn paper_lines(t: &Terminal) -> usize {
    t.log.iter().filter(|l| l.starts_with("paper ")).count()
}

/// A terminal with the flow strategy on 300 BTC 1m candles whose forming
/// candle opened half a second ago, so a signal on the last closed one is
/// in time. `src` has the split of every closed candle. The open times sit
/// off the minute grid; the fake exchange matches them exactly.
pub(crate) fn recent_flow_terminal(src: &Arc<FakeSource>) -> Terminal {
    let forming = crate::data::now_ms() - 500;
    let opens: Vec<i64> = (0..300).map(|k| forming - (300 - k) * MIN).collect();
    src.set("BTC", "1m", flows(&opens, MIN, 5.0));
    let mut t = terminal_on(src, "1m");
    t.presets.push(flow_strategy());
    t.active = t.presets.len() - 1;
    load(&mut t, opens[0], 300, MIN);
    t
}

#[test]
fn the_arrival_of_the_split_lets_the_paper_auto_trade_act_once() {
    let src: Arc<FakeSource> = Arc::default();
    let mut t = recent_flow_terminal(&src);
    t.mode = crate::app::Mode::Auto;
    t.recompute();
    assert_eq!(paper_lines(&t), 0);
    frames(&mut t, 2);
    assert_eq!(paper_lines(&t), 1, "{:?}", t.log);
    frames(&mut t, 10);
    let ctx = egui::Context::default();
    t.set_flow_from(&ctx, FlowFrom::Recorded);
    t.set_flow_from(&ctx, FlowFrom::Binance);
    assert_eq!(paper_lines(&t), 1, "the same candle is never traded twice");
}

#[test]
fn a_coin_binance_does_not_list_or_an_error_shows_in_the_texts() {
    let src: Arc<FakeSource> = Arc::default();
    src.set("BTC", "1h", Market::NotListed);
    let mut t = terminal_on(&src, "1h");
    load(&mut t, BASE, 10, HOUR);
    frames(&mut t, 3);
    let s = t.history.link.status();
    let text = delta_text(t.history.from, "BTC", "1h", &s, NOW).empty;
    assert_eq!(
        text,
        "Binance has no futures market for BTC. Choose Recorded here in Bot settings."
    );
    assert!(!wants_repaint("BTC", "1h", &s));
    src.set("ETH", "1h", Market::Down);
    t.coin = "ETH".into();
    load(&mut t, BASE, 10, HOUR);
    frames(&mut t, 2);
    let s = t.history.link.status();
    let text = delta_text(t.history.from, "ETH", "1h", &s, NOW).empty;
    assert!(
        text.starts_with("Could not load order flow from Binance. Next try in "),
        "{text}"
    );
    assert!(text.ends_with(" s."), "{text}");
    assert!(wants_repaint("ETH", "1h", &s), "the retry needs a frame");
}
