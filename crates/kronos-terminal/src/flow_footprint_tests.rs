// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Tests of the footprint: price steps and keys, the store and its file, and
//! the recorder filling it under the same rules as the minute store.

use super::*;
use crate::flow::{Recorder, TradeIn};
use crate::flow_store::{Minute, Store};
use kronos_core::Bar;

const M: i64 = MINUTE_MS;
/// 12:00:00 in the comments. Aligned to the minute, 5 minutes and 4 hours.
const H12: i64 = 1_764_000_000_000;
const LAG: i64 = 200;

fn at(minute: i64, ms: i64) -> i64 {
    H12 + minute * M + ms
}

fn step(s: &str) -> PriceStep {
    PriceStep::parse(s).expect("a step")
}

fn rows(list: &[(i64, f64, f64)]) -> PriceRows {
    list.iter().map(|&(k, b, s)| (k, (b, s))).collect()
}

fn tmp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kronos-fp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn bar(t: i64, vol: f64) -> Bar {
    Bar::ohlcv(t, 100.0, 101.0, 99.0, 100.5, vol)
}

// ---------------------------------------------------------------- steps and keys

#[test]
fn the_step_is_the_largest_1_2_5_value_within_two_basis_points() {
    let cases = [
        (59_000.0, "10"),
        (3_000.0, "0.5"),
        (0.0123, "0.000002"),
        (150_000.0, "20"),
        (100_000.0, "20"),
        (99_999.0, "10"),
        (50_000.0, "10"),
        (49_999.5, "5"),
        (25_000.0, "5"),
        (24_999.0, "2"),
        (1.0, "0.0002"),
        (0.000001, "0.0000000002"),
        (0.0000025, "0.0000000005"),
        (7.0, "0.001"),
    ];
    for (px, want) in cases {
        let s = PriceStep::for_price(px).expect("a step");
        assert_eq!(s.to_string(), want, "price {px}");
    }
}

#[test]
fn the_step_rule_holds_from_a_millionth_to_150_000() {
    let next = |s: PriceStep| match s.mant {
        1 => PriceStep { mant: 2, ..s },
        2 => PriceStep { mant: 5, ..s },
        _ => PriceStep {
            mant: 1,
            exp: s.exp + 1,
        },
    };
    let mut px = 0.000001_f64;
    for _ in 0..2_100 {
        let s = PriceStep::for_price(px).expect("a step");
        let limit = px * 0.0002;
        assert!(s.value() <= limit * (1.0 + 1e-12), "{px}: {s} too big");
        assert!(
            next(s).value() > limit * (1.0 - 1e-12),
            "{px}: {s} too small"
        );
        px *= 1.0131;
        if px > 150_000.0 {
            break;
        }
    }
    assert!(px > 150_000.0, "the loop reached the top of the range");
}

#[test]
fn bad_prices_have_no_step_and_no_key() {
    for px in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(PriceStep::for_price(px), None, "{px}");
        assert_eq!(step("10").key(px), None, "{px}");
    }
    assert_eq!(step("10").key(1e300), None, "too large to key");
    assert_eq!(step("0.000002").key(1e30), None, "too large to key");
    assert_eq!(step("10").key(1e-300), Some(0));
}

#[test]
fn the_step_line_reads_back_exactly() {
    for s in ["10", "0.5", "0.000002", "20", "1", "0.0000000002", "500000"] {
        let p = step(s);
        assert_eq!(p.to_string(), s);
        assert_eq!(PriceStep::parse(&p.to_string()), Some(p));
    }
    for bad in ["3", "0", "", "-1", "1e1", "0.25", "abc", "1.5", " 10"] {
        assert_eq!(PriceStep::parse(bad), None, "{bad:?}");
    }
    assert_eq!(PriceStep::parse("10.0"), Some(step("10")));
    assert_eq!(step("0.5").value(), 0.5);
    assert_eq!(step("0.000002").value(), 0.000002);
}

fn ulp_down(x: f64) -> f64 {
    f64::from_bits(x.to_bits() - 1)
}

fn ulp_up(x: f64) -> f64 {
    f64::from_bits(x.to_bits() + 1)
}

#[test]
fn keys_are_exact_on_the_edge_and_one_ulp_either_side() {
    // (step, edge price, key at the edge)
    let cases = [
        ("10", 59_010.0, 5_901),
        ("0.5", 3_000.5, 6_001),
        ("0.000002", 0.0123, 6_150),
        ("0.1", 0.3, 3),
        ("0.0000000002", 0.000001, 5_000),
        ("20", 150_000.0, 7_500),
        ("1", 1.0, 1),
    ];
    for (s, edge, key) in cases {
        let p = step(s);
        assert_eq!(p.key(edge), Some(key), "{s} at {edge}");
        assert_eq!(p.key(ulp_down(edge)), Some(key - 1), "{s} below {edge}");
        assert_eq!(p.key(ulp_up(edge)), Some(key), "{s} above {edge}");
    }
    // Plain division drifts here; the decimal method does not.
    assert!(((0.3_f64 / 0.1).floor() as i64) < 3);
    assert_eq!(step("0.1").key(0.3), Some(3));
    assert_eq!(step("10").key(59_019.5), Some(5_901));
}

#[test]
fn a_key_maps_back_to_the_low_edge_of_its_row() {
    assert_eq!(step("10").price_of(5_901), 59_010.0);
    assert_eq!(step("0.5").price_of(6_001), 3_000.5);
    assert_eq!(step("0.000002").price_of(6_150), 0.0123);
}

// ---------------------------------------------------------------- the store

#[test]
fn close_and_amend_keep_rows_sorted_and_the_minute_covered() {
    let mut fp = Footprint::new("BTC");
    assert!(!fp.recording(), "no step yet");
    fp.close(H12, rows(&[(5_900, 1.0, 0.0)]));
    assert!(!fp.covers(H12), "nothing is covered before the step");
    assert!(fp.adopt_step(step("10")));
    assert!(!fp.adopt_step(step("5")), "the step never changes");
    assert_eq!(fp.step(), Some(step("10")));
    fp.close(H12 + M, rows(&[(5_901, 0.0, 2.0), (5_900, 1.0, 0.0)]));
    fp.close(H12 + 2 * M, PriceRows::new());
    fp.amend(H12 + M, &rows(&[(5_899, 0.5, 0.0), (5_901, 0.25, 0.0)]));
    fp.amend(H12 + 3 * M, &rows(&[(5_900, 9.0, 0.0)]));
    assert!(!fp.covers(H12 + 3 * M), "amend never covers a minute");
    let keys: Vec<(i64, i64)> = fp.rows().iter().map(|r| (r.minute_ms, r.key)).collect();
    let m1 = H12 + M;
    assert_eq!(keys, vec![(m1, 5_899), (m1, 5_900), (m1, 5_901)]);
    assert_eq!(fp.minute_sum(m1), (1.75, 2.0));
    assert_eq!(fp.covered(), &[H12 + M, H12 + 2 * M]);
    assert!(fp.minute_rows(H12 + 2 * M).is_empty(), "covered, no trades");
}

#[test]
fn memory_keeps_the_newest_minutes() {
    let mut fp = Footprint::new("BTC");
    fp.adopt_step(step("10"));
    let n = FP_KEEP_MINUTES as i64 + 1_001;
    for k in 0..n {
        fp.close(H12 + k * M, rows(&[(5_900, 1.0, 0.0)]));
    }
    assert_eq!(fp.covered().len(), FP_KEEP_MINUTES);
    let first = H12 + (n - FP_KEEP_MINUTES as i64) * M;
    assert_eq!(fp.covered()[0], first);
    assert_eq!(fp.rows()[0].minute_ms, first);
    assert_eq!(fp.rows().len(), FP_KEEP_MINUTES);
    assert_eq!(FP_KEEP_MINUTES, 20_160);
}

#[test]
fn the_file_round_trips_with_its_step_line() {
    let dir = tmp_dir("round");
    let mut fp = Footprint::open("BTC", Some(&dir));
    fp.adopt_step(step("10"));
    fp.close(H12, rows(&[(5_900, 1.5, 0.25), (5_901, 0.1 + 0.2, 2.0)]));
    fp.close(H12 + M, PriceRows::new());
    assert_eq!(fp.flush_at(0), None);
    let path = dir.join("footprint-BTC.csv");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# step=10\n"), "{text}");
    let back = Footprint::open("BTC", Some(&dir));
    assert_eq!(back.step(), Some(step("10")));
    assert_eq!(back.rows(), fp.rows());
    assert_eq!(back.covered(), &[H12, H12 + M]);
    assert_eq!(footprint_file_name("../ETH"), "footprint-_2e_2e_2fETH.csv");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parse_skips_bad_lines_last_duplicate_wins_and_only_sealed_minutes_count() {
    let (a, b, c, d) = (H12, H12 + M, H12 + 2 * M, H12 + 3 * M);
    let text = format!(
        "# step=0.5\n{a},6000,1,2\ngarbage\n{a},6001,0.5,0\n{a},6000,3,4\n{a},total,3.5,4\n\
         {b},6000,1,1\n{c},total,0,0\n{d},6000,1,1\n{d},total,9,9\n{a},6002,-1,1\n\
         {e},6000,1,1\n{a},x,1,1\n{a},6000,1\n{a},6000,NaN,1\n",
        e = H12 + 30_000
    );
    let p = parse_footprint(&text).expect("a readable file");
    assert_eq!(p.step, step("0.5"));
    assert_eq!(p.bad, 6);
    assert_eq!(p.unsealed, 2, "12:01 has no total, 12:03 a wrong one");
    assert_eq!(p.covered, vec![a, c]);
    let got: Vec<(i64, i64, f64, f64)> = p
        .rows
        .iter()
        .map(|r| (r.minute_ms, r.key, r.buy, r.sell))
        .collect();
    assert_eq!(got, vec![(a, 6_000, 3.0, 4.0), (a, 6_001, 0.5, 0.0)]);
}

#[test]
fn a_torn_last_line_is_cut_off_and_a_torn_block_is_not_covered() {
    let dir = tmp_dir("torn");
    let path = dir.join("footprint-BTC.csv");
    let (a, b) = (H12, H12 + M);
    std::fs::write(
        &path,
        format!("# step=10\n{a},5900,1,0\n{a},total,1,0\n{b},5900,2,0\n{b},to"),
    )
    .unwrap();
    let mut fp = Footprint::open("BTC", Some(&dir));
    assert_eq!(fp.covered(), &[a]);
    assert!(fp.take_notes().iter().any(|n| n.contains("half-written")));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.ends_with(&format!("{b},5900,2,0\n")), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_without_a_readable_step_line_is_left_alone() {
    for head in ["garbage\n", "# step=3\n", "5900,1,1\n"] {
        let dir = tmp_dir("nohead");
        let path = dir.join("footprint-BTC.csv");
        let before = format!("{head}{H12},5900,1,0\n{H12},total,1,0\n");
        std::fs::write(&path, &before).unwrap();
        let mut fp = Footprint::open("BTC", Some(&dir));
        assert!(fp.covered().is_empty(), "{head}");
        assert!(!fp.take_notes().is_empty(), "the problem is reported");
        assert!(!fp.adopt_step(step("10")), "no step is taken");
        fp.close(H12 + M, PriceRows::new());
        assert!(!fp.covers(H12 + M));
        assert_eq!(fp.flush_all(0), None);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_file_that_cannot_be_read_is_never_added_to() {
    let dir = tmp_dir("unreadable");
    // A folder where the file should be: reading fails.
    std::fs::create_dir_all(dir.join("footprint-BTC.csv")).unwrap();
    let mut fp = Footprint::open("BTC", Some(&dir));
    assert!(fp.blocked());
    assert!(
        fp.take_notes()
            .iter()
            .any(|n| n.starts_with("Could not read"))
    );
    assert!(!fp.adopt_step(step("10")));
    fp.close(H12, PriceRows::new());
    assert!(!fp.covers(H12));
    assert_eq!(fp.flush_all(0), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_empty_file_gets_its_step_line_on_the_first_write() {
    let dir = tmp_dir("empty");
    let path = dir.join("footprint-BTC.csv");
    std::fs::write(&path, "").unwrap();
    let mut fp = Footprint::open("BTC", Some(&dir));
    fp.adopt_step(step("0.5"));
    fp.close(H12, rows(&[(6_000, 1.0, 0.0)]));
    fp.flush_at(0);
    let want = format!("# step=0.5\n{H12},6000,1,0\n{H12},total,1,0\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), want);
    fp.close(H12 + M, PriceRows::new());
    fp.flush_at(0);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("# step").count(), 1, "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `n` minutes from 12:00, one row and one total line each.
fn file_of(n: i64, extra: &str) -> String {
    let mut text = String::from("# step=10\n");
    for k in 0..n {
        let t = H12 + k * M;
        text.push_str(&format!("{t},5900,{k},0\n{t},total,{k},0\n"));
    }
    text + extra
}

#[test]
fn loading_keeps_the_newest_minutes_and_compacts_a_grown_file() {
    let dir = tmp_dir("compact");
    let path = dir.join("footprint-BTC.csv");
    let n = FP_KEEP_MINUTES as i64 + 10;
    let stale = format!("{H12},5900,0,0\n").repeat(FP_COMPACT_SLACK + 2 * n as usize);
    std::fs::write(&path, file_of(n, &stale)).unwrap();
    let fp = Footprint::open("BTC", Some(&dir));
    assert_eq!(fp.covered().len(), FP_KEEP_MINUTES);
    assert_eq!(fp.covered()[0], H12 + 10 * M);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), 1 + 2 * FP_KEEP_MINUTES);
    assert!(text.starts_with("# step=10\n"));
    assert!(!dir.join("footprint-BTC.csv.tmp").exists());
    let back = Footprint::open("BTC", Some(&dir));
    assert_eq!(back.rows(), fp.rows());
    assert_eq!(back.minute_sum(H12 + (n - 1) * M), ((n - 1) as f64, 0.0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_not_far_past_the_limit_is_not_rewritten() {
    let dir = tmp_dir("nocompact");
    let path = dir.join("footprint-BTC.csv");
    let text = file_of(FP_KEEP_MINUTES as i64 + 10, "");
    std::fs::write(&path, &text).unwrap();
    let fp = Footprint::open("BTC", Some(&dir));
    assert_eq!(fp.covered().len(), FP_KEEP_MINUTES);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_cache_folder_nothing_is_kept_for_disk_and_it_is_said_once() {
    let mut fp = Footprint::open("BTC", None);
    assert_eq!(fp.flush_at(0), None, "nothing to save");
    fp.adopt_step(step("10"));
    fp.close(H12, PriceRows::new());
    assert!(fp.flush_at(0).is_some());
    fp.close(H12 + M, PriceRows::new());
    assert_eq!(fp.flush_all(0), None, "said once");
    assert!(fp.covers(H12 + M), "memory keeps it");
}

#[test]
fn a_failing_write_is_said_once_and_waits_before_trying_again() {
    let dir = tmp_dir("fail");
    // A read-only empty file: it loads, and every append fails.
    let path = dir.join("footprint-BTC.csv");
    std::fs::write(&path, "").unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&path, perms).unwrap();
    let mut fp = Footprint::open("BTC", Some(&dir));
    fp.adopt_step(step("10"));
    fp.close(H12, PriceRows::new());
    assert!(fp.flush_at(0).is_some());
    assert_eq!(fp.flush_at(1_000), None, "quiet inside the wait");
    assert_eq!(fp.flush_all(2_000), None, "one more try, still quiet");
    assert!(fp.covers(H12));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- footprint()

/// A recorder whose minute store holds `mins` (12:00 onward, totals from the
/// rows unless `total` overrides them) and whose footprint covers all but `gaps`.
fn recorder_with(mins: &[PriceRows], gaps: &[usize]) -> Recorder {
    let mut store = Vec::new();
    let mut fp = Footprint::new("BTC");
    fp.adopt_step(step("10"));
    for (k, r) in mins.iter().enumerate() {
        let t = H12 + k as i64 * M;
        let (buy, sell) = r.values().fold((0.0, 0.0), |(b, s), v| (b + v.0, s + v.1));
        store.push(Minute { t_ms: t, buy, sell });
        if !gaps.contains(&k) {
            fp.close(t, r.clone());
        }
    }
    Recorder::with_parts(Store::from_minutes("BTC", store), fp)
}

fn minute_rows(k: usize) -> PriceRows {
    let key = 5_901 + (k % 3) as i64;
    rows(&[(5_900, 1.0, 0.5), (key, 0.25, 0.125)])
}

fn volume(r: &Recorder, open: i64, step_ms: i64) -> f64 {
    let (b, s) = r.candle_flow(open, step_ms).expect("stored");
    b + s
}

#[test]
fn footprint_of_a_1m_candle_lists_prices_from_the_top() {
    let r = recorder_with(
        &[rows(&[
            (5_900, 1.0, 0.0),
            (5_902, 0.0, 2.0),
            (5_901, 0.0, 0.0),
        ])],
        &[],
    );
    let cells = r.footprint(&bar(H12, 3.0), M, 10.0).expect("covered");
    let want = vec![
        FpCell {
            price_lo: 59_020.0,
            price_hi: 59_030.0,
            buy: 0.0,
            sell: 2.0,
        },
        FpCell {
            price_lo: 59_000.0,
            price_hi: 59_010.0,
            buy: 1.0,
            sell: 0.0,
        },
    ];
    assert_eq!(cells, want, "the row with no volume is left out");
    assert_eq!(r.fp_step(), Some(10.0));
}

#[test]
fn footprint_of_5m_and_4h_candles_needs_every_minute_covered() {
    let mins: Vec<PriceRows> = (0..240).map(minute_rows).collect();
    for (step_ms, n) in [(5 * M, 5), (240 * M, 240)] {
        let full = recorder_with(&mins[..n], &[]);
        let vol = volume(&full, H12, step_ms);
        let cells = full
            .footprint(&bar(H12, vol), step_ms, 10.0)
            .expect("covered");
        let (b, s) = cells
            .iter()
            .fold((0.0, 0.0), |(b, s), c| (b + c.buy, s + c.sell));
        assert_eq!(
            Some((b, s)),
            full.candle_flow(H12, step_ms),
            "sums match the split"
        );
        assert!(cells.windows(2).all(|w| w[0].price_lo > w[1].price_lo));
        for gap in [0, n / 2, n - 1] {
            let holed = recorder_with(&mins[..n], &[gap]);
            assert_eq!(
                holed.footprint(&bar(H12, vol), step_ms, 10.0),
                None,
                "{n} gap {gap}"
            );
            assert!(
                holed.candle_flow(H12, step_ms).is_some(),
                "the split itself stays"
            );
        }
    }
}

#[test]
fn footprint_rows_merge_three_file_steps() {
    let mins: Vec<PriceRows> = (0..240).map(minute_rows).collect();
    let r = recorder_with(&mins, &[]);
    let vol = volume(&r, H12, 240 * M);
    let cells = r.footprint(&bar(H12, vol), 240 * M, 30.0).expect("covered");
    // Keys 5900..=5903; three keys per row: 5898..=5900 and 5901..=5903.
    let spans: Vec<(f64, f64)> = cells.iter().map(|c| (c.price_lo, c.price_hi)).collect();
    assert_eq!(spans, vec![(59_010.0, 59_040.0), (58_980.0, 59_010.0)]);
    assert_eq!((cells[1].buy, cells[1].sell), (240.0, 120.0));
    assert_eq!((cells[0].buy, cells[0].sell), (60.0, 30.0));
    for bad in [5.0, 25.0, 0.0, -10.0, f64::NAN] {
        assert_eq!(
            r.footprint(&bar(H12, vol), 240 * M, bad),
            None,
            "row step {bad}"
        );
    }
}

#[test]
fn footprint_follows_the_two_percent_check() {
    let r = recorder_with(&[minute_rows(0)], &[]);
    let vol = volume(&r, H12, M);
    assert!(r.footprint(&bar(H12, vol * 1.019), M, 10.0).is_some());
    assert_eq!(r.footprint(&bar(H12, vol * 1.03), M, 10.0), None);
    assert_eq!(r.footprint(&bar(H12, f64::NAN), M, 10.0), None);
    assert_eq!(
        r.status().rejected,
        0,
        "reading leaves the reject count alone"
    );
    assert_eq!(r.footprint(&bar(H12 + 1, vol), M, 10.0), None, "misaligned");
}

// ---------------------------------------------------------------- the recorder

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

/// bbo every 10 s with exchange times `from..=to`.
fn quotes(r: &mut Recorder, from: i64, to: i64) {
    for k in 0..=(to - from) / 10_000 {
        let x = from + k * 10_000;
        r.bbo(x + LAG, x);
    }
}

/// Connected, acked, a backlog at 1,000 (not recorded), quotes to 12:00:50:
/// coverage from 12:01.
fn opened(r: &mut Recorder) {
    r.connected(at(0, 29_000));
    r.trades_ack(at(0, 29_100));
    r.trades(at(0, 30_100), &[tr(at(0, 10_000), 1.0, true, 1_000.0)]);
    quotes(r, at(0, 30_000), at(0, 50_000));
    assert_eq!(r.status().recording_since_ms, Some(at(1, 0)));
}

#[test]
fn a_closed_minute_reaches_both_stores_in_the_same_step() {
    let mut r = Recorder::new("BTC");
    opened(&mut r);
    send(
        &mut r,
        vec![
            tr(at(1, 5_000), 1.0, true, 59_000.0),
            tr(at(1, 6_000), 0.5, false, 59_009.5),
            tr(at(1, 7_000), 0.25, false, 59_010.0),
        ],
    );
    assert_eq!(r.fp_step(), Some(10.0), "from the first recorded trade");
    quotes(&mut r, at(1, 10_000), at(2, 1_000));
    assert!(!r.fp().covers(at(1, 0)), "still inside the grace");
    quotes(&mut r, at(2, 2_000), at(2, 2_000));
    assert_eq!(r.candle_flow(at(1, 0), M), Some((1.0, 0.75)));
    assert_eq!(r.fp().minute_rows(at(1, 0)).len(), 2);
    assert_eq!(r.fp().minute_sum(at(1, 0)), (1.0, 0.75));
    assert_eq!(r.status().footprint_minutes, 1);
    quotes(&mut r, at(2, 10_000), at(3, 10_000));
    assert!(r.fp().covers(at(2, 0)), "covered, no trades");
    assert!(r.fp().minute_rows(at(2, 0)).is_empty());
}

/// One way to break coverage while 12:01 holds a trade, and how to tell it.
type Breaker = (&'static str, fn(&mut Recorder));

fn bad_trade(r: &mut Recorder, px: f64, sz: f64) {
    send(r, vec![tr(at(1, 21_000), sz, true, px)]);
}

fn breakers() -> Vec<Breaker> {
    vec![
        ("disconnected", |r| r.disconnected()),
        ("connected", |r| r.connected(at(1, 20_500))),
        ("repeated ack", |r| r.trades_ack(at(1, 20_500))),
        ("bad size", |r| bad_trade(r, 59_000.0, f64::NAN)),
        ("NaN price", |r| bad_trade(r, f64::NAN, 1.0)),
        ("zero price", |r| bad_trade(r, 0.0, 1.0)),
        ("negative price", |r| bad_trade(r, -5.0, 1.0)),
        ("infinite price", |r| bad_trade(r, f64::INFINITY, 1.0)),
        ("price too large to key", |r| bad_trade(r, 1e300, 1.0)),
        ("silence", |r| r.idle(at(1, 20_200) + 40_000)),
        ("jump ahead", |r| r.bbo(at(1, 21_000), at(13, 0))),
        ("far behind", |r| r.bbo(at(1, 21_000), at(-12, 0))),
        ("no trade or quote", |r| {
            for k in 1..=13 {
                r.alive(at(1, 20_200) + k * 20_000);
            }
            r.idle(at(1, 20_200) + 13 * 20_000);
        }),
    ]
}

#[test]
fn every_kind_of_break_drops_the_price_rows_of_pending_minutes() {
    for (name, brk) in breakers() {
        let mut r = Recorder::new("BTC");
        opened(&mut r);
        send(&mut r, vec![tr(at(1, 20_000), 3.0, true, 59_000.0)]);
        brk(&mut r);
        assert_eq!(r.status().recording_since_ms, None, "{name}: broke");
        // A live trade restarts coverage after the newest time heard.
        send(&mut r, vec![tr(at(5, 1_000), 1.0, false, 59_000.0)]);
        send(&mut r, vec![tr(at(5, 30_000), 0.5, false, 59_000.0)]);
        quotes(&mut r, at(5, 40_000), at(7, 10_000));
        for m in [1, 2, 3, 4] {
            assert!(!r.fp().covers(at(m, 0)), "{name}: 12:0{m} covered");
        }
        assert_eq!(r.candle_flow(at(1, 0), M), None, "{name}");
        assert!(
            r.fp().rows().iter().all(|x| x.buy == 0.0),
            "{name}: no buy row left"
        );
        for m in r.fp().covered() {
            let s = r.candle_flow(*m, M).expect("stored");
            assert_eq!(r.fp().minute_sum(*m), s, "{name}: sums at {m}");
        }
    }
}

#[test]
fn a_late_trade_amends_the_minute_and_its_price_row() {
    let dir = tmp_dir("late");
    let mut r = Recorder::open("BTC", Some(&dir));
    opened(&mut r);
    send(&mut r, vec![tr(at(1, 5_000), 1.0, true, 59_000.0)]);
    quotes(&mut r, at(1, 10_000), at(2, 10_000));
    let v = r.version();
    send(
        &mut r,
        vec![
            tr(at(1, 59_900), 0.5, false, 59_010.0),
            tr(at(1, 59_950), 0.25, true, 59_000.0),
            tr(at(2, 10_500), 2.0, true, 59_000.0),
        ],
    );
    assert!(r.version() > v, "the chart is told");
    assert_eq!(r.status().late_trades, 2);
    assert_eq!(r.candle_flow(at(1, 0), M), Some((1.25, 0.5)));
    let got: Vec<(i64, f64, f64)> = r
        .fp()
        .minute_rows(at(1, 0))
        .iter()
        .map(|x| (x.key, x.buy, x.sell))
        .collect();
    assert_eq!(got, vec![(5_900, 1.25, 0.0), (5_901, 0.0, 0.5)]);
    assert!(r.flush_all(0).is_empty());
    let back = Recorder::open("BTC", Some(&dir));
    assert_eq!(
        back.fp().minute_rows(at(1, 0)),
        r.fp().minute_rows(at(1, 0))
    );
    let cells = back
        .footprint(&bar(at(1, 0), 1.75), M, 10.0)
        .expect("covered");
    assert_eq!(cells.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_late_trade_never_covers_a_minute_closed_before_the_step() {
    let mut r = Recorder::new("BTC");
    opened(&mut r);
    quotes(&mut r, at(1, 3_000), at(2, 3_000));
    assert_eq!(r.candle_flow(at(1, 0), M), Some((0.0, 0.0)));
    assert!(!r.fp().covers(at(1, 0)), "no step, not recording");
    send(
        &mut r,
        vec![
            tr(at(1, 59_000), 1.0, true, 59_000.0),
            tr(at(2, 4_000), 2.0, true, 59_000.0),
        ],
    );
    assert_eq!(r.candle_flow(at(1, 0), M), Some((1.0, 0.0)), "amended");
    assert!(!r.fp().covers(at(1, 0)), "still not covered");
    quotes(&mut r, at(2, 10_000), at(3, 10_000));
    assert_eq!(r.fp().minute_sum(at(2, 0)), (2.0, 0.0));
}

#[test]
fn covered_with_no_trades_survives_a_restart() {
    let dir = tmp_dir("restart");
    let mut r = Recorder::open("BTC", Some(&dir));
    opened(&mut r);
    send(&mut r, vec![tr(at(1, 5_000), 1.0, true, 3_000.0)]);
    quotes(&mut r, at(1, 10_000), at(2, 50_000));
    send(&mut r, vec![tr(at(3, 5_000), 2.0, false, 3_000.5)]);
    quotes(&mut r, at(3, 10_000), at(4, 10_000));
    assert!(r.flush_all(0).is_empty());
    let back = Recorder::open("BTC", Some(&dir));
    assert_eq!(back.fp_step(), Some(0.5));
    assert_eq!(back.fp().covered(), &[at(1, 0), at(2, 0), at(3, 0)]);
    assert_eq!(
        back.footprint(&bar(at(2, 0), 0.0), M, 0.5),
        Some(Vec::new())
    );
    let cells = back.footprint(&bar(at(0, 0), 0.0), 5 * M, 0.5);
    assert_eq!(cells, None, "12:00 and 12:04 are not stored");
    assert_eq!(back.status().footprint_minutes, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn opening_leaves_out_footprint_minutes_that_disagree_with_the_minute_file() {
    let dir = tmp_dir("reconcile");
    let (a, b, c) = (H12, H12 + M, H12 + 2 * M);
    std::fs::write(dir.join("flow-BTC.csv"), format!("{a},1,0\n{b},2,0\n")).unwrap();
    std::fs::write(
        dir.join("footprint-BTC.csv"),
        format!(
            "# step=10\n{a},5900,1,0\n{a},total,1,0\n{b},5900,1.5,0\n{b},total,1.5,0\n\
             {c},5900,1,0\n{c},total,1,0\n"
        ),
    )
    .unwrap();
    let mut r = Recorder::open("BTC", Some(&dir));
    assert_eq!(r.fp().covered(), &[a], "12:01 differs, 12:02 has no minute");
    assert!(r.take_notes().iter().any(|n| n.contains("did not match")));
    let _ = std::fs::remove_dir_all(&dir);
}
