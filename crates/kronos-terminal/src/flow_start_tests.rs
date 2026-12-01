// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Where coverage may start, and the far-behind rule. Every time is explicit
//! milliseconds: exchange times use `at(minute, ms)` with "12:00" = `H12`;
//! receive times run on an unrelated local clock.

use super::*;

const M: i64 = MINUTE_MS;
const H12: i64 = 1_764_000_000_000;
/// Local clock at 12:01:06.0 exchange time. Unrelated to exchange time on purpose.
const L: i64 = 5_000_000;

fn at(minute: i64, ms: i64) -> i64 {
    H12 + minute * M + ms
}

/// Receive stamp of a message with exchange time `x`, 100 ms delivery delay.
fn recv(x: i64) -> i64 {
    L + (x - at(1, 6_000)) + 100
}

fn tr(time_ms: i64, sz: f64, buy: bool) -> TradeIn {
    TradeIn {
        time_ms,
        sz,
        buy,
        px: 59_000.0,
    }
}

fn flow(r: &Recorder, minute: i64) -> Option<(f64, f64)> {
    r.candle_flow(at(minute, 0), M)
}

fn since(r: &Recorder) -> Option<i64> {
    r.status().recording_since_ms
}

/// Connect and ack, then the backlog frame (read 11.3 s after connecting)
/// whose newest trade is 12:00:55.0. The server subscription began about
/// 12:01:06, so trades from 12:00:55 to 12:01:06 reached neither stream.
fn connect_with_old_backlog(r: &mut Recorder) {
    r.connected(L - 11_300);
    r.trades_ack(L - 11_200);
    r.trades(
        L,
        &[tr(at(0, 50_000), 1.0, true), tr(at(0, 55_000), 1.0, false)],
    );
}

/// bbo every 5 s, exchange times `from..=to`.
fn bbos(r: &mut Recorder, from: i64, to: i64) {
    for x in (from..=to).step_by(5_000) {
        r.bbo(recv(x), x);
    }
}

#[test]
fn p1_an_old_backlog_never_starts_coverage() {
    let mut r = Recorder::new("BTC");
    connect_with_old_backlog(&mut r);
    // The first bbo after the ack is a snapshot; live trades start at 12:01:06.5.
    r.bbo(recv(at(1, 6_000)), at(1, 6_000));
    r.trades(recv(at(1, 6_500)), &[tr(at(1, 6_500), 1.0, true)]);
    r.trades(recv(at(1, 30_000)), &[tr(at(1, 30_000), 2.0, false)]);
    bbos(&mut r, at(1, 35_000), at(2, 5_000));
    r.trades(recv(at(2, 10_000)), &[tr(at(2, 10_000), 4.0, true)]);
    bbos(&mut r, at(2, 15_000), at(3, 5_000));
    assert_eq!(
        since(&r),
        Some(at(2, 0)),
        "the minute after the first live trade"
    );
    assert_eq!(flow(&r, 1), None, "12:01:00 to 12:01:06 was never observed");
    assert_eq!(flow(&r, 2), Some((4.0, 0.0)));
    assert_eq!(
        r.candle_flow(at(0, 0), 5 * M),
        None,
        "nor any candle holding it"
    );
}

#[test]
fn p1_the_first_bbo_after_the_ack_never_starts_coverage() {
    let mut r = Recorder::new("BTC");
    connect_with_old_backlog(&mut r);
    // A stale quote snapshot stamped 12:00:58, then live quotes from 12:01:07.
    r.bbo(recv(at(1, 6_000)), at(0, 58_000));
    assert_eq!(since(&r), None, "a snapshot proves nothing about the start");
    bbos(&mut r, at(1, 7_000), at(3, 7_000));
    assert_eq!(since(&r), Some(at(2, 0)));
    assert_eq!(flow(&r, 1), None);
    assert_eq!(flow(&r, 2), Some((0.0, 0.0)));
}

#[test]
fn p1_a_repeated_trades_ack_starts_over_and_its_backlog_is_not_counted_twice() {
    let mut r = Recorder::new("BTC");
    connect_with_old_backlog(&mut r);
    bbos(&mut r, at(1, 6_000), at(2, 30_000));
    let live = [tr(at(2, 20_000), 3.0, true)];
    // Delivered after the 12:02:30 quote, so its receive stamp is later too.
    r.trades(recv(at(2, 30_000)) + 50, &live);
    assert_eq!(since(&r), Some(at(2, 0)));
    r.trades_ack(recv(at(2, 31_000)));
    assert_eq!(since(&r), None, "a new subscription: pending 12:02 dropped");
    // Its backlog repeats the 12:02:20 trade; it must not restart coverage.
    r.trades(recv(at(2, 32_000)), &live);
    assert_eq!(since(&r), None);
    bbos(&mut r, at(2, 35_000), at(2, 50_000));
    assert_eq!(since(&r), None, "after a repeated ack quotes start nothing");
    r.trades(recv(at(2, 52_000)), &[tr(at(2, 52_000), 1.0, false)]);
    assert_eq!(since(&r), Some(at(3, 0)), "the first live trade does");
    bbos(&mut r, at(2, 55_000), at(4, 5_000));
    assert_eq!(flow(&r, 2), None);
    assert_eq!(flow(&r, 3), Some((0.0, 0.0)));
}

/// Model seed 905. The trades stream is acked again at 12:03:00.15 with a
/// stale backlog. Quotes stamped 12:02:59.1 and 12:02:59.2 still arrive after
/// it, because the bbo subscription was not renewed. The newest time heard is
/// 12:02:59.9, so a quote restarting coverage would count 12:03, a minute the
/// new subscription only saw from 12:03:00.1 on.
#[test]
fn p1_after_a_repeated_ack_a_lagging_quote_never_starts_coverage_in_the_ack_minute() {
    let mut r = Recorder::new("BTC");
    connect_with_old_backlog(&mut r);
    bbos(&mut r, at(1, 6_000), at(2, 55_000));
    r.trades(recv(at(2, 59_900)), &[tr(at(2, 59_900), 2.0, true)]);
    assert_eq!(since(&r), Some(at(2, 0)));
    r.trades_ack(recv(at(3, 150)));
    r.trades(recv(at(3, 300)), &[tr(at(2, 48_000), 1.0, true)]);
    r.bbo(recv(at(3, 400)), at(2, 59_092));
    r.bbo(recv(at(3, 450)), at(2, 59_181));
    assert_eq!(since(&r), None, "quotes older than the new subscription");
    r.trades(recv(at(3, 600)), &[tr(at(3, 538), 5.0, false)]);
    assert_eq!(since(&r), Some(at(4, 0)), "the minute after the live trade");
    bbos(&mut r, at(3, 5_000), at(5, 5_000));
    assert_eq!(flow(&r, 3), None, "the minute of the repeated ack");
    assert_eq!(flow(&r, 4), Some((0.0, 0.0)));
}

#[test]
fn p2_a_bogus_far_future_start_is_ended_by_the_next_honest_input() {
    let mut r = Recorder::new("BTC");
    connect_with_old_backlog(&mut r);
    let day = 24 * 60 * M;
    r.trades(recv(at(1, 6_000)), &[tr(at(1, 6_000) + day, 1.0, true)]);
    assert_eq!(since(&r), Some(at(2, 0) + day), "the bogus time started it");
    bbos(&mut r, at(1, 10_000), at(1, 10_000));
    assert_eq!(since(&r), None, "a day behind the watermark: break");
    bbos(&mut r, at(1, 15_000), at(2, 15_000));
    r.trades(recv(at(2, 20_000)), &[tr(at(2, 20_000), 2.0, false)]);
    bbos(&mut r, at(2, 25_000), at(3, 5_000));
    assert_eq!(since(&r), Some(at(2, 0)));
    assert_eq!(flow(&r, 2), Some((0.0, 2.0)), "recording resumed");
}

/// Covered from 12:02 with the watermark at 12:12:00, then a quote `behind`
/// ms older than the watermark.
fn behind_case(behind: i64) -> Recorder {
    let mut r = Recorder::new("BTC");
    connect_with_old_backlog(&mut r);
    bbos(&mut r, at(1, 10_000), at(12, 0));
    assert_eq!(since(&r), Some(at(2, 0)));
    r.bbo(recv(at(12, 0)) + 100, at(12, 0) - behind);
    r
}

#[test]
fn p2_the_far_behind_threshold_is_ten_minutes() {
    let ok = behind_case(MAX_BEHIND_MS);
    assert_eq!(since(&ok), Some(at(2, 0)), "exactly ten minutes: kept");
    let bad = behind_case(MAX_BEHIND_MS + 1);
    assert_eq!(since(&bad), None, "one millisecond more: break");
    assert_eq!(flow(&bad, 2), Some((0.0, 0.0)), "closed minutes stay");
}

/// Covered from 12:02 with the watermark at 12:14:00, then one frame whose
/// newest trade is current and whose oldest is `behind` ms older than the
/// watermark.
fn behind_in_frame_case(behind: i64) -> Recorder {
    let mut r = Recorder::new("BTC");
    connect_with_old_backlog(&mut r);
    bbos(&mut r, at(1, 10_000), at(14, 0));
    assert_eq!(since(&r), Some(at(2, 0)));
    let old = tr(at(14, 0) - behind, 5.0, true);
    r.trades(recv(at(14, 500)), &[old, tr(at(14, 500), 1.0, true)]);
    r
}

#[test]
fn p2_the_far_behind_rule_checks_every_trade_of_a_frame() {
    let ok = behind_in_frame_case(MAX_BEHIND_MS);
    assert_eq!(since(&ok), Some(at(2, 0)), "exactly ten minutes: kept");
    assert_eq!(flow(&ok, 4), Some((5.0, 0.0)), "a late trade amends");
    let bad = behind_in_frame_case(MAX_BEHIND_MS + 1);
    assert_eq!(since(&bad), None, "one millisecond more: break");
    assert_eq!(flow(&bad, 3), Some((0.0, 0.0)), "never added to");
    assert_eq!(bad.status().late_trades, 0);
}
