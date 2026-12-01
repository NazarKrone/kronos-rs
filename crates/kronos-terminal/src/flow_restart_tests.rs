// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Where coverage restarts, how long minutes may wait for an exchange-time
//! witness, and the empty backlog. Uses the helpers of `flow_tests`: "12:00"
//! is `H12`, exchange times are `at(minute, ms)`, receive times are the
//! exchange time plus `LAG` unless a test says otherwise.

use super::*;

/// Covered from 12:01 with a buy of 7.0 at 12:02:05. With `long`, bbo traffic
/// runs to 12:03:10, so 12:02 is closed with the 7.0; otherwise it ends at
/// 12:02:10 and 12:02 is still pending. Then the socket goes quiet and idle
/// breaks coverage.
fn broken_after_a_trade_in_12_02(long: bool) -> (Recorder, i64) {
    let last_x = if long { at(3, 10_000) } else { at(2, 10_000) };
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![
            opening(),
            bbos(at(0, 30_000), last_x, 10_000),
            vec![frame(vec![buy(at(2, 5_000), 7.0)])],
        ]),
    );
    let quiet = last_x + LAG + SILENCE_MS;
    r.idle(quiet);
    assert_eq!(since(&r), None, "the silence broke coverage");
    (r, quiet)
}

#[test]
fn a_restart_from_an_older_input_never_counts_a_minute_whose_trades_were_dropped() {
    let (mut r, quiet) = broken_after_a_trade_in_12_02(false);
    // A delayed bbo stamped 12:01:30 is the next input. This connection has
    // already heard 12:02:10, so the new first minute is 12:03.
    play(&mut r, &[Ev::Bbo(quiet + 100, at(1, 30_000))]);
    assert_eq!(since(&r), Some(at(3, 0)));
    play(&mut r, &bbos(at(2, 52_000), at(4, 10_000), 10_000));
    assert_eq!(flow(&r, 2), None, "the 7.0 was heard and dropped");
    assert_eq!(flow(&r, 3), Some((0.0, 0.0)));
}

#[test]
fn a_restart_from_an_older_input_never_overwrites_a_closed_minute() {
    let (mut r, quiet) = broken_after_a_trade_in_12_02(true);
    assert_eq!(flow(&r, 2), Some((7.0, 0.0)), "closed before the silence");
    play(&mut r, &[Ev::Bbo(quiet + 100, at(1, 30_000))]);
    assert_eq!(since(&r), Some(at(4, 0)), "the minute after 12:03:10");
    play(&mut r, &bbos(at(3, 52_000), at(5, 10_000), 10_000));
    assert_eq!(flow(&r, 2), Some((7.0, 0.0)), "unchanged");
    assert_eq!(flow(&r, 3), None, "pending at the silence");
    assert_eq!(flow(&r, 4), Some((0.0, 0.0)));
}

#[test]
fn the_first_start_counts_from_the_newest_backlog_trade() {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &[
            Ev::Conn(at(0, 59_000)),
            Ev::Ack(at(0, 59_100)),
            Ev::Trades(at(1, 400), vec![buy(at(1, 200), 1.0)]),
            // The quote snapshot, then a live quote stamped before the backlog.
            Ev::Bbo(at(1, 500), at(1, 300)),
            Ev::Bbo(at(1, 600), at(0, 59_990)),
        ],
    );
    assert_eq!(since(&r), Some(at(2, 0)), "12:01:00.2 was heard");
    play(&mut r, &bbos(at(1, 10_000), at(3, 10_000), 10_000));
    assert_eq!(flow(&r, 1), None);
    assert_eq!(flow(&r, 2), Some((0.0, 0.0)));
}

#[test]
fn an_unreadable_frame_still_counts_as_heard_for_the_restart() {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![opening(), bbos(at(0, 30_000), at(2, 10_000), 10_000)]),
    );
    let bad = vec![buy(at(2, 15_000), 2.0), sell(at(2, 15_000), f64::NAN)];
    play(&mut r, &[Ev::Trades(at(2, 15_200), bad)]);
    assert_eq!(since(&r), None);
    play(&mut r, &[Ev::Bbo(at(2, 15_300), at(1, 59_000))]);
    assert_eq!(since(&r), Some(at(3, 0)), "not 12:02, which held the frame");
}

// T9 ------------------------------------------------------------------------

#[test]
fn t9_a_trade_for_a_minute_stored_before_the_first_minute_is_ignored() {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![
            opening(),
            bbos(at(0, 30_000), at(2, 10_000), 10_000),
            vec![frame(vec![buy(at(1, 10_000), 1.0)])],
        ]),
    );
    assert_eq!(flow(&r, 1), Some((1.0, 0.0)));
    r.idle(at(2, 10_000) + LAG + SILENCE_MS);
    play(&mut r, &[Ev::Bbo(at(2, 55_000), at(2, 54_800))]);
    assert_eq!(since(&r), Some(at(3, 0)));
    let unsaved = r.store().unsaved_len();
    let old = vec![sell(at(1, 30_000), 9.0), buy(at(2, 55_000), 0.1)];
    play(&mut r, &[Ev::Trades(at(2, 55_200), old)]);
    assert_eq!(
        flow(&r, 1),
        Some((1.0, 0.0)),
        "a stored minute is never added to"
    );
    assert_eq!(r.status().late_trades, 0);
    assert_eq!(r.store().unsaved_len(), unsaved);
}

// T10: how long minutes may wait for an exchange-time witness ---------------

#[test]
fn t10_a_long_wait_with_only_pongs_never_closes_minutes_as_zeros() {
    let mut r = anomaly_base();
    jump(&mut r, 9 * M, 9 * M);
    assert_eq!(since(&r), None, "nine minutes without a trade or a quote");
    assert!(stored(&r).is_empty(), "12:01 was pending and is dropped");
}

#[test]
fn t10_the_witness_gap_limit_both_sides() {
    let wait = WITNESS_GAP_MS;
    let mut ok = anomaly_base();
    jump(&mut ok, wait - 1, wait - 1);
    assert_eq!(since(&ok), Some(at(1, 0)), "one millisecond short");
    assert_eq!(flow(&ok, 1), Some((1.0, 0.0)));
    assert_eq!(flow(&ok, 2), Some((0.0, 0.0)));
    let mut bad = anomaly_base();
    jump(&mut bad, wait, wait);
    assert_eq!(since(&bad), None, "at the limit: break");
    assert!(stored(&bad).is_empty());
}

#[test]
fn t10_idle_ends_a_coverage_that_pongs_alone_keep_alive() {
    let mut r = anomaly_base();
    let last_witness = at(1, 30_000) + LAG;
    let pongs: Vec<Ev> = (1..=11)
        .map(|k| Ev::Alive(last_witness + k * 20_000))
        .collect();
    play(&mut r, &pongs);
    r.idle(last_witness + WITNESS_GAP_MS - 1);
    assert_eq!(since(&r), Some(at(1, 0)));
    r.idle(last_witness + WITNESS_GAP_MS);
    assert_eq!(since(&r), None);
    assert!(stored(&r).is_empty());
}

// The empty backlog ------------------------------------------------------------

#[test]
fn an_empty_backlog_frame_lets_the_next_live_input_start_coverage() {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &[
            Ev::Conn(at(0, 29_000)),
            Ev::Ack(at(0, 29_100)),
            Ev::Trades(at(0, 29_200), vec![]),
        ],
    );
    play(&mut r, &bbos(at(0, 30_000), at(2, 10_000), 10_000));
    assert_eq!(since(&r), Some(at(1, 0)), "the second quote starts it");
    assert_eq!(flow(&r, 1), Some((0.0, 0.0)));
    // The next trades frame is live, not a second backlog.
    play(&mut r, &[frame(vec![sell(at(2, 15_000), 3.0)])]);
    play(&mut r, &bbos(at(2, 20_000), at(3, 10_000), 10_000));
    assert_eq!(flow(&r, 2), Some((0.0, 3.0)));
}

#[test]
fn a_coin_switch_with_nothing_recorded_says_nothing_about_the_cache_folder() {
    let mut r = Recorder::open("BTC", None);
    assert!(r.flush_all(0).is_empty(), "nothing to save");
    play(&mut r, &t1_before());
    play(&mut r, &t1_after());
    assert!(!r.flush_all(0).is_empty(), "minutes stored and no folder");
}
