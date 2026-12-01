// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The fetch schedule of `HistoryLink`: first load, catching up, older
//! history, coin and interval switches, versions and splits. A scripted
//! source and inline runners; no network, no threads, no sleeping.

mod link_support;

use kronos_flowhist::link::{HistoryLink, MAX_HELD_CANDLES, MAX_OUTSTANDING};
use kronos_flowhist::link_schedule::{
    MAX_LOAD_PAGES, TAIL_FAST_RETRIES, TAIL_RETRY_MS, TAIL_SLOW_RETRY_MS,
};
use kronos_flowhist::symbol::{MINUTE_MS, WEEK_MS};
use link_support::*;

#[test]
fn the_first_frame_with_candles_fetches_once_with_the_start_and_page_count() {
    let src = FakeSource::new();
    let o = opens_4h(3_000);
    let mut l = loaded(&src, &o);
    let calls = src.calls();
    assert_eq!(calls.len(), 1);
    let c = &calls[0];
    assert_eq!((c.coin.as_str(), c.interval.as_str()), ("BTC", "4h"));
    assert_eq!((c.from_ms, c.now_ms, c.max_pages), (o[0], T0, 3));
    assert!(c.week_opens_ms.is_empty(), "only 1w passes the week opens");
    let s = l.status();
    assert_eq!((s.held, s.covered, s.wanted), (3_000, 3_000, 3_000));
    assert_eq!((s.oldest_ms, s.newest_ms), (Some(o[0]), Some(o[2_999])));
    assert!(!s.in_flight && !s.loading_first && !s.partial);
    drive(&mut l, "BTC", "4h", &o, T0 + 2, T0 + 10_000);
    assert_eq!(src.count(), 1);
}

#[test]
fn the_page_count_follows_the_candles_on_screen_up_to_the_cap() {
    for (n, pages) in [
        (1, 2),
        (1_500, 2),
        (1_501, 3),
        (10_500, 8),
        (20_000, MAX_LOAD_PAGES),
    ] {
        let src = FakeSource::new();
        let mut l = inline_link(&src);
        l.frame(
            "BTC",
            "1m",
            &opens(T0, n, MINUTE_MS),
            T0 + n as i64 * MINUTE_MS,
        );
        assert_eq!(src.calls()[0].max_pages, pages, "{n} candles");
    }
    assert_eq!(MAX_LOAD_PAGES, 8);
}

#[test]
fn empty_opens_fetch_nothing() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    drive(&mut l, "BTC", "4h", &[], T0, T0 + 100_000);
    assert_eq!(src.count(), 0);
    let s = l.status();
    assert_eq!((s.coin.as_str(), s.interval.as_str()), ("BTC", "4h"));
    assert!(!s.in_flight && !s.loading_first && s.next_try_ms.is_none());
    l.frame("BTC", "4h", &opens_4h(5), T0 + 100_000);
    assert_eq!(src.count(), 1, "the first candles start the load");
}

#[test]
fn no_second_job_starts_while_one_is_in_flight() {
    let src = FakeSource::new();
    let (mut l, runner) = held_link(&src);
    let o = opens_4h(10);
    drive(&mut l, "BTC", "4h", &o, T0, T0 + 600_000);
    assert_eq!(runner.held(), 1);
    let s = l.status();
    assert!(s.in_flight && s.loading_first);
}

#[test]
fn a_stale_answer_after_a_coin_switch_is_dropped() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    src.set_exchange("BTC", "4h", candles(&o, H4, 1.0));
    src.set_exchange("ETH", "4h", candles(&o, H4, 2.0));
    let (mut l, runner) = held_link(&src);
    l.frame("BTC", "4h", &o, T0);
    l.frame("ETH", "4h", &o, T0 + 1);
    assert_eq!(runner.held(), 2, "the switch fetches at once");
    runner.run_newest_first();
    l.frame("ETH", "4h", &o, T0 + 2);
    assert!(l.splits(&o).iter().all(|s| *s == Some((2.0, 1.0))));
    assert_eq!(l.status().held, 10);
}

#[test]
fn a_stale_answer_after_an_interval_switch_is_dropped() {
    let src = FakeSource::new();
    let o4 = opens_4h(10);
    let o1 = opens(T0 - 10 * MINUTE_MS, 10, MINUTE_MS);
    src.set_exchange("BTC", "4h", candles(&o4, H4, 1.0));
    src.set_exchange("BTC", "1m", candles(&o1, MINUTE_MS, 3.0));
    let (mut l, runner) = held_link(&src);
    l.frame("BTC", "4h", &o4, T0);
    l.frame("BTC", "1m", &o1, T0 + 1);
    runner.run_newest_first();
    l.frame("BTC", "1m", &o1, T0 + 2);
    let s = l.status();
    assert_eq!((s.interval.as_str(), s.held), ("1m", 10));
    assert_eq!(s.oldest_ms, Some(o1[0]));
    assert!(l.splits(&o1).iter().all(|s| *s == Some((3.0, 1.0))));
}

#[test]
fn the_version_changes_exactly_when_the_held_candles_change() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    src.set_exchange("BTC", "4h", candles(&o, H4, 1.0));
    let mut l = inline_link(&src);
    assert_eq!(l.version(), 0);
    l.frame("BTC", "4h", &o, T0);
    assert_eq!(l.version(), 0, "answers are read on the next frame");
    l.frame("BTC", "4h", &o, T0 + 1);
    assert_eq!(l.version(), 1);
    drive(&mut l, "BTC", "4h", &o, T0 + 2, T0 + 10_000);
    assert_eq!(l.version(), 1);
    let mut grown = o.clone();
    grown.push(T0);
    drive(&mut l, "BTC", "4h", &grown, T0 + H4, T0 + H4 + 1_000);
    assert_eq!((src.count(), l.version()), (2, 1), "an answer without news");
    src.set_exchange("BTC", "4h", candles(&grown, H4, 1.0));
    drive(
        &mut l,
        "BTC",
        "4h",
        &grown,
        T0 + H4 + 3_000,
        T0 + H4 + 3_200,
    );
    assert_eq!((src.count(), l.version()), (3, 2));
    l.frame("ETH", "4h", &grown, T0 + H4 + 4_000);
    assert_eq!(l.version(), 3, "the switch drops the held candles");
    l.frame("ETH", "4h", &grown, T0 + H4 + 4_001);
    l.frame("SOL", "4h", &grown, T0 + H4 + 4_002);
    assert_eq!(l.version(), 3, "nothing was held: nothing changed");
}

#[test]
fn splits_are_none_for_another_coins_data() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let fresh = inline_link(&src);
    assert!(fresh.splits(&o).iter().all(Option::is_none));
    let (mut l, runner) = held_link(&src);
    src.set_exchange("BTC", "4h", candles(&o, H4, 1.0));
    l.frame("BTC", "4h", &o, T0);
    runner.run_newest_first();
    l.frame("BTC", "4h", &o, T0 + 1);
    assert!(l.splits(&o).iter().all(|s| *s == Some((1.0, 1.0))));
    l.frame("ETH", "4h", &o, T0 + 2);
    assert_eq!(l.splits(&o), vec![None; 10]);
    l.frame("ETH", "1m", &o, T0 + 3);
    assert_eq!(l.splits(&o), vec![None; 10]);
}

#[test]
fn a_new_candle_is_fetched_at_once_then_every_3_s_five_times_then_every_60_s() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let mut l = loaded(&src, &o);
    let mut grown = o.clone();
    grown.push(T0);
    let t1 = T0 + H4;
    drive(&mut l, "BTC", "4h", &grown, t1, t1 + 200_000);
    let tail: Vec<i64> = src.call_times()[1..].iter().map(|t| t - t1).collect();
    assert_eq!(
        tail,
        [
            0, 3_000, 6_000, 9_000, 12_000, 15_000, 75_000, 135_000, 195_000
        ]
    );
    let c = &src.calls()[1];
    assert_eq!((c.from_ms, c.max_pages), (o[9], 1), "from the newest held");
    assert_eq!(
        (TAIL_RETRY_MS, TAIL_FAST_RETRIES, TAIL_SLOW_RETRY_MS),
        (3_000, 5, 60_000)
    );
    assert_eq!(l.status().next_try_ms, Some(t1 + 255_000));
    src.set_exchange("BTC", "4h", candles(&grown, H4, 1.0));
    drive(&mut l, "BTC", "4h", &grown, t1 + 200_000, t1 + 900_000);
    assert_eq!(src.count(), 1 + 10);
    let s = l.status();
    assert_eq!(
        (s.held, s.covered, s.wanted, s.newest_ms),
        (11, 11, 11, Some(T0))
    );
    assert_eq!(s.next_try_ms, None);
}

#[test]
fn a_later_new_candle_is_fetched_at_once_again() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let mut l = loaded(&src, &o);
    let mut grown = o.clone();
    grown.push(T0);
    drive(&mut l, "BTC", "4h", &grown, T0 + H4, T0 + H4 + 20_000);
    grown.push(T0 + H4);
    l.frame("BTC", "4h", &grown, T0 + 2 * H4);
    assert_eq!(src.calls().last().map(|c| c.now_ms), Some(T0 + 2 * H4));
}

#[test]
fn nothing_is_requested_once_every_candle_is_covered() {
    let src = FakeSource::new();
    let o = opens_4h(300);
    let mut l = loaded(&src, &o);
    for i in 0..1_000 {
        l.frame("BTC", "4h", &o, T0 + 2 + i * 1_000);
    }
    assert_eq!(src.count(), 1);
    let s = l.status();
    assert_eq!((s.covered, s.wanted, s.next_try_ms), (300, 300, None));
}

#[test]
fn a_candle_the_exchange_never_had_is_not_chased() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let mut gap = candles(&o, H4, 1.0);
    gap.remove(4);
    src.set_exchange("BTC", "4h", gap);
    let mut l = inline_link(&src);
    drive(&mut l, "BTC", "4h", &o, T0, T0 + 600_000);
    assert_eq!(src.count(), 1);
    let s = l.status();
    assert_eq!((s.held, s.covered, s.wanted), (9, 9, 9));
    assert_eq!(l.splits(&o)[4], None, "no split is made up");
}

#[test]
fn a_coin_listed_after_the_first_app_candle_is_not_asked_again() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    src.set_exchange("BTC", "4h", candles(&o[6..], H4, 1.0));
    let mut l = inline_link(&src);
    drive(&mut l, "BTC", "4h", &o, T0, T0 + 600_000);
    assert_eq!(src.count(), 1);
    let s = l.status();
    assert_eq!((s.held, s.covered, s.wanted), (4, 4, 4));
}

#[test]
fn older_history_is_fetched_when_the_app_loads_more() {
    let src = FakeSource::new();
    let all = opens_4h(100);
    src.set_exchange("BTC", "4h", candles(&all, H4, 1.0));
    let mut l = inline_link(&src);
    drive(&mut l, "BTC", "4h", &all[40..], T0, T0 + 1_000);
    drive(&mut l, "BTC", "4h", &all, T0 + 1_000, T0 + 600_000);
    let calls = src.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!((calls[1].from_ms, calls[1].max_pages), (all[0], 2));
    assert_eq!(l.status().held, 100);
    drive(&mut l, "BTC", "4h", &all[10..], T0 + 600_000, T0 + 700_000);
    assert_eq!(src.count(), 2, "a shorter view asks nothing");
}

#[test]
fn the_weekly_path_passes_the_week_opens() {
    let src = FakeSource::new();
    let first = (T0 / WEEK_MS - 11) * WEEK_MS;
    let o = opens(first, 10, WEEK_MS);
    let mut l = inline_link(&src);
    l.frame("BTC", "1w", &o, T0);
    let c = &src.calls()[0];
    assert_eq!(c.week_opens_ms, o);
    assert_eq!((c.from_ms, c.max_pages), (o[0], 2));
}

#[test]
fn the_weekly_tail_passes_the_week_opens() {
    let src = FakeSource::new();
    let first = (T0 / WEEK_MS - 11) * WEEK_MS;
    let all = opens(first, 11, WEEK_MS);
    src.set_exchange("BTC", "1w", candles(&all, WEEK_MS, 1.0));
    let mut l = inline_link(&src);
    l.frame("BTC", "1w", &all[..10], T0);
    l.frame("BTC", "1w", &all[..10], T0 + 1);
    assert_eq!(l.status().newest_ms, Some(all[9]), "a week the app lacks");
    l.frame("BTC", "1w", &all, T0 + 2);
    let c = &src.calls()[1];
    assert_eq!(c.week_opens_ms, all);
    assert_eq!((c.from_ms, c.max_pages), (all[9], 1));
    l.frame("BTC", "1w", &all, T0 + 3);
    assert_eq!(l.status().newest_ms, Some(all[10]));
}

#[test]
fn the_held_candles_are_capped_and_the_newest_kept() {
    let src = FakeSource::new();
    let (n, step) = (21_000, 1_000);
    let all = opens(T0 - n as i64 * MINUTE_MS, n, MINUTE_MS);
    src.set_exchange("BTC", "1m", candles(&all, MINUTE_MS, 1.0));
    let mut l = inline_link(&src);
    let mut shown = 12_000;
    while shown <= n {
        let now = all[shown - 1] + MINUTE_MS;
        drive(&mut l, "BTC", "1m", &all[..shown], now, now + 1_000);
        shown += step;
    }
    let s = l.status();
    assert_eq!(MAX_HELD_CANDLES, 20_000);
    assert_eq!(src.count(), 1 + 9, "one load and nine tails");
    assert_eq!(s.held, MAX_HELD_CANDLES);
    assert_eq!(
        (s.oldest_ms, s.newest_ms),
        (Some(all[1_000]), Some(all[n - 1]))
    );
    assert_eq!((s.covered, s.wanted), (20_000, 21_000));
    assert!(s.partial);
    let splits = l.splits(&all);
    assert_eq!((splits[999], splits[1_000]), (None, Some((1.0, 1.0))));
    drive(&mut l, "BTC", "1m", &all, T0 + 1_000, T0 + 600_000);
    assert_eq!(src.count(), 10, "the dropped candles are not asked again");
}

#[test]
fn at_most_three_jobs_are_outstanding_counting_abandoned_ones() {
    let src = FakeSource::new();
    let o = opens_4h(10);
    let (mut l, runner) = held_link(&src);
    for (i, coin) in ["BTC", "ETH", "SOL", "XRP"].into_iter().enumerate() {
        l.frame(coin, "4h", &o, T0 + i as i64);
    }
    assert_eq!(MAX_OUTSTANDING, 3);
    assert_eq!(runner.held(), 3);
    assert!(!l.status().in_flight);
    runner.run_newest_first();
    l.frame("XRP", "4h", &o, T0 + 10);
    assert_eq!(runner.held(), 1);
    assert_eq!(src.calls().iter().filter(|c| c.coin == "XRP").count(), 0);
    runner.run_newest_first();
    assert_eq!(
        src.calls().last().map(|c| c.coin.clone()),
        Some("XRP".into())
    );
}

#[test]
fn live_builds_without_a_request() {
    let l = HistoryLink::live();
    assert_eq!(l.version(), 0);
    assert_eq!(l.status().held, 0);
}
