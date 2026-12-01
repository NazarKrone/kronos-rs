// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! `frame_chain`: the chain-only frames the chart runs while its GEX switch
//! is on and the Options page is closed. Scripted source, inline runner.

use super::*;

/// One chain-only frame that starts what is due, and the next that reads it.
fn chain_and_drain(l: &mut OptionsLink, t: i64) {
    l.frame_chain("BTC", t);
    l.frame_chain("BTC", t + 1);
}

#[test]
fn chain_only_frames_never_start_a_trades_job() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    for k in 0..30 {
        l.frame_chain("BTC", T0 + k * 30_000);
    }
    assert!(src.trade_calls().is_empty());
    assert_eq!(l.trades_status(), &JobStatus::default());
    assert!(l.data().flow.is_none());
    assert_eq!(src.chain_calls().len(), 15, "one chain every 60 s");
}

#[test]
fn turning_gex_on_with_the_page_closed_fetches_the_chain_at_once() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    l.frame_chain("BTC", T0);
    assert_eq!(src.chain_calls(), [(Venue::Bybit, "BTC".to_string())]);
    l.frame_chain("BTC", T0 + 1);
    let c = l.data().chain.as_ref().expect("the chain is read");
    assert_eq!(c.time_ms, T0);
}

#[test]
fn chain_only_frames_keep_the_60_s_cadence() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    chain_and_drain(&mut l, T0);
    l.frame_chain("BTC", T0 + 59_999);
    assert_eq!(src.chain_calls().len(), 1);
    l.frame_chain("BTC", T0 + CHAIN_EVERY_MS);
    assert_eq!(src.chain_calls().len(), 2);
    assert_eq!(l.chain_status().in_flight_since_ms, Some(T0 + 60_000));
}

#[test]
fn chain_only_frames_back_off_the_same_way() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    chain_and_drain(&mut l, T0);
    let mut t = T0 + 60_000;
    for want in [60_000, 120_000, 240_000, 600_000, 600_000] {
        src.push_chain(Err("timeout".into()));
        let calls = src.chain_calls().len();
        chain_and_drain(&mut l, t);
        assert_eq!(src.chain_calls().len(), calls + 1);
        assert_eq!(l.chain_status().next_due_ms, Some(t + 1 + want));
        l.frame_chain("BTC", t + want);
        assert_eq!(src.chain_calls().len(), calls + 1, "no retry yet");
        t += 1 + want;
    }
    assert!(src.trade_calls().is_empty());
}

#[test]
fn opening_the_page_after_chain_only_frames_fetches_the_first_day_of_trades() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    chain_and_drain(&mut l, T0);
    l.frame("BTC", T0 + 10_000);
    let calls = src.trade_calls();
    assert_eq!(calls.len(), 1, "the trades start at once");
    assert_eq!((calls[0].since_ms, calls[0].max_pages), (DAY0, FIRST_PAGES));
    l.frame("BTC", T0 + 59_999);
    assert_eq!(src.chain_calls().len(), 1, "no second chain inside 60 s");
    l.frame("BTC", T0 + 60_000);
    assert_eq!(src.chain_calls().len(), 2);
}

#[test]
fn a_bybit_403_pauses_chain_only_frames_too() {
    let forbidden = OptionsError::Http("status 403: Forbidden".into()).to_string();
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    src.push_chain(Err(forbidden));
    chain_and_drain(&mut l, T0);
    for k in 1..20 {
        l.frame_chain("BTC", T0 + k * 30_000);
    }
    assert_eq!(src.chain_calls().len(), 1);
    l.frame_chain("BTC", T0 + 1 + BYBIT_BAN_MS);
    assert_eq!(src.chain_calls().len(), 2);
}

#[test]
fn chain_only_frames_keep_one_chain_job_in_flight() {
    let src = FakeSource::new();
    let (mut l, runner) = held_link(&src);
    l.frame_chain("BTC", T0);
    l.frame_chain("BTC", T0 + 300_000);
    assert_eq!(runner.held(), 1, "one chain job, no trades job");
    runner.run_newest_first();
    l.frame_chain("BTC", T0 + 300_001);
    assert!(l.data().chain.is_some());
}
