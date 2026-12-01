// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Frame sequences that once broke `HistoryLink`: a rate limit answered
//! for a coin left behind, a forming candle, a clock that jumps back, holes
//! after the page cap or a failed page, older history beyond the page cap,
//! rapid coin browsing and a huge Retry-After. A scripted source and inline
//! runners; no network, no threads, no sleeping.

mod link_support;

use kronos_flowhist::error::FlowError;
use kronos_flowhist::link::{START_BURST, START_SPACING_MS};
use kronos_flowhist::link_schedule::{BANNED_MIN_MS, RATE_LIMIT_MAX_MS};
use kronos_flowhist::symbol::{DAY_MS, MINUTE_MS};
use kronos_flowhist::{FlowCandle, History};
use link_support::*;

fn rate_limited(retry_after_s: Option<u64>, banned: bool) -> FlowError {
    FlowError::RateLimited {
        retry_after_s,
        banned,
    }
}

fn partial(candles: Vec<FlowCandle>, stop_error: Option<FlowError>) -> History {
    History {
        partial: true,
        stop_error,
        ..history(candles)
    }
}

#[test]
fn a_rate_limit_answered_for_a_coin_left_behind_still_holds() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let (mut l, runner) = held_link(&src);
    l.frame("BTC", "4h", &o, T0);
    l.frame("ETH", "4h", &o, T0 + 1);
    // Newest first: the ETH job reads the first reply, the BTC job the ban.
    src.push(Ok(history(candles(&o, H4, 2.0))));
    src.push(Err(rate_limited(Some(600), true)));
    runner.run_newest_first();
    l.frame("ETH", "4h", &o, T0 + 2);
    assert_eq!(l.status().next_try_ms, Some(T0 + 2 + BANNED_MIN_MS));
    drive(&mut l, "SOL", "4h", &o, T0 + 3, T0 + 2 + BANNED_MIN_MS);
    runner.run_newest_first();
    assert_eq!(src.count(), 2, "no request inside the ban");
    l.frame("SOL", "4h", &o, T0 + 2 + BANNED_MIN_MS);
    runner.run_newest_first();
    assert_eq!(src.count(), 3);
}

#[test]
fn a_flow_candle_newer_than_the_apps_newest_is_not_kept() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let mut l = loaded(&src, &o);
    let mut grown = o.clone();
    grown.push(T0);
    // A clock ahead of the exchange: the forming candle came back as closed.
    let forming = vec![flow(T0, H4, 1.0), flow(T0 + H4, H4, 0.001)];
    src.push(Ok(history(forming)));
    drive(&mut l, "BTC", "4h", &grown, T0 + H4, T0 + H4 + 1_000);
    assert_eq!(l.status().newest_ms, Some(T0));
    let mut all = grown.clone();
    all.push(T0 + H4);
    src.set_exchange("BTC", "4h", candles(&all, H4, 1.0));
    drive(&mut l, "BTC", "4h", &all, T0 + 2 * H4, T0 + 2 * H4 + 1_000);
    assert_eq!(src.count(), 3);
    assert_eq!(l.splits(&all).last(), Some(&Some((1.0, 1.0))));
}

#[test]
fn a_clock_that_jumps_back_does_not_stretch_a_wait() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let mut l = loaded(&src, &o);
    let mut grown = o.clone();
    grown.push(T0);
    src.push(Err(FlowError::Http("down".into())));
    let t1 = T0 + H4;
    l.frame("BTC", "4h", &grown, t1);
    l.frame("BTC", "4h", &grown, t1 + 1);
    assert_eq!(l.status().next_try_ms, Some(t1 + 1 + 30_000));
    let back = t1 + 2 - DAY_MS;
    drive(&mut l, "BTC", "4h", &grown, back, back + 30_000);
    assert_eq!(src.count(), 2, "the wait still runs");
    assert_eq!(l.status().next_try_ms, Some(back + 30_000));
    l.frame("BTC", "4h", &grown, back + 30_000);
    assert_eq!(src.count(), 3, "at most one wait after the jump");
}

#[test]
fn a_tail_cut_by_the_page_cap_reports_the_hole_and_stops() {
    let src = FakeSource::new();
    let n = 16_000;
    let all = opens(T0 - n as i64 * MINUTE_MS, n, MINUTE_MS);
    src.set_exchange("BTC", "1m", candles(&all, MINUTE_MS, 1.0));
    let mut l = inline_link(&src);
    let first_now = all[999] + MINUTE_MS;
    drive(
        &mut l,
        "BTC",
        "1m",
        &all[..1_000],
        first_now,
        first_now + 1_000,
    );
    drive(&mut l, "BTC", "1m", &all, T0, T0 + 1_000);
    assert_eq!(src.count(), 2);
    drive(&mut l, "BTC", "1m", &all, T0 + 1_000, T0 + 600_000);
    assert_eq!(src.count(), 2, "the hole is out of reach of any request");
    let s = l.status();
    assert_eq!((s.held, s.covered, s.wanted), (13_000, 13_000, 16_000));
    assert!(s.partial && s.next_try_ms.is_none());
    assert_eq!(l.splits(&all)[1_000], None);
}

#[test]
fn a_hole_left_by_a_failed_tail_page_is_loaded_again() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let mut l = loaded(&src, &o);
    let mut grown = o.clone();
    grown.extend([T0, T0 + H4, T0 + 2 * H4]);
    src.set_exchange("BTC", "4h", candles(&grown, H4, 1.0));
    let newest = candles(&grown[11..], H4, 1.0);
    let page_failed = Some(FlowError::Http("page 2 failed".into()));
    src.push(Ok(partial(newest, page_failed)));
    let t = T0 + 3 * H4;
    drive(&mut l, "BTC", "4h", &grown, t, t + 40_000);
    let calls = src.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[2].from_ms, o[0], "a load from the first app candle");
    assert!(l.splits(&grown).iter().all(Option::is_some));
    let s = l.status();
    assert_eq!((s.covered, s.wanted, s.partial), (13, 13, false));
}

#[test]
fn older_history_beyond_the_page_cap_is_not_asked_again() {
    let src = FakeSource::new();
    let n = 40_000;
    let all = opens(T0 - n as i64 * MINUTE_MS, n, MINUTE_MS);
    src.set_exchange("BTC", "1m", candles(&all, MINUTE_MS, 1.0));
    let mut l = inline_link(&src);
    let mut t = T0;
    for back in [10_000, 15_000, 20_000, 25_000] {
        drive(&mut l, "BTC", "1m", &all[n - back..], t, t + 10_000);
        t += 10_000;
    }
    assert_eq!(src.count(), 2);
    let s = l.status();
    assert_eq!((s.held, s.oldest_ms), (12_000, Some(all[n - 12_000])));
    assert_eq!((s.covered, s.wanted), (12_000, 25_000));
    assert!(s.partial);
}

/// Coins change every 3 frames of 16 ms; held jobs finish every 2 frames.
fn browse(frames: i64) -> usize {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let (mut l, runner) = held_link(&src);
    let coins = ["BTC", "ETH", "SOL", "XRP"];
    for i in 0..frames {
        let coin = coins[(i / 3) as usize % coins.len()];
        l.frame(coin, "4h", &o, T0 + i * 16);
        if i % 2 == 1 {
            runner.run_newest_first();
        }
    }
    runner.run_newest_first();
    src.count()
}

#[test]
fn rapid_coin_browsing_starts_one_job_per_3_s_after_a_short_burst() {
    assert_eq!((START_BURST, START_SPACING_MS), (4, 3_000));
    for frames in [600, 3_750] {
        let elapsed_ms = frames * 16;
        let most = START_BURST + (elapsed_ms / START_SPACING_MS) as usize + 1;
        let calls = browse(frames);
        assert!(calls <= most, "{calls} calls in {elapsed_ms} ms");
    }
}

#[test]
fn a_huge_retry_after_is_capped_at_one_hour() {
    assert_eq!(RATE_LIMIT_MAX_MS, 3_600_000);
    let src = FakeSource::new();
    let o = opens_4h(10);
    src.push(Err(rate_limited(Some(u64::MAX), false)));
    let mut l = inline_link(&src);
    l.frame("BTC", "4h", &o, T0);
    l.frame("BTC", "4h", &o, T0 + 1);
    assert_eq!(l.status().next_try_ms, Some(T0 + 1 + RATE_LIMIT_MAX_MS));
    l.frame("ETH", "4h", &o, T0 + 1 + RATE_LIMIT_MAX_MS);
    assert_eq!(src.count(), 2);
}

#[test]
fn splits_for_another_coin_or_interval_are_none() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let l = loaded(&src, &o);
    assert!(
        l.splits_for("BTC", "4h", &o)
            .iter()
            .all(|s| *s == Some((1.0, 1.0)))
    );
    assert_eq!(l.splits_for("ETH", "4h", &o), vec![None; 10]);
    assert_eq!(l.splits_for("BTC", "1h", &o), vec![None; 10]);
}
