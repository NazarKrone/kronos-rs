// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Errors in `HistoryLink`: the backoff, rate limits, a coin the exchange
//! does not list, a partial answer, a panicking source and a runner that
//! cannot start. A scripted source and inline runners; no network, no
//! threads except in the one `ThreadRunner` test, no sleeping.

mod link_support;

use std::sync::mpsc::channel;
use std::time::Duration;

use kronos_flowhist::error::FlowError;
use kronos_flowhist::link::{HistoryLink, STOPPED_TEXT};
use kronos_flowhist::link_schedule::{BANNED_MIN_MS, ERROR_BACKOFF_MS, RATE_LIMIT_MIN_MS};
use kronos_flowhist::link_source::{Runner, ThreadRunner};
use link_support::*;

fn http(text: &str) -> FlowError {
    FlowError::Http(text.to_string())
}

fn rate_limited(retry_after_s: Option<u64>, banned: bool) -> FlowError {
    FlowError::RateLimited {
        retry_after_s,
        banned,
    }
}

#[test]
fn errors_back_off_30_60_120_then_300_s_and_a_success_resets_it() {
    assert_eq!(ERROR_BACKOFF_MS, [30_000, 60_000, 120_000, 300_000]);
    let src = FakeSource::new();
    let o = opens_4h(10);
    src.set_exchange("BTC", "4h", candles(&o, H4, 1.0));
    for _ in 0..5 {
        src.push(Err(http("down")));
    }
    let mut l = inline_link(&src);
    drive(&mut l, "BTC", "4h", &o, T0, T0 + 900_000);
    let waits: Vec<i64> = src.call_times().windows(2).map(|w| w[1] - w[0]).collect();
    // Each wait runs from the frame that read the error, one step after the call.
    assert_eq!(waits, [30_100, 60_100, 120_100, 300_100, 300_100]);
    let s = l.status();
    assert_eq!(
        (s.held, s.last_error.clone(), s.next_try_ms),
        (10, None, None)
    );
    let mut grown = o.clone();
    grown.push(T0);
    src.push(Err(http("down again")));
    drive(&mut l, "BTC", "4h", &grown, T0 + H4, T0 + H4 + 30_200);
    let times = src.call_times();
    assert_eq!(times[6..], [T0 + H4, T0 + H4 + 30_100]);
}

#[test]
fn an_error_keeps_the_held_candles_and_says_why() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let mut l = loaded(&src, &o);
    let mut grown = o.clone();
    grown.push(T0);
    src.push(Err(http("down")));
    l.frame("BTC", "4h", &grown, T0 + H4);
    l.frame("BTC", "4h", &grown, T0 + H4 + 1);
    let s = l.status();
    assert_eq!(s.held, 10);
    assert_eq!(s.last_error.as_deref(), Some("http: down"));
    assert_eq!(s.next_try_ms, Some(T0 + H4 + 1 + 30_000));
    assert_eq!(l.version(), 1);
}

#[test]
fn rate_limits_wait_at_least_60_s_the_retry_after_and_600_s_when_banned() {
    assert_eq!((RATE_LIMIT_MIN_MS, BANNED_MIN_MS), (60_000, 600_000));
    let cases = [
        (None, false, 60_000),
        (Some(5), false, 60_000),
        (Some(90), false, 90_000),
        (None, true, 600_000),
        (Some(30), true, 600_000),
        (Some(1_200), true, 1_200_000),
    ];
    for (retry_after_s, banned, wait) in cases {
        let src = FakeSource::new();
        src.push(Err(rate_limited(retry_after_s, banned)));
        let mut l = inline_link(&src);
        let o = opens_4h(10);
        l.frame("BTC", "4h", &o, T0);
        l.frame("BTC", "4h", &o, T0 + 1);
        let s = l.status();
        assert_eq!(
            s.next_try_ms,
            Some(T0 + 1 + wait),
            "{retry_after_s:?} {banned}"
        );
        assert!(s.last_error.is_some_and(|e| e.contains("rate limited")));
        drive(&mut l, "BTC", "4h", &o, T0 + 2, T0 + 1 + wait);
        assert_eq!(src.count(), 1);
        l.frame("BTC", "4h", &o, T0 + 1 + wait);
        assert_eq!(src.count(), 2);
    }
}

#[test]
fn a_rate_limit_also_holds_after_a_coin_switch_but_other_errors_are_forgotten() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    src.push(Err(rate_limited(None, true)));
    let mut l = inline_link(&src);
    l.frame("BTC", "4h", &o, T0);
    l.frame("BTC", "4h", &o, T0 + 1);
    drive(&mut l, "ETH", "4h", &o, T0 + 2, T0 + 1 + BANNED_MIN_MS);
    assert_eq!(src.count(), 1, "the ban is on the IP, not the coin");
    assert_eq!(l.status().last_error, None);
    l.frame("ETH", "4h", &o, T0 + 1 + BANNED_MIN_MS);
    assert_eq!(src.count(), 2);

    let src = FakeSource::new();
    src.push(Err(http("down")));
    let mut l = inline_link(&src);
    l.frame("BTC", "4h", &o, T0);
    l.frame("BTC", "4h", &o, T0 + 1);
    l.frame("ETH", "4h", &o, T0 + 2);
    assert_eq!(
        src.count(),
        2,
        "a switch forgets the error and fetches at once"
    );
}

#[test]
fn not_listed_stops_requests_until_the_coin_changes() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    src.push(Err(FlowError::NotListed("Invalid symbol.".into())));
    let mut l = inline_link(&src);
    drive(&mut l, "NOPE", "4h", &o, T0, T0 + 3_600_000);
    assert_eq!(src.count(), 1);
    let s = l.status();
    assert!(s.not_listed && s.next_try_ms.is_none() && !s.in_flight);
    drive(&mut l, "NOPE", "1h", &o, T0 + 3_600_000, T0 + 3_700_000);
    assert_eq!(src.count(), 1, "an interval change keeps it");
    assert!(l.status().not_listed);
    l.frame("BTC", "1h", &o, T0 + 3_700_000);
    assert_eq!(src.count(), 2);
    assert!(!l.status().not_listed);
}

#[test]
fn a_partial_history_with_a_stop_error_is_used_and_backs_off() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    src.set_exchange("BTC", "4h", candles(&o, H4, 1.0));
    let mut part = history(candles(&o[5..], H4, 1.0));
    part.partial = true;
    part.stop_error = Some(http("page 2 failed"));
    src.push(Ok(part));
    let mut l = inline_link(&src);
    l.frame("BTC", "4h", &o, T0);
    l.frame("BTC", "4h", &o, T0 + 1);
    let s = l.status();
    assert_eq!((s.held, s.covered, l.version()), (5, 5, 1));
    assert!(s.partial);
    assert_eq!(s.last_error.as_deref(), Some("http: page 2 failed"));
    assert_eq!(s.next_try_ms, Some(T0 + 1 + 30_000));
    drive(&mut l, "BTC", "4h", &o, T0 + 1, T0 + 40_000);
    let calls = src.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!((calls[1].now_ms, calls[1].from_ms), (T0 + 30_001, o[0]));
    let s = l.status();
    assert_eq!(
        (s.held, s.covered, s.partial, s.last_error),
        (10, 10, false, None)
    );
}

#[test]
fn a_panicking_source_becomes_an_error() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    src.push_panic();
    let mut l = inline_link(&src);
    l.frame("BTC", "4h", &o, T0);
    l.frame("BTC", "4h", &o, T0 + 1);
    let s = l.status();
    assert!(!s.in_flight);
    assert_eq!(s.last_error.as_deref(), Some(STOPPED_TEXT));
    assert_eq!(s.next_try_ms, Some(T0 + 30_001));
    drive(&mut l, "BTC", "4h", &o, T0 + 2, T0 + 30_100);
    assert_eq!(src.count(), 2);
}

#[test]
fn a_runner_that_cannot_start_records_the_error_and_waits() {
    let src = FakeSource::new();
    let runner = FailingRunner::default();
    let mut l = HistoryLink::new(src.clone(), Box::new(runner.clone()));
    let o = opens_4h(10);
    drive(&mut l, "BTC", "4h", &o, T0, T0 + 30_000);
    assert_eq!(runner.tries(), 1);
    let s = l.status();
    assert!(!s.in_flight);
    assert_eq!(s.last_error.as_deref(), Some("no thread"));
    l.frame("BTC", "4h", &o, T0 + 30_000);
    assert_eq!(runner.tries(), 2);
    assert_eq!(src.count(), 0);
}

#[test]
fn the_thread_runner_runs_the_job_on_its_own_thread() {
    let (tx, rx) = channel();
    let job = Box::new(move || {
        let name = std::thread::current().name().map(str::to_string);
        tx.send(name).ok();
    });
    ThreadRunner.run(job).unwrap();
    let name = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(name.as_deref(), Some("flowhist-fetch"));
}
