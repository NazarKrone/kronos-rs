// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::flow;

/// 12:00:00 in the comments; minute aligned.
const H12: i64 = 1_764_000_000_000;

fn at(minute: i64, ms: i64) -> i64 {
    H12 + minute * flow::MINUTE_MS + ms
}

fn tmp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kronos-link-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn ack(coin: &str) -> String {
    format!(
        r#"{{"channel":"subscriptionResponse","data":{{"method":"subscribe","subscription":{{"type":"trades","coin":"{coin}"}}}}}}"#
    )
}

fn trades(coin: &str, list: &[(i64, &str, &str)]) -> String {
    let items: Vec<String> = list
        .iter()
        .map(|(t, side, sz)| {
            format!(
                r#"{{"coin":"{coin}","side":"{side}","px":"59006.0","sz":"{sz}","time":{t},"hash":"0x..","tid":1,"users":["0x..","0x.."]}}"#
            )
        })
        .collect();
    format!(r#"{{"channel":"trades","data":[{}]}}"#, items.join(","))
}

fn bbo(coin: &str, t: i64) -> String {
    format!(
        r#"{{"channel":"bbo","data":{{"coin":"{coin}","time":{t},"bbo":[{{"px":"58996.0","sz":"0.426","n":1}},{{"px":"58997.0","sz":"1.86425","n":7}}]}}}}"#
    )
}

/// Real-shaped frames for `coin`: connect, ack, backlog, trades in 12:01 and a
/// bbo every 10 s up to 12:02:10, all parsed for `parse_coin`.
fn session(coin: &str, parse_coin: &str) -> Vec<LiveMsg> {
    let mut texts: Vec<(i64, String)> = vec![
        (at(0, 29_100), ack(coin)),
        (at(0, 30_100), trades(coin, &[(at(0, 20_500), "B", "1.0")])),
        (
            at(1, 10_200),
            trades(
                coin,
                &[(at(1, 10_000), "B", "0.75"), (at(1, 10_001), "A", "0.25")],
            ),
        ),
    ];
    texts.extend((0..=10).map(|k| {
        (
            at(0, 30_200) + k * 10_000,
            bbo(coin, at(0, 30_000) + k * 10_000),
        )
    }));
    texts.sort_by_key(|(t, _)| *t);
    let mut out = vec![LiveMsg::Connected {
        recv_ms: at(0, 29_000),
    }];
    for (recv, text) in texts {
        out.extend(live::parse(&text, recv, parse_coin).expect("readable"));
    }
    out
}

#[test]
fn real_shaped_frames_flow_through_the_parser_into_a_stored_minute() {
    let mut rec = Recorder::new("BTC");
    for m in session("BTC", "BTC") {
        feed(&mut rec, "BTC", &m);
    }
    assert_eq!(rec.status().recording_since_ms, Some(at(1, 0)));
    assert_eq!(
        rec.candle_flow(at(1, 0), flow::MINUTE_MS),
        Some((0.75, 0.25))
    );
    assert_eq!(rec.candle_flow(at(0, 0), flow::MINUTE_MS), None);
}

#[test]
fn t14_after_a_coin_switch_old_messages_cannot_reach_the_new_recorder() {
    let dir = tmp_dir("switch");
    let mut log = Vec::new();
    let mut link = FlowLink::open("BTC", Some(&dir), &mut log);
    let btc = session("BTC", "BTC");
    for m in &btc[..btc.len() - 3] {
        feed(&mut link.rec, "BTC", m);
    }
    assert!(
        link.rec.forming(at(1, 0), flow::MINUTE_MS).is_some(),
        "12:01 pending"
    );
    link.reopen("ETH", Some(&dir), 0, &mut log);
    assert_eq!(link.rec.coin(), "ETH");
    // Messages of the old feed still in its channel: a whole BTC session.
    for m in &btc {
        feed(&mut link.rec, "BTC", m);
    }
    // The same BTC frames read by a parser for ETH yield no trades, bbo or ack.
    let as_eth = session("BTC", "ETH");
    assert!(
        as_eth
            .iter()
            .all(|m| matches!(m, LiveMsg::Connected { .. } | LiveMsg::Alive { .. }))
    );
    for m in &as_eth {
        feed(&mut link.rec, "ETH", m);
    }
    assert_eq!(link.rec.status().minutes, 0);
    assert_eq!(link.rec.status().recording_since_ms, None);
    let back = Recorder::open("BTC", Some(&dir));
    assert_eq!(back.status().minutes, 0, "the pending minute was dropped");
    assert!(log.is_empty(), "{log:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_coin_switch_saves_the_old_footprint_and_opens_the_new_one() {
    let dir = tmp_dir("fp-switch");
    let mut log = Vec::new();
    let mut link = FlowLink::open("BTC", Some(&dir), &mut log);
    let v0 = link.rec.version();
    // The whole session: 12:01 closes at the bbo stamped 12:02:10.
    assert!(link.frame("BTC", &session("BTC", "BTC"), at(2, 10_300), &mut log));
    assert!(link.rec.version() > v0);
    assert_eq!(link.rec.status().footprint_minutes, 1);
    log.clear();
    link.reopen("ETH", Some(&dir), 0, &mut log);
    assert!(log.is_empty(), "saved without a problem: {log:?}");
    assert_eq!((link.rec.coin(), link.rec.fp_step()), ("ETH", None));
    assert!(!dir.join("footprint-ETH.csv").exists());
    let text = std::fs::read_to_string(dir.join("footprint-BTC.csv")).unwrap();
    assert!(text.starts_with("# step=10\n"), "{text}");
    let back = Recorder::open("BTC", Some(&dir));
    let bar = Bar::ohlcv(at(1, 0), 59_006.0, 59_006.0, 59_006.0, 59_006.0, 1.0);
    let cells = back
        .footprint(&bar, flow::MINUTE_MS, 10.0)
        .expect("covered");
    assert_eq!(cells.len(), 1);
    assert_eq!(
        (cells[0].price_lo, cells[0].buy, cells[0].sell),
        (59_000.0, 0.75, 0.25)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_flow_nodes_make_a_strategy_depend_on_recorded_flow() {
    let plain = Preset::example_band_reclaim("BTC");
    assert!(!uses_order_flow(&plain));
    let mut with = plain.clone();
    let mut node = with.graph.nodes[0].clone();
    node.id = "cvd".into();
    node.op = Op::Cvd { len: 20 };
    node.inputs = vec![];
    with.graph.nodes.push(node);
    assert!(uses_order_flow(&with));
}

#[test]
fn an_unknown_interval_has_no_candle_length() {
    assert_eq!(data::interval_ms("1m"), Some(flow::MINUTE_MS));
    assert_eq!(data::interval_ms("7x"), None);
}

#[test]
fn after_a_drain_the_split_is_applied_before_any_evaluation() {
    use Step::*;
    let never = || -> bool { panic!("strategy read without a store change") };
    assert_eq!(after_drain_steps(false, false, false, never), vec![]);
    assert_eq!(
        after_drain_steps(true, false, false, never),
        vec![Apply, Evaluate, TimeClose]
    );
    assert_eq!(
        after_drain_steps(true, false, true, || true),
        vec![Apply, Evaluate, TimeClose]
    );
    assert_eq!(
        after_drain_steps(false, false, true, || true),
        vec![Apply, Evaluate]
    );
    assert_eq!(
        after_drain_steps(true, true, true, || true),
        vec![Apply, Reload]
    );
    assert_eq!(after_drain_steps(false, true, false, never), vec![Reload]);
}

#[test]
fn a_store_change_never_re_evaluates_a_strategy_without_order_flow() {
    let plain = Preset::example_band_reclaim("BTC");
    let steps = after_drain_steps(false, false, true, || uses_order_flow(&plain));
    assert_eq!(steps, vec![Step::Apply], "apply only, no recompute");
}

#[test]
fn a_flow_signal_waits_for_the_candle_split_to_be_observed() {
    let bar = Bar::ohlcv(at(1, 0), 1.0, 1.0, 1.0, 1.0, 2.0);
    assert!(signal_bar_observed(false, &bar), "no order flow node");
    assert!(
        !signal_bar_observed(true, &bar),
        "last minute not stored yet"
    );
    let half = Bar {
        buy_volume: Some(1.0),
        ..bar
    };
    assert!(!signal_bar_observed(true, &half));
    let full = Bar {
        buy_volume: Some(1.0),
        sell_volume: Some(1.0),
        ..bar
    };
    assert!(signal_bar_observed(true, &full));
}

/// The close of 12:01 is seen at 12:02:00.4, before the recorder stores 12:01
/// at exchange time 12:02:02: no split yet, so a flow strategy must not act;
/// the store change two seconds later evaluates again and the split is there.
#[test]
fn p3_at_the_close_the_last_minute_is_not_stored_yet_then_it_is() {
    let mut rec = Recorder::new("BTC");
    // The session without its quotes after 12:01:50.
    let early = session("BTC", "BTC")
        .into_iter()
        .filter(|m| !matches!(m, LiveMsg::Bbo { time_ms, .. } if *time_ms > at(1, 50_000)));
    for m in early {
        feed(&mut rec, "BTC", &m);
    }
    let mut more: Vec<LiveMsg> = Vec::new();
    for (k, x) in [at(2, 0), at(2, 1_000)].into_iter().enumerate() {
        more.extend(live::parse(&bbo("BTC", x), x + 200 + k as i64, "BTC").unwrap());
    }
    for m in &more {
        feed(&mut rec, "BTC", m);
    }
    let bar = Bar::ohlcv(at(1, 0), 1.0, 1.0, 1.0, 1.0, 1.0);
    let at_close = rec.apply(&[bar], flow::MINUTE_MS);
    assert!(!signal_bar_observed(true, &at_close[0]), "12:01 still open");
    let v = rec.version();
    let late = live::parse(&bbo("BTC", at(2, 2_000)), at(2, 2_200), "BTC").unwrap();
    feed(&mut rec, "BTC", &late[0]);
    assert!(
        rec.version() > v,
        "the store changed: the flow strategy evaluates"
    );
    let after = rec.apply(&[bar], flow::MINUTE_MS);
    assert!(signal_bar_observed(true, &after[0]));
}

fn recv_of(m: &LiveMsg) -> i64 {
    match m {
        LiveMsg::Connected { recv_ms }
        | LiveMsg::TradesAck { recv_ms }
        | LiveMsg::Alive { recv_ms }
        | LiveMsg::Candle { recv_ms, .. }
        | LiveMsg::Trades { recv_ms, .. }
        | LiveMsg::Bbo { recv_ms, .. } => *recv_ms,
        LiveMsg::Disconnected(_) => i64::MIN,
    }
}

/// The frame sequence the terminal runs: a steady UI (one message per frame)
/// and a UI that stalled 60 s and then drains the whole queue at once store
/// the same, because idle runs after the drain against each message's stamp.
#[test]
fn t6_a_frame_after_a_ui_stall_feeds_the_queue_before_checking_silence() {
    let msgs = session("BTC", "BTC");
    let mut log = Vec::new();
    let mut steady = FlowLink::open("BTC", None, &mut log);
    for m in &msgs {
        steady.frame("BTC", std::slice::from_ref(m), recv_of(m) + 5, &mut log);
    }
    let cut = msgs.iter().position(|m| recv_of(m) > at(1, 0)).unwrap();
    let mut stalled = FlowLink::open("BTC", None, &mut log);
    stalled.frame("BTC", &msgs[..cut], recv_of(&msgs[cut - 1]) + 5, &mut log);
    assert_eq!(stalled.rec.status().recording_since_ms, Some(at(1, 0)));
    let now = recv_of(msgs.last().unwrap()) + 5;
    assert!(
        now - recv_of(&msgs[cut - 1]) > flow::SILENCE_MS,
        "a real stall"
    );
    let changed = stalled.frame("BTC", &msgs[cut..], now, &mut log);
    assert!(changed, "12:01 was stored");
    assert_eq!(stalled.rec.status().recording_since_ms, Some(at(1, 0)));
    assert_eq!(
        stalled.rec.candle_flow(at(1, 0), flow::MINUTE_MS),
        Some((0.75, 0.25))
    );
    assert_eq!(stalled.rec.status(), steady.rec.status());
}

#[test]
fn t6_a_frame_with_an_empty_queue_still_checks_for_silence() {
    let msgs = session("BTC", "BTC");
    let mut log = Vec::new();
    let mut link = FlowLink::open("BTC", None, &mut log);
    let last = recv_of(msgs.last().unwrap());
    assert!(link.frame("BTC", &msgs, last + 5, &mut log));
    assert!(
        log.iter().any(|l| l.starts_with("Recording taker buy")),
        "{log:?}"
    );
    link.applied_version = link.rec.version();
    assert!(
        !link.frame("BTC", &[], last + 10, &mut log),
        "nothing changed"
    );
    assert!(link.rec.status().recording_since_ms.is_some());
    link.frame("BTC", &[], last + flow::SILENCE_MS, &mut log);
    assert_eq!(link.rec.status().recording_since_ms, None, "silence: break");
}

#[test]
fn auto_mode_acts_only_on_a_fired_signal_whose_split_was_observed() {
    let bar = Bar::ohlcv(at(1, 0), 1.0, 1.0, 1.0, 1.0, 2.0);
    let full = Bar {
        buy_volume: Some(1.0),
        sell_volume: Some(1.0),
        ..bar
    };
    let never = || -> bool { panic!("strategy read without a signal") };
    assert_eq!(auto_signal(&[], &[], never), None);
    assert_eq!(
        auto_signal(&[true, false], &[bar, bar], never),
        Some((1, false))
    );
    assert_eq!(
        auto_signal(&[false, true], &[bar, bar], || false),
        Some((1, true))
    );
    assert_eq!(
        auto_signal(&[false, true], &[bar, bar], || true),
        Some((1, false))
    );
    assert_eq!(
        auto_signal(&[false, true], &[bar, full], || true),
        Some((1, true))
    );
    assert_eq!(
        auto_signal(&[true, true], &[bar], || true),
        None,
        "no such candle"
    );
}

#[path = "app_flow_drain_tests.rs"]
mod drain;
