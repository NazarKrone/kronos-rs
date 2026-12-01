// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Scenario tests of the recorder. Every time is explicit milliseconds. "12:00"
//! is `H12`; exchange times use `at(minute, ms)`, and receive times are the
//! exchange time plus a small delivery delay unless a test says otherwise.

use super::*;

const M: i64 = MINUTE_MS;
/// Called 12:00:00 in the comments. Aligned to the minute, 5 minutes and 4 hours.
const H12: i64 = 1_764_000_000_000;
/// Delivery delay from exchange stamp to the socket read, for receive stamps.
const LAG: i64 = 200;
/// Trade price of the scenarios.
const PX: f64 = 59_000.0;

fn at(minute: i64, ms: i64) -> i64 {
    H12 + minute * M + ms
}

#[derive(Clone, Debug)]
enum Ev {
    Conn(i64),
    Ack(i64),
    Trades(i64, Vec<TradeIn>),
    Bbo(i64, i64),
    Alive(i64),
    /// The local time only orders the event; `disconnected` takes none.
    Disc(i64),
}

impl Ev {
    fn local(&self) -> i64 {
        match self {
            Ev::Conn(t) | Ev::Ack(t) | Ev::Trades(t, _) | Ev::Bbo(t, _) => *t,
            Ev::Alive(t) | Ev::Disc(t) => *t,
        }
    }

    /// The same event with every local time moved by `by`; exchange times stay.
    fn shifted(&self, by: i64) -> Ev {
        match self.clone() {
            Ev::Conn(t) => Ev::Conn(t + by),
            Ev::Ack(t) => Ev::Ack(t + by),
            Ev::Trades(t, v) => Ev::Trades(t + by, v),
            Ev::Bbo(t, x) => Ev::Bbo(t + by, x),
            Ev::Alive(t) => Ev::Alive(t + by),
            Ev::Disc(t) => Ev::Disc(t + by),
        }
    }
}

fn play(r: &mut Recorder, evs: &[Ev]) {
    for e in evs {
        match e {
            Ev::Conn(t) => r.connected(*t),
            Ev::Ack(t) => r.trades_ack(*t),
            Ev::Trades(t, v) => r.trades(*t, v),
            Ev::Bbo(t, x) => r.bbo(*t, *x),
            Ev::Alive(t) => r.alive(*t),
            Ev::Disc(_) => r.disconnected(),
        }
    }
}

/// Events in receive order (stable for equal times).
fn sorted(parts: Vec<Vec<Ev>>) -> Vec<Ev> {
    let mut all: Vec<Ev> = parts.into_iter().flatten().collect();
    all.sort_by_key(Ev::local);
    all
}

fn buy(t: i64, sz: f64) -> TradeIn {
    TradeIn {
        time_ms: t,
        sz,
        buy: true,
        px: PX,
    }
}

fn sell(t: i64, sz: f64) -> TradeIn {
    TradeIn {
        time_ms: t,
        sz,
        buy: false,
        px: PX,
    }
}

/// One trades frame, received `LAG` after its newest trade.
fn frame(trades: Vec<TradeIn>) -> Ev {
    let x = trades.iter().map(|t| t.time_ms).max().unwrap();
    Ev::Trades(x + LAG, trades)
}

/// bbo messages with exchange times `from..=to`, every `every` ms.
fn bbos(from: i64, to: i64, every: i64) -> Vec<Ev> {
    (0..=(to - from) / every)
        .map(|k| from + k * every)
        .map(|x| Ev::Bbo(x + LAG, x))
        .collect()
}

/// Pongs (local time) every 20 s in `[from, to]`.
fn pongs(from: i64, to: i64) -> Vec<Ev> {
    (0..=(to - from) / 20_000)
        .map(|k| Ev::Alive(from + k * 20_000))
        .collect()
}

/// Connect at 12:00:29, ack, then the backlog frame (received 12:00:30.1)
/// with recent past trades up to 12:00:20.5: the first minute is 12:01.
fn opening() -> Vec<Ev> {
    vec![
        Ev::Conn(at(0, 29_000)),
        Ev::Ack(at(0, 29_100)),
        Ev::Trades(
            at(0, 30_100),
            vec![buy(at(0, 10_000), 1.0), sell(at(0, 20_500), 2.0)],
        ),
    ]
}

fn flow(r: &Recorder, minute: i64) -> Option<(f64, f64)> {
    r.candle_flow(at(minute, 0), M)
}

fn stored(r: &Recorder) -> Vec<Minute> {
    r.store().minutes().to_vec()
}

fn since(r: &Recorder) -> Option<i64> {
    r.status().recording_since_ms
}

// T1 ------------------------------------------------------------------------

/// Up to (not including) the bbo at 12:03:02.5.
fn t1_before() -> Vec<Ev> {
    sorted(vec![
        opening(),
        vec![
            frame(vec![buy(at(0, 30_000), 4.0)]),
            frame(vec![sell(at(0, 59_000), 8.0)]),
            frame(vec![buy(at(1, 5_000), 1.5)]),
            frame(vec![sell(at(1, 59_500), 0.5)]),
            frame(vec![buy(at(2, 1_000), 3.0)]),
            frame(vec![sell(at(2, 1_500), 1.0)]),
        ],
        pongs(at(0, 49_000), at(3, 1_000)),
    ])
}

fn t1_after() -> Vec<Ev> {
    vec![Ev::Bbo(at(3, 2_500) + LAG, at(3, 2_500))]
}

#[test]
fn t1_coverage_starts_the_minute_after_the_backlog_and_bbo_closes() {
    let mut r = Recorder::new("BTC");
    play(&mut r, &t1_before());
    assert_eq!(since(&r), Some(at(1, 0)), "first minute 12:01");
    assert!(stored(&r).is_empty(), "no exchange time past 12:02:02 yet");
    play(&mut r, &t1_after());
    assert_eq!(flow(&r, 0), None, "12:00:30 and 12:00:59 not recorded");
    assert_eq!(flow(&r, 1), Some((1.5, 0.5)));
    assert_eq!(flow(&r, 2), Some((3.0, 1.0)));
    assert_eq!(flow(&r, 3), None, "12:03 still open");
    assert_eq!(stored(&r).len(), 2);
}

#[test]
fn a_minute_closes_exactly_at_its_end_plus_the_grace() {
    let mut r = Recorder::new("BTC");
    play(&mut r, &t1_before());
    let edge = at(3, GRACE_MS);
    play(&mut r, &[Ev::Bbo(edge - 1 + LAG, edge - 1)]);
    assert_eq!(flow(&r, 1), Some((1.5, 0.5)));
    assert_eq!(flow(&r, 2), None, "one millisecond short");
    play(&mut r, &[Ev::Bbo(edge + LAG, edge)]);
    assert_eq!(flow(&r, 2), Some((3.0, 1.0)));
}

// T2 ------------------------------------------------------------------------

#[test]
fn t2_without_a_trades_ack_nothing_is_ever_recorded() {
    let mut evs = vec![Ev::Conn(at(0, 0))];
    for k in 0..120 {
        let x = at(0, k * 5_000);
        evs.push(Ev::Alive(x + 50)); // candle frame
        evs.push(Ev::Bbo(x + 100, x));
        evs.push(Ev::Trades(x + 150, vec![buy(x, 1.0), sell(x + 1, 1.0)]));
    }
    evs.extend(pongs(at(0, 0), at(10, 0)));
    let evs = sorted(vec![evs]);
    let mut r = Recorder::new("BTC");
    play(&mut r, &evs);
    r.idle(at(10, 1_000));
    assert!(stored(&r).is_empty());
    assert_eq!(since(&r), None);
    assert_eq!(r.forming(at(5, 0), 5 * M), None);
}

// T3 ------------------------------------------------------------------------

#[test]
fn t3_a_skewed_local_clock_changes_nothing() {
    let mut plain = Recorder::new("BTC");
    play(&mut plain, &t1_before());
    play(&mut plain, &t1_after());
    for by in [30_000, -30_000, 3 * 3_600_000] {
        let mut r = Recorder::new("BTC");
        let shift = |v: Vec<Ev>| v.iter().map(|e| e.shifted(by)).collect::<Vec<_>>();
        play(&mut r, &shift(t1_before()));
        assert!(stored(&r).is_empty(), "shift {by}");
        play(&mut r, &shift(t1_after()));
        assert_eq!(stored(&r), stored(&plain), "shift {by}");
        assert_eq!(r.status(), plain.status(), "shift {by}");
    }
}

// T4 ------------------------------------------------------------------------

#[test]
fn t4_a_quiet_minute_with_bbo_traffic_is_stored_as_zero() {
    let evs = sorted(vec![
        opening(),
        bbos(at(0, 30_000), at(3, 10_000), 10_000),
        vec![frame(vec![buy(at(1, 12_000), 2.0)])],
    ]);
    let mut r = Recorder::new("BTC");
    play(&mut r, &evs);
    assert_eq!(flow(&r, 1), Some((2.0, 0.0)));
    assert_eq!(flow(&r, 2), Some((0.0, 0.0)));
}

#[test]
fn t4_without_an_exchange_time_witness_minutes_wait_and_then_close_as_zeros() {
    let evs = sorted(vec![
        opening(),
        bbos(at(0, 30_000), at(1, 50_000), 10_000),
        vec![frame(vec![sell(at(1, 59_000), 3.0)])],
        // Only pongs from here, every 30 s.
        (0..6)
            .map(|k| Ev::Alive(at(2, 20_000) + k * 30_000))
            .collect(),
    ]);
    let mut r = Recorder::new("BTC");
    play(&mut r, &evs);
    r.idle(at(5, 0));
    assert_eq!(since(&r), Some(at(1, 0)), "the pongs kept it alive");
    assert_eq!(flow(&r, 1), None, "exchange time stuck at 12:01:59");
    assert_eq!(flow(&r, 2), None);
    play(&mut r, &[Ev::Bbo(at(5, 3_000) + LAG, at(5, 3_000))]);
    assert_eq!(flow(&r, 1), Some((0.0, 3.0)));
    for minute in 2..=4 {
        assert_eq!(flow(&r, minute), Some((0.0, 0.0)), "minute {minute}");
    }
    assert_eq!(flow(&r, 5), None);
}

// T5 ------------------------------------------------------------------------

/// Covered from 12:01, a trade at 12:02:05, last input received 12:02:10.2,
/// then the next bbo after `gap` ms of receive silence, then normal traffic.
fn silence_case(gap: i64) -> Recorder {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![
            opening(),
            bbos(at(0, 30_000), at(2, 10_000), 10_000),
            vec![frame(vec![buy(at(2, 5_000), 7.0)])],
        ]),
    );
    let recv = at(2, 10_000) + LAG + gap;
    let x = recv - LAG;
    play(&mut r, &[Ev::Bbo(recv, x)]);
    play(&mut r, &bbos(x + 10_000, at(4, 10_000), 10_000));
    r
}

#[test]
fn t5_a_receive_gap_just_under_the_silence_limit_keeps_coverage() {
    let r = silence_case(39_900);
    assert_eq!(since(&r), Some(at(1, 0)));
    assert_eq!(flow(&r, 1), Some((0.0, 0.0)));
    assert_eq!(flow(&r, 2), Some((7.0, 0.0)));
    assert_eq!(flow(&r, 3), Some((0.0, 0.0)));
}

#[test]
fn t5_a_receive_gap_at_the_silence_limit_breaks_and_restarts_after_the_next_input() {
    let r = silence_case(SILENCE_MS);
    assert_eq!(flow(&r, 1), Some((0.0, 0.0)), "closed before the silence");
    assert_eq!(
        flow(&r, 2),
        None,
        "the minute of the silence is never stored"
    );
    assert_eq!(since(&r), Some(at(3, 0)), "restart: minute after 12:02:50");
    assert_eq!(flow(&r, 3), Some((0.0, 0.0)));
}

// T6 ------------------------------------------------------------------------

#[test]
fn t6_a_socket_that_goes_quiet_is_caught_by_idle() {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![opening(), bbos(at(0, 30_000), at(1, 30_000), 10_000)]),
    );
    let last = at(1, 30_000) + LAG;
    r.idle(last + SILENCE_MS - 1);
    assert_eq!(since(&r), Some(at(1, 0)));
    r.idle(last + 41_000);
    assert_eq!(since(&r), None, "break");
    assert!(stored(&r).is_empty(), "12:01 was pending and is dropped");
}

/// 90 s of bbo 0.1 s apart and a trade every second, starting 12:00:40.
fn busy_queue() -> Vec<Ev> {
    let from = at(0, 40_000);
    let mut v = bbos(from, from + 90_000, 100);
    for k in 0..90 {
        let t = from + k * 1_000 + 50;
        let tr = if k % 2 == 0 {
            buy(t, 0.25)
        } else {
            sell(t, 0.5)
        };
        v.push(Ev::Trades(t + LAG, vec![tr]));
    }
    sorted(vec![v])
}

#[test]
fn t6_a_ui_stall_breaks_nothing_because_every_message_has_its_own_stamp() {
    let start = sorted(vec![opening()]);
    let queue = busy_queue();
    let mut steady = Recorder::new("BTC");
    play(&mut steady, &start);
    for e in &queue {
        play(&mut steady, std::slice::from_ref(e));
        steady.idle(e.local() + 5);
    }
    let mut stalled = Recorder::new("BTC");
    play(&mut stalled, &start);
    stalled.idle(start.last().unwrap().local() + 5);
    // No frame for 90 s, then the whole queue at once, then one idle.
    play(&mut stalled, &queue);
    stalled.idle(queue.last().unwrap().local() + 5);
    assert_eq!(since(&stalled), Some(at(1, 0)), "no break");
    assert_eq!(stored(&stalled), stored(&steady));
    assert_eq!(flow(&stalled, 1), Some((7.5, 15.0)));
}

// T7 ------------------------------------------------------------------------

#[test]
fn t7_a_ui_stall_on_top_of_a_dead_socket_still_breaks() {
    let mut r = Recorder::new("BTC");
    let start = vec![
        Ev::Conn(at(-1, 29_000)),
        Ev::Ack(at(-1, 29_100)),
        Ev::Trades(at(-1, 30_100), vec![buy(at(-1, 20_000), 1.0)]),
    ];
    play(
        &mut r,
        &sorted(vec![
            start,
            bbos(at(-1, 30_300), at(0, 50_300), 10_000),
            vec![frame(vec![buy(at(0, 15_000), 2.0)])],
        ]),
    );
    assert_eq!(since(&r), Some(at(0, 0)), "12:00 would count");
    r.idle(at(1, 25_000));
    assert_eq!(since(&r), Some(at(0, 0)), "34.5 s: not yet");
    r.idle(at(1, 31_000));
    assert_eq!(since(&r), None, "40.5 s: break");
    play(&mut r, &bbos(at(1, 40_000), at(3, 10_000), 10_000));
    assert_eq!(flow(&r, 0), None, "12:00 is never stored");
    assert_eq!(flow(&r, 1), None);
    assert_eq!(since(&r), Some(at(2, 0)));
    assert_eq!(flow(&r, 2), Some((0.0, 0.0)));
}

// T8 ------------------------------------------------------------------------

#[test]
fn t8_the_minutes_of_a_disconnect_and_of_the_reconnect_are_not_stored() {
    let first = sorted(vec![
        opening(),
        bbos(at(0, 30_000), at(2, 30_000), 10_000),
        vec![
            frame(vec![buy(at(1, 30_000), 1.0)]),
            frame(vec![buy(at(2, 20_000), 2.0)]),
        ],
    ]);
    let second = sorted(vec![
        vec![
            Ev::Conn(at(3, 10_000)),
            Ev::Ack(at(3, 10_100)),
            Ev::Trades(
                at(3, 10_500),
                vec![sell(at(2, 59_000), 4.0), sell(at(3, 9_000), 4.0)],
            ),
            frame(vec![buy(at(3, 30_000), 8.0)]),
            frame(vec![sell(at(4, 30_000), 0.5)]),
        ],
        bbos(at(3, 11_000), at(5, 15_000), 10_000),
    ]);
    let mut r = Recorder::new("BTC");
    play(&mut r, &first);
    play(&mut r, &[Ev::Disc(at(2, 30_500))]);
    assert_eq!(since(&r), None);
    play(&mut r, &second);
    assert_eq!(flow(&r, 1), Some((1.0, 0.0)));
    assert_eq!(flow(&r, 2), None, "minute of the disconnect");
    assert_eq!(flow(&r, 3), None, "minute of the reconnect");
    assert_eq!(flow(&r, 4), Some((0.0, 0.5)));
}

// T9 ------------------------------------------------------------------------

fn tmp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kronos-flow-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn t9_late_trades_amend_their_closed_minute_and_are_saved_once() {
    let dir = tmp_dir("late");
    let mut r = Recorder::open("BTC", Some(&dir));
    let evs = sorted(vec![
        opening(),
        bbos(at(0, 30_000), at(2, 10_000), 10_000),
        vec![frame(vec![buy(at(1, 10_000), 1.0)])],
    ]);
    play(&mut r, &evs);
    assert_eq!(flow(&r, 1), Some((1.0, 0.0)));
    assert!(r.flush_at(0).is_empty());
    let one = Ev::Trades(at(2, 10_300), vec![sell(at(1, 59_900), 0.5)]);
    play(&mut r, &[one]);
    assert_eq!(flow(&r, 1), Some((1.0, 0.5)));
    assert_eq!(r.status().late_trades, 1);
    assert!(r.flush_at(0).is_empty());
    let mut many: Vec<TradeIn> = (0..50).map(|k| buy(at(1, 30_000 + k), 0.5)).collect();
    many.push(sell(at(0, 40_000), 9.0)); // before the first minute: ignored
    many.push(buy(at(2, 9_000), 2.0)); // the open minute
    play(&mut r, &[Ev::Trades(at(2, 10_400), many)]);
    assert_eq!(flow(&r, 1), Some((26.0, 0.5)));
    assert_eq!(r.status().late_trades, 51);
    assert_eq!(r.store().unsaved_len(), 1, "one save for 50 late trades");
    assert!(r.flush_at(0).is_empty());
    let back = Recorder::open("BTC", Some(&dir));
    assert_eq!(flow(&back, 1), Some((26.0, 0.5)), "the last line wins");
    assert_eq!(flow(&back, 0), None);
    let _ = std::fs::remove_dir_all(&dir);
}

// T10 -----------------------------------------------------------------------

/// Covered from 12:01, a trade in 12:01, exchange watermark 12:01:30 received
/// at 12:01:30.2.
fn anomaly_base() -> Recorder {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![
            opening(),
            bbos(at(0, 30_000), at(1, 30_000), 10_000),
            vec![frame(vec![buy(at(1, 5_000), 1.0)])],
        ]),
    );
    r
}

/// A bbo `jump` ms ahead of the watermark, received `waited` ms after the
/// input that set it, with pongs in between so the socket stays proven alive.
fn jump(r: &mut Recorder, jump: i64, waited: i64) {
    let base = at(1, 30_000) + LAG;
    let alive: Vec<Ev> = (1..=waited / 20_000)
        .map(|k| Ev::Alive(base + k * 20_000))
        .collect();
    play(r, &alive);
    play(r, &[Ev::Bbo(base + waited, at(1, 30_000) + jump)]);
}

#[test]
fn t10_an_exchange_time_eleven_minutes_ahead_breaks_coverage() {
    for waited in [100, 11 * M] {
        let mut r = anomaly_base();
        jump(&mut r, 11 * M, waited);
        assert_eq!(since(&r), None, "waited {waited}");
        assert!(stored(&r).is_empty(), "nothing new stored, waited {waited}");
        // The anomalous input does not start the next coverage: the next one does.
        let next = at(1, 30_000) + LAG + waited + 100;
        play(&mut r, &[Ev::Bbo(next, at(1, 40_000))]);
        assert_eq!(since(&r), Some(at(2, 0)), "waited {waited}");
    }
}

/// The same jump after nine minutes of pongs alone also breaks: see
/// `t10_a_long_wait_with_only_pongs_never_closes_minutes_as_zeros`.
#[test]
fn t10_a_nine_minute_jump_while_the_stream_is_alive_breaks() {
    let mut r = anomaly_base();
    jump(&mut r, 9 * M, 100);
    assert_eq!(since(&r), None, "stamps jumped while the stream was alive");
    assert!(stored(&r).is_empty());
}

#[test]
fn t10_the_jump_threshold_is_receive_time_plus_the_slack() {
    let mut ok = anomaly_base();
    jump(&mut ok, 10_000 + JUMP_SLACK_MS, 10_000);
    assert_eq!(since(&ok), Some(at(1, 0)), "at the threshold");
    assert_eq!(flow(&ok, 1), Some((1.0, 0.0)));
    assert_eq!(flow(&ok, 2), Some((0.0, 0.0)));
    let mut bad = anomaly_base();
    jump(&mut bad, 10_000 + JUMP_SLACK_MS + 1, 10_000);
    assert_eq!(since(&bad), None, "one millisecond past it");
    assert!(stored(&bad).is_empty());
}

// T11 -----------------------------------------------------------------------

#[test]
fn t11_out_of_order_trades_land_in_their_own_minutes() {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![
            opening(),
            bbos(at(0, 30_000), at(1, 40_000), 10_000),
            pongs(at(1, 50_000), at(2, 30_000)),
        ]),
    );
    let mixed = vec![
        buy(at(2, 30_000), 1.0),
        sell(at(1, 50_000), 2.0),
        buy(at(2, 5_000), 4.0),
        buy(at(1, 10_000), 8.0),
    ];
    play(&mut r, &[Ev::Trades(at(2, 30_200), mixed)]);
    assert_eq!(flow(&r, 1), Some((8.0, 2.0)), "bucketed before closing");
    play(
        &mut r,
        &[Ev::Trades(at(2, 30_400), vec![sell(at(2, 1_000), 16.0)])],
    );
    // An older bbo does not move the watermark.
    play(&mut r, &[Ev::Bbo(at(2, 30_500), at(2, 20_000))]);
    play(&mut r, &[Ev::Bbo(at(3, 1_900), at(3, 1_700))]);
    assert_eq!(flow(&r, 2), None);
    play(&mut r, &[Ev::Bbo(at(3, 5_200), at(3, 5_000))]);
    assert_eq!(flow(&r, 2), Some((5.0, 16.0)));
    assert_eq!(r.status().late_trades, 0, "none of them was late");
}

// T14 -----------------------------------------------------------------------

#[test]
fn t14_a_coin_switch_drops_pending_minutes_and_old_messages_count_for_nothing() {
    let dir = tmp_dir("switch");
    let mut btc = Recorder::open("BTC", Some(&dir));
    let evs = sorted(vec![
        opening(),
        bbos(at(0, 30_000), at(2, 30_000), 10_000),
        vec![frame(vec![buy(at(2, 20_000), 5.0)])],
    ]);
    play(&mut btc, &evs);
    assert!(btc.forming(at(2, 0), M).is_some(), "12:02 pending");
    assert!(btc.flush_all(0).is_empty());
    drop(btc);
    let mut eth = Recorder::open("ETH", Some(&dir));
    let late = sorted(vec![
        bbos(at(2, 40_000), at(4, 10_000), 10_000),
        vec![frame(vec![buy(at(3, 1_000), 9.0)])],
    ]);
    play(&mut eth, &late);
    assert!(stored(&eth).is_empty());
    assert_eq!(since(&eth), None);
    let back = Recorder::open("BTC", Some(&dir));
    assert_eq!(flow(&back, 1), Some((0.0, 0.0)));
    assert_eq!(flow(&back, 2), None, "the pending minute was never saved");
    assert_eq!(back.status().minutes, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

// R8 ------------------------------------------------------------------------

#[test]
fn the_forming_delta_needs_unbroken_recording_from_before_the_candle_opened() {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![
            opening(),
            bbos(at(0, 30_000), at(2, 30_000), 10_000),
            vec![
                frame(vec![buy(at(1, 5_000), 3.0)]),
                frame(vec![sell(at(2, 20_000), 1.0)]),
            ],
        ]),
    );
    let p = r.forming(at(1, 0), 5 * M).unwrap();
    assert_eq!(
        (p.buy, p.sell),
        (3.0, 1.0),
        "closed 12:01 plus pending 12:02"
    );
    assert_eq!((p.covered_minutes, p.total_minutes), (1, 5));
    assert_eq!(r.forming_delta(at(1, 0), 5 * M), Some(2.0));
    assert_eq!(r.forming_delta(at(2, 0), M), Some(-1.0));
    assert_eq!(
        r.forming_delta(at(0, 0), 5 * M),
        None,
        "began inside the candle"
    );
    assert_eq!(r.forming_delta(at(1, 30_000), M), None, "unaligned");
    r.disconnected();
    assert_eq!(r.forming_delta(at(1, 0), 5 * M), None, "not recording");
}

#[test]
fn an_unreadable_trade_breaks_coverage() {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![opening(), bbos(at(0, 30_000), at(1, 30_000), 10_000)]),
    );
    play(
        &mut r,
        &[Ev::Trades(
            at(1, 30_300),
            vec![buy(at(1, 30_000), f64::NAN)],
        )],
    );
    assert_eq!(since(&r), None);
}

#[test]
fn an_ack_before_connecting_does_not_count() {
    let mut r = Recorder::new("BTC");
    r.trades_ack(at(0, 0));
    r.connected(at(0, 100));
    play(&mut r, &bbos(at(0, 1_000), at(3, 0), 10_000));
    assert_eq!(since(&r), None);
    assert!(stored(&r).is_empty());
}

#[test]
fn the_version_grows_only_when_the_store_changes() {
    let mut r = Recorder::new("BTC");
    let v0 = r.version();
    play(&mut r, &t1_before());
    assert_eq!(r.version(), v0, "pending trades are not stored minutes");
    play(&mut r, &t1_after());
    assert!(r.version() > v0);
}

#[test]
fn a_local_clock_stepping_back_breaks_coverage() {
    let base = || {
        let mut r = Recorder::new("BTC");
        play(
            &mut r,
            &sorted(vec![opening(), bbos(at(0, 30_000), at(1, 30_000), 10_000)]),
        );
        r
    };
    let last = at(1, 30_000) + LAG;
    let mut r = base();
    play(&mut r, &[Ev::Alive(last - 1)]);
    assert_eq!(since(&r), None, "a receive stamp older than the last one");
    play(&mut r, &[Ev::Bbo(last + 100, at(1, 31_000))]);
    assert_eq!(since(&r), Some(at(2, 0)), "restarts; 12:01 is lost");
    assert!(stored(&r).is_empty());
    let mut r = base();
    r.idle(last - 1);
    assert_eq!(
        since(&r),
        None,
        "the UI clock behind the last receive stamp"
    );
    let mut r = base();
    r.idle(last);
    assert_eq!(since(&r), Some(at(1, 0)), "a zero gap is fine");
}

#[test]
fn a_reconnect_needs_its_own_trades_ack() {
    let mut r = Recorder::new("BTC");
    play(
        &mut r,
        &sorted(vec![opening(), bbos(at(0, 30_000), at(1, 30_000), 10_000)]),
    );
    play(&mut r, &[Ev::Disc(at(1, 31_000)), Ev::Conn(at(1, 35_000))]);
    play(&mut r, &bbos(at(1, 36_000), at(4, 0), 10_000));
    assert_eq!(since(&r), None);
    assert!(stored(&r).is_empty());
}

#[path = "flow_restart_tests.rs"]
mod restart;
