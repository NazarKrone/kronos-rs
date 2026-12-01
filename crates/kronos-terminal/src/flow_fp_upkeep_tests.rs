// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Footprint upkeep: leaving out minutes that disagree with the minute store
//! in one pass, and a new price step when the price moved far from the old one.

use super::*;
use crate::flow_footprint::{FP_KEEP_MINUTES, PriceRows, PriceStep};
use std::time::{Duration, Instant};

const M: i64 = MINUTE_MS;
const H12: i64 = 1_764_000_000_000;
const LAG: i64 = 200;

fn at(minute: i64, ms: i64) -> i64 {
    H12 + minute * M + ms
}

fn tmp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kronos-up-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn rows_of(n: i64) -> PriceRows {
    (0..n).map(|k| (5_900 + k, (1.0, 0.5))).collect()
}

fn footprint_of(minutes: i64, rows: i64) -> Footprint {
    let mut fp = Footprint::new("BTC");
    fp.adopt_step(PriceStep::parse("10").unwrap());
    for m in 0..minutes {
        fp.close(at(m, 0), rows_of(rows));
    }
    fp
}

// ---------------------------------------------------------------- mismatches

#[test]
fn leaving_out_mismatched_minutes_keeps_the_rest_and_their_rows() {
    let fp = footprint_of(6, 3);
    // Only the even minutes are stored, with the footprint's sums.
    let minutes = (0..6)
        .filter(|m| m % 2 == 0)
        .map(|m| Minute {
            t_ms: at(m, 0),
            buy: 3.0,
            sell: 1.5,
        })
        .collect();
    let mut r = Recorder::with_parts(Store::from_minutes("BTC", minutes), fp);
    let before = r.version();
    r.leave_out_mismatches();
    assert_eq!(r.fp().covered(), &[at(0, 0), at(2, 0), at(4, 0)]);
    assert_eq!(r.fp().rows().len(), 9);
    assert!(
        r.fp()
            .rows()
            .iter()
            .all(|x| (x.minute_ms - H12) % (2 * M) == 0)
    );
    assert!(r.version() > before, "the chart sees the change");
    assert!(
        r.take_notes()
            .iter()
            .any(|n| n.contains("left out 3 minutes"))
    );
}

#[test]
fn leaving_out_every_minute_of_a_full_footprint_is_one_pass() {
    // 14 days at 30 rows a minute, none of it in the minute store. Taking
    // the minutes out one by one moved about 120 GB of rows.
    let fp = footprint_of(FP_KEEP_MINUTES as i64, 30);
    let mut r = Recorder::with_parts(Store::new("BTC"), fp);
    let t = Instant::now();
    r.leave_out_mismatches();
    let took = t.elapsed();
    assert!(r.fp().covered().is_empty() && r.fp().rows().is_empty());
    assert!(took < Duration::from_secs(2), "took {took:?}");
}

// ---------------------------------------------------------------- the price step

#[test]
fn a_step_is_far_from_a_price_more_than_tenfold_away_from_its_own() {
    let s = |t: &str| PriceStep::parse(t).unwrap();
    // 0.01 is the step of 50 (0.02% of 50).
    assert!(!s("0.01").far_from(50.0));
    assert!(
        !s("0.01").far_from(5.1),
        "under ten times smaller is still near"
    );
    assert!(s("0.01").far_from(4.9));
    assert!(s("0.01").far_from(1.0));
    assert!(!s("0.01").far_from(490.0));
    assert!(s("0.01").far_from(510.0));
    assert!(s("0.0002").far_from(50.0));
}

fn tr(time_ms: i64, sz: f64, buy: bool, px: f64) -> TradeIn {
    TradeIn {
        time_ms,
        sz,
        buy,
        px,
    }
}

fn send(r: &mut Recorder, trades: Vec<TradeIn>) {
    let x = trades.iter().map(|t| t.time_ms).max().unwrap();
    r.trades(x + LAG, &trades);
}

fn quotes(r: &mut Recorder, from: i64, to: i64) {
    for k in 0..=(to - from) / 10_000 {
        let x = from + k * 10_000;
        r.bbo(x + LAG, x);
    }
}

/// Connected, acked, a backlog, quotes: coverage from 12:01.
fn opened(r: &mut Recorder) {
    r.connected(at(0, 29_000));
    r.trades_ack(at(0, 29_100));
    r.trades(at(0, 30_100), &[tr(at(0, 10_000), 1.0, true, 50.0)]);
    quotes(r, at(0, 30_000), at(0, 50_000));
    assert_eq!(r.status().recording_since_ms, Some(at(1, 0)));
}

/// Every covered minute sums to its stored minute.
fn agrees(r: &Recorder) {
    for &m in r.fp().covered() {
        let s = r.candle_flow(m, M).expect("stored");
        assert_eq!(r.fp().minute_sum(m), s, "at {m}");
    }
}

#[test]
fn a_price_far_from_the_step_starts_the_footprint_over() {
    let dir = tmp_dir("restep");
    let mut r = Recorder::open("COIN", Some(&dir));
    opened(&mut r);
    send(&mut r, vec![tr(at(1, 5_000), 2.0, true, 50.0)]);
    quotes(&mut r, at(1, 10_000), at(2, 10_000));
    assert_eq!(r.fp_step(), Some(0.01));
    assert!(r.fp().covers(at(1, 0)));
    r.flush_all(0);
    // 12:02 opens at 50 and falls to 1.0 inside the minute.
    send(&mut r, vec![tr(at(2, 15_000), 1.0, false, 50.0)]);
    send(&mut r, vec![tr(at(2, 16_000), 4.0, false, 1.0)]);
    assert_eq!(r.fp_step(), Some(0.0002), "a step for the new price");
    assert!(r.fp().covered().is_empty(), "rows of the old step are gone");
    quotes(&mut r, at(2, 20_000), at(3, 0));
    send(&mut r, vec![tr(at(3, 5_000), 3.0, true, 1.0)]);
    quotes(&mut r, at(3, 10_000), at(4, 10_000));
    assert_eq!(
        r.candle_flow(at(2, 0), M),
        Some((0.0, 5.0)),
        "the minute is kept"
    );
    assert!(
        !r.fp().covers(at(2, 0)),
        "it holds trades keyed with both steps"
    );
    assert!(r.fp().covers(at(3, 0)));
    assert_eq!(r.fp().minute_rows(at(3, 0))[0].key, 5_000);
    agrees(&r);
    assert!(r.take_notes().iter().any(|n| n.contains("starts over")));
    r.flush_all(0);
    let again = Recorder::open("COIN", Some(&dir));
    assert_eq!(again.fp_step(), Some(0.0002));
    assert_eq!(again.fp().covered(), &[at(3, 0)]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_price_less_than_tenfold_away_keeps_its_step() {
    let mut r = Recorder::new("COIN");
    opened(&mut r);
    send(&mut r, vec![tr(at(1, 5_000), 2.0, true, 50.0)]);
    send(&mut r, vec![tr(at(1, 6_000), 1.0, true, 6.0)]);
    quotes(&mut r, at(1, 10_000), at(2, 10_000));
    assert_eq!(r.fp_step(), Some(0.01));
    assert!(r.fp().covers(at(1, 0)));
    agrees(&r);
}

#[test]
fn trades_already_pending_at_the_old_step_are_never_covered() {
    let mut r = Recorder::new("COIN");
    opened(&mut r);
    // 12:01 and 12:02 pend with keys of step 0.01 while 12:01 is in its grace.
    quotes(&mut r, at(1, 0), at(1, 50_000));
    send(&mut r, vec![tr(at(1, 59_000), 1.0, true, 50.0)]);
    send(&mut r, vec![tr(at(2, 500), 1.0, true, 50.0)]);
    // A late 12:01 trade at the new price, then the minutes close.
    r.trades(at(2, 800), &[tr(at(1, 59_500), 1.0, true, 1.0)]);
    quotes(&mut r, at(2, 1_000), at(3, 1_000));
    send(&mut r, vec![tr(at(3, 5_000), 1.0, true, 1.0)]);
    quotes(&mut r, at(3, 10_000), at(4, 10_000));
    assert_eq!(r.fp_step(), Some(0.0002));
    assert_eq!(r.candle_flow(at(1, 0), M), Some((2.0, 0.0)));
    assert_eq!(r.candle_flow(at(2, 0), M), Some((1.0, 0.0)));
    assert_eq!(r.fp().covered(), &[at(3, 0)]);
    agrees(&r);
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_start_over_stops_the_footprint() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tmp_dir("restep-locked");
    let mut r = Recorder::open("COIN", Some(&dir));
    opened(&mut r);
    send(&mut r, vec![tr(at(1, 5_000), 2.0, true, 50.0)]);
    quotes(&mut r, at(1, 10_000), at(2, 10_000));
    r.flush_all(0);
    let locked = std::fs::Permissions::from_mode(0o555);
    std::fs::set_permissions(&dir, locked).unwrap();
    send(&mut r, vec![tr(at(2, 16_000), 4.0, false, 1.0)]);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(r.fp().blocked(), "nothing more is added to the old file");
    quotes(&mut r, at(2, 20_000), at(3, 0));
    send(&mut r, vec![tr(at(3, 5_000), 3.0, true, 1.0)]);
    quotes(&mut r, at(3, 10_000), at(4, 10_000));
    assert!(r.fp().covered().is_empty());
    assert_eq!(
        r.candle_flow(at(3, 0), M),
        Some((3.0, 0.0)),
        "minutes go on"
    );
    assert!(r.take_notes().iter().any(|n| n.contains("Could not start")));
    let text = std::fs::read_to_string(dir.join("footprint-COIN.csv")).unwrap();
    assert!(
        text.starts_with("# step=0.01\n"),
        "the old file is untouched"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
