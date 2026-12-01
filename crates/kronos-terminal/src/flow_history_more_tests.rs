// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The order flow source in the cases reviewers raised: markets the link
//! cannot serve, waits with nothing loaded, late splits, how often a flow
//! strategy runs, the measured empty text and the feed hover. No network.

use super::*;
use crate::app::recomputes;

fn ctx() -> egui::Context {
    egui::Context::default()
}

#[test]
fn a_market_the_link_cannot_serve_is_never_asked_and_says_so() {
    let src: Arc<FakeSource> = Arc::default();
    let opens: Vec<i64> = (0..10).map(|k| BASE + k * 30 * MIN).collect();
    src.set("BTC", "30m", flows(&opens, 30 * MIN, 5.0));
    let mut t = terminal_on(&src, "30m");
    load(&mut t, BASE, 10, 30 * MIN);
    frames(&mut t, 20);
    assert_eq!(src.calls(), 0, "an interval the link cannot read");
    assert!(splits(&t).iter().all(Option::is_none));
    let s = t.history.link.status();
    let text = delta_text(t.history.from, "BTC", "30m", &s, NOW);
    assert_eq!(
        text.empty,
        "No Binance order flow for 30m candles. Choose Recorded here in Bot settings."
    );
    assert_eq!(text.empty_short, "No Binance order flow for 30m.");
    assert!(!wants_repaint("BTC", "30m", &s), "nothing to wait for");
    assert!(!served("BTC", "30m") && served("BTC", "1h") && served("kPEPE", "1w"));

    t.coin = "xyz:TSLA".into();
    t.interval = "1h".into();
    load(&mut t, BASE, 10, HOUR);
    frames(&mut t, 20);
    assert_eq!(src.calls(), 0, "a coin name Binance cannot have");
    let s = t.history.link.status();
    let text = delta_text(t.history.from, "xyz:TSLA", "1h", &s, NOW).empty;
    assert_eq!(
        text,
        "Binance has no futures market for xyz:TSLA. Choose Recorded here in Bot settings."
    );
    assert!(!wants_repaint("xyz:TSLA", "1h", &s));
}

#[test]
fn a_served_market_after_an_unserved_one_loads_its_own_splits() {
    let src: Arc<FakeSource> = Arc::default();
    let opens: Vec<i64> = (0..4).map(|k| BASE + k * HOUR).collect();
    src.set("BTC", "1h", flows(&opens, HOUR, 7.0));
    src.set("BTC", "30m", flows(&opens, HOUR, 1.0));
    let mut t = terminal_on(&src, "30m");
    load(&mut t, BASE, 4, HOUR);
    frames(&mut t, 3);
    assert!(splits(&t).iter().all(Option::is_none));
    t.interval = "1h".into();
    load(&mut t, BASE, 4, HOUR);
    frames(&mut t, 2);
    assert!(splits(&t).iter().all(|s| *s == Some((7.0, 2.0))));
}

#[test]
fn a_wait_with_nothing_loaded_says_when_the_next_try_is() {
    let waiting = Status {
        next_try_ms: Some(NOW + 59_500),
        coin: "BTC".into(),
        interval: "1h".into(),
        ..Status::default()
    };
    let t = delta_text(FlowFrom::Binance, "BTC", "1h", &waiting, NOW);
    assert_eq!(
        t.empty,
        "Waiting to load order flow from Binance. Next try in 60 s."
    );
    assert_eq!(t.empty_short, WAITING_SHORT);
    let passed = delta_text(FlowFrom::Binance, "BTC", "1h", &waiting, NOW + 60_000);
    assert_eq!(passed.empty, LOADING_TEXT, "a wait in the past is no wait");
}

#[test]
fn a_rate_limit_kept_across_a_coin_switch_shows_as_a_wait() {
    let src: Arc<FakeSource> = Arc::default();
    src.set("BTC", "1h", Market::RateLimited(120));
    let mut t = terminal_on(&src, "1h");
    load(&mut t, BASE, 10, HOUR);
    frames(&mut t, 2);
    t.coin = "ETH".into();
    load(&mut t, BASE, 10, HOUR);
    frames(&mut t, 2);
    let s = t.history.link.status();
    assert_eq!((s.coin.as_str(), s.held, s.in_flight), ("ETH", 0, false));
    assert!(s.last_error.is_none(), "{s:?}");
    let text = delta_text(t.history.from, "ETH", "1h", &s, NOW).empty;
    assert!(
        text.starts_with("Waiting to load order flow from Binance. Next try in "),
        "{text}"
    );
    assert_ne!(text, NONE_TEXT);
}

#[test]
fn a_late_split_never_makes_a_paper_trade() {
    let src: Arc<FakeSource> = Arc::default();
    // Candles of 2025: their split arrives long after the last one closed.
    let mut t = loaded_flow_terminal(&src, true);
    t.history.from = FlowFrom::Recorded;
    t.flow_apply();
    t.mode = crate::app::Mode::Auto;
    t.recompute();
    t.set_flow_from(&ctx(), FlowFrom::Binance);
    frames(&mut t, 3);
    assert!(splits(&t).iter().all(Option::is_some), "the split arrived");
    assert_eq!(paper_lines(&t), 0, "{:?}", t.log);
    let notes = t
        .log
        .iter()
        .filter(|l| l.starts_with("Auto mode skipped a signal."))
        .count();
    assert_eq!(notes, 1, "said once: {:?}", t.log);
    frames(&mut t, 5);
    t.set_flow_from(&ctx(), FlowFrom::Recorded);
    t.set_flow_from(&ctx(), FlowFrom::Binance);
    assert_eq!(paper_lines(&t), 0);
}

#[test]
fn a_flow_strategy_runs_once_per_history_that_moves_a_split() {
    let src: Arc<FakeSource> = Arc::default();
    let mut t = loaded_flow_terminal(&src, true);
    let c0 = recomputes::count();
    frames(&mut t, 1);
    assert_eq!(recomputes::count(), c0, "the load is out, nothing new yet");
    let v = t.history.link.version();
    frames(&mut t, 1);
    assert_eq!(t.history.link.version(), v + 1);
    assert_eq!(recomputes::count(), c0 + 1, "one run for one new history");
    frames(&mut t, 30);
    assert_eq!(recomputes::count(), c0 + 1, "no new history, no run");
}

#[test]
fn a_market_switch_runs_the_flow_strategy_only_when_its_splits_arrive() {
    let src: Arc<FakeSource> = Arc::default();
    let mut t = loaded_flow_terminal(&src, true);
    frames(&mut t, 2);
    let opens = opens(t.bars());
    src.set("ETH", "1h", flows(&opens, HOUR, 3.0));
    t.coin = "ETH".into();
    // What tick does with new candles: apply the split, then run once.
    load(&mut t, opens[0], opens.len(), HOUR);
    let c0 = recomputes::count();
    let v = t.history.link.version();
    frames(&mut t, 1);
    assert!(t.history.link.version() > v, "the BTC candles were dropped");
    assert_eq!(recomputes::count(), c0, "no split moved: no second run");
    frames(&mut t, 1);
    assert!(splits(&t).iter().all(|s| *s == Some((3.0, 2.0))));
    assert_eq!(recomputes::count(), c0 + 1);
}

#[test]
fn the_long_empty_text_is_used_only_where_it_fits() {
    let hidden = Status {
        not_listed: true,
        ..status("kPEPE")
    };
    let t = delta_text(FlowFrom::Binance, "kPEPE", "1h", &hidden, NOW);
    // About the width of a 10.5 pt monospace character.
    let mono = |s: &str| s.chars().count() as f32 * 6.3;
    assert!(mono(&t.empty) > 480.0, "the case the reviewer measured");
    assert_eq!(t.fitting(500.0, mono), t.empty_short);
    assert_eq!(t.fitting(1_000.0, mono), t.empty);
    assert_eq!(
        t.fitting(479.0, |_| 0.0),
        t.empty_short,
        "the old floor holds"
    );
}

#[test]
fn the_feed_hover_names_the_source_first_in_every_feed_state() {
    let src: Arc<FakeSource> = Arc::default();
    let mut t = terminal_on(&src, "1h");
    let source = "Order flow: Binance futures, 0 of 0 candles.";
    for connected in [false, true] {
        t.tape.connected = connected;
        let text = crate::panels::feed_hover(&t);
        let lines: Vec<&str> = text.lines().collect();
        let flow: Vec<&&str> = lines
            .iter()
            .filter(|l| l.starts_with("Order flow:"))
            .collect();
        assert_eq!(flow, [&source], "{connected}: {text}");
        let recorded = lines
            .iter()
            .position(|l| l.starts_with("Recorded here, for the footprint:"));
        let first = lines.iter().position(|l| *l == source);
        assert_eq!(recorded.is_some(), connected, "{text}");
        assert!(recorded.is_none_or(|r| first < Some(r)), "{text}");
    }
    t.history.from = FlowFrom::Recorded;
    assert!(crate::panels::feed_hover(&t).contains("\nOrder flow: recorded here."));
}
