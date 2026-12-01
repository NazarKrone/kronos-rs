// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use kronos_core::Bar;

const M: i64 = MINUTE_MS;
/// Minute aligned, and also aligned to 5 minutes and 4 hours.
const BASE: i64 = 1_764_000_000_000;

fn bar(t: i64, vol: f64) -> Bar {
    Bar::ohlcv(t, 100.0, 101.0, 99.0, 100.5, vol)
}

fn minutes(range: std::ops::Range<i64>, buy: f64, sell: f64) -> Vec<Minute> {
    range
        .map(|k| Minute {
            t_ms: BASE + k * M,
            buy,
            sell,
        })
        .collect()
}

fn store(v: Vec<Minute>) -> Store {
    Store::from_minutes("BTC", v)
}

fn tmp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kronos-store-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn put_all(s: &mut Store, v: Vec<Minute>) {
    for m in v {
        s.put(m);
    }
}

fn lines(path: &std::path::Path) -> usize {
    std::fs::read_to_string(path).unwrap().lines().count()
}

// T12 -----------------------------------------------------------------------

#[test]
fn t12_candle_flow_needs_every_minute_for_1m_5m_and_4h() {
    let mut all = minutes(0..240, 1.0, 2.0);
    assert_eq!(
        store(all.clone()).candle_flow(BASE, 240 * M),
        Some((240.0, 480.0))
    );
    let hole = all.remove(100);
    assert_eq!(hole.t_ms, BASE + 100 * M);
    let r = store(all);
    assert_eq!(
        r.candle_flow(BASE, 240 * M),
        None,
        "4h with one minute missing"
    );
    assert_eq!(
        r.candle_flow(BASE + 100 * M, 5 * M),
        None,
        "5m with one minute missing"
    );
    assert_eq!(r.candle_flow(BASE + 100 * M, M), None, "the missing 1m");
    assert_eq!(r.candle_flow(BASE + 95 * M, 5 * M), Some((5.0, 10.0)));
    assert_eq!(r.candle_flow(BASE + 101 * M, M), Some((1.0, 2.0)));
    assert_eq!(r.candle_flow(BASE + 30_000, M), None, "unaligned candle");
    assert_eq!(
        r.candle_flow(BASE, 90_000),
        None,
        "step is not whole minutes"
    );
    assert_eq!(r.candle_flow(BASE, 0), None);
}

#[test]
fn t12_candle_flow_for_a_gap_at_either_end_is_none() {
    let r = store(minutes(1..6, 1.0, 1.0));
    assert_eq!(r.candle_flow(BASE, 5 * M), None);
    assert_eq!(r.candle_flow(BASE + M, 5 * M), Some((5.0, 5.0)));
    assert_eq!(r.candle_flow(BASE + 2 * M, 5 * M), None);
}

#[test]
fn t12_the_two_percent_check_on_both_sides() {
    let r = store(minutes(0..1, 50.0, 50.0));
    for (vol, ok) in [
        (100.0, true),
        (101.9, true),
        (102.5, false),
        (98.1, true),
        (97.5, false),
    ] {
        let out = r.apply(&[bar(BASE, vol)], M);
        assert_eq!(out[0].buy_volume.is_some(), ok, "volume {vol}");
        assert_eq!(out[0].sell_volume.is_some(), ok, "volume {vol}");
    }
    assert_eq!(r.rejected(), 1, "the same candle counts once");
}

#[test]
fn t12_a_zero_volume_candle_takes_a_stored_zero_split_and_nothing_else() {
    let zero = store(minutes(0..1, 0.0, 0.0));
    let out = zero.apply(&[bar(BASE, 0.0)], M);
    assert_eq!(
        (out[0].buy_volume, out[0].sell_volume),
        (Some(0.0), Some(0.0))
    );
    let out = zero.apply(&[bar(BASE, 1e-12)], M);
    assert_eq!(out[0].buy_volume, Some(0.0), "rounding");
    let out = zero.apply(&[bar(BASE, 5.0)], M);
    assert_eq!(out[0].buy_volume, None, "no volume recorded, candle had 5");
    let some = store(minutes(0..1, 0.5, 0.0));
    let out = some.apply(&[bar(BASE, 0.0)], M);
    assert_eq!(out[0].buy_volume, None, "volume recorded, candle had none");
}

#[test]
fn t12_apply_clears_every_split_the_store_does_not_back() {
    let r = store(minutes(10..12, 3.0, 1.0));
    let cached = |t: i64| Bar {
        buy_volume: Some(9.0),
        sell_volume: Some(9.0),
        ..bar(t, 4.0)
    };
    let out = r.apply(
        &[cached(BASE), cached(BASE + 10 * M), cached(BASE + 20 * M)],
        M,
    );
    assert_eq!(
        (out[0].buy_volume, out[0].sell_volume),
        (None, None),
        "older than the store"
    );
    assert_eq!(
        (out[1].buy_volume, out[1].sell_volume),
        (Some(3.0), Some(1.0))
    );
    assert_eq!(
        (out[2].buy_volume, out[2].sell_volume),
        (None, None),
        "newer"
    );
    let empty = Store::new("BTC");
    let out = empty.apply(&[cached(BASE)], M);
    assert_eq!(
        (out[0].buy_volume, out[0].sell_volume),
        (None, None),
        "empty store"
    );
    let out = r.apply(&[cached(BASE + 10 * M)], 0);
    assert_eq!(out[0].buy_volume, None, "unknown candle length");
}

#[test]
fn t12_apply_is_idempotent_and_leaves_the_liquidations_alone() {
    let r = store(minutes(10..12, 3.0, 1.0));
    let mut liq = bar(BASE + 10 * M, 4.0);
    liq.liq_long_usd = Some(12.5);
    liq.liq_short_usd = Some(7.5);
    let input = vec![
        bar(BASE, 4.0),
        bar(BASE + 5 * M, 4.0),
        liq,
        bar(BASE + 11 * M, 4.0),
        bar(BASE + 12 * M, 4.0),
    ];
    let before = input.clone();
    let out = r.apply(&input, M);
    assert_eq!(input, before, "input is not touched");
    assert_eq!((out[0].buy_volume, out[1].buy_volume), (None, None));
    assert_eq!(
        (out[2].buy_volume, out[2].sell_volume),
        (Some(3.0), Some(1.0))
    );
    assert_eq!(
        (out[2].liq_long_usd, out[2].liq_short_usd),
        (Some(12.5), Some(7.5))
    );
    assert_eq!(out[3].buy_volume, Some(3.0));
    assert_eq!(out[4].buy_volume, None);
    for (a, b) in out.iter().zip(&input) {
        assert_eq!((a.t_ms, a.open, a.volume), (b.t_ms, b.open, b.volume));
    }
    assert_eq!(r.apply(&out, M), out);
}

#[test]
fn apply_on_a_longer_candle_sums_its_minutes() {
    let r = store(minutes(0..10, 1.0, 1.0));
    let out = r.apply(
        &[
            bar(BASE, 10.0),
            bar(BASE + 5 * M, 10.0),
            bar(BASE + 10 * M, 10.0),
        ],
        5 * M,
    );
    assert_eq!(out[0].buy_volume, Some(5.0));
    assert_eq!(out[1].sell_volume, Some(5.0));
    assert_eq!(out[2].buy_volume, None);
}

#[test]
fn a_rejected_candle_that_later_matches_or_leaves_stops_counting() {
    let r = store(minutes(0..2, 50.0, 50.0));
    r.apply(&[bar(BASE, 130.0)], M);
    assert_eq!(r.rejected(), 1);
    r.apply(&[bar(BASE, 100.0)], M);
    assert_eq!(r.rejected(), 0, "matches now");
    r.apply(&[bar(BASE, 500.0)], M);
    r.apply(&[bar(BASE + M, 100.0)], M);
    assert_eq!(r.rejected(), 0, "the old candle is gone");
}

#[test]
fn put_replaces_a_minute_and_sum_counts_a_range() {
    let mut s = store(minutes(0..3, 1.0, 1.0));
    let v = s.version();
    s.put(Minute {
        t_ms: BASE + M,
        buy: 5.0,
        sell: 0.0,
    });
    assert!(s.version() > v);
    assert_eq!(s.minutes().len(), 3);
    assert_eq!(s.sum(BASE, BASE + 2 * M), (6.0, 1.0, 2));
    assert_eq!(s.get(BASE + 5 * M), None);
}

// T13 -----------------------------------------------------------------------

#[test]
fn t13_without_a_cache_folder_unsaved_minutes_are_dropped_and_said_once() {
    let mut s = Store::open("BTC", None);
    put_all(&mut s, minutes(0..3, 1.0, 1.0));
    assert!(s.flush_at(0).is_some(), "said once");
    assert_eq!(s.unsaved_len(), 0, "dropped");
    put_all(&mut s, minutes(3..400, 1.0, 1.0));
    assert_eq!(s.flush_all(0), None, "returns, quietly");
    assert_eq!(s.unsaved_len(), 0);
    assert_eq!(s.minutes().len(), 400, "memory still works");
}

#[test]
fn t13_a_failing_write_backs_off_and_a_coin_switch_still_tries_once() {
    let dir = tmp_dir("backoff");
    let mut s = Store::open("BTC", Some(&dir));
    put_all(&mut s, minutes(0..2, 1.0, 1.0));
    let path = dir.join("flow-BTC.csv");
    std::fs::create_dir(&path).unwrap(); // a folder where the file should be
    assert!(s.flush_at(1_000).is_some(), "the first failure is said");
    assert_eq!(
        s.flush_at(1_000 + RETRY_WRITE_MS),
        None,
        "later ones stay quiet"
    );
    std::fs::remove_dir(&path).unwrap();
    assert_eq!(s.flush_at(1_000 + RETRY_WRITE_MS + 1), None);
    assert!(!path.exists(), "no attempt inside the wait");
    assert_eq!(s.flush_all(1_000 + RETRY_WRITE_MS + 2), None);
    assert_eq!(lines(&path), 2, "the switch wrote anyway");
    assert_eq!(s.unsaved_len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn t13_flush_all_stops_at_the_first_failure() {
    let dir = tmp_dir("stop");
    let mut s = Store::open("BTC", Some(&dir));
    put_all(&mut s, minutes(0..(3 * FLUSH_BATCH as i64), 1.0, 1.0));
    std::fs::create_dir(dir.join("flow-BTC.csv")).unwrap();
    assert!(s.flush_all(0).is_some());
    assert_eq!(s.unsaved_len(), 3 * FLUSH_BATCH, "nothing lost from memory");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn t13_flush_writes_a_batch_at_a_time_and_flush_all_writes_the_rest() {
    let dir = tmp_dir("batch");
    let mut s = Store::open("BTC", Some(&dir));
    put_all(&mut s, minutes(0..(2 * FLUSH_BATCH as i64 + 50), 1.0, 1.0));
    let path = dir.join("flow-BTC.csv");
    assert_eq!(s.flush_at(0), None);
    assert_eq!(lines(&path), FLUSH_BATCH);
    assert_eq!(s.flush_all(0), None);
    assert_eq!(lines(&path), 2 * FLUSH_BATCH + 50);
    let back = Store::open("BTC", Some(&dir));
    assert_eq!(back.minutes(), s.minutes());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn t13_a_half_written_last_line_is_cut_off_when_the_file_opens() {
    let dir = tmp_dir("torn");
    let path = dir.join("flow-BTC.csv");
    std::fs::write(&path, format!("{},1.5,2.5\n{},12.5,3", BASE, BASE + M)).unwrap();
    let mut s = Store::open("BTC", Some(&dir));
    assert_eq!(s.minutes().len(), 1, "the half line is not trusted");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        format!("{BASE},1.5,2.5\n")
    );
    assert!(!s.take_notes().is_empty(), "the cut is reported");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn t13_parse_skips_bad_lines_and_the_last_duplicate_wins() {
    let text = format!(
        "{a},1,2\nnot a line\n{b},3,4\n{a},5,6\n\n{c},-1,2\n{d},1\n{e},NaN,1\n{f},1,2\n{a}x,1,2\n",
        a = BASE,
        b = BASE + M,
        c = BASE + 2 * M,
        d = BASE + 3 * M,
        e = BASE + 4 * M,
        f = BASE + 30_000
    );
    let p = parse_minutes(&text);
    assert_eq!(p.lines, 10 - 1, "blank line is not counted");
    assert_eq!(p.bad, 6);
    let want = vec![
        Minute {
            t_ms: BASE,
            buy: 5.0,
            sell: 6.0,
        },
        Minute {
            t_ms: BASE + M,
            buy: 3.0,
            sell: 4.0,
        },
    ];
    assert_eq!(p.minutes, want);
}

#[test]
fn t13_compaction_keeps_the_newest_value_of_each_minute() {
    let dir = tmp_dir("compact");
    let path = dir.join("flow-BTC.csv");
    let mut text = String::new();
    for k in 0..(COMPACT_LINES as i64 + 10) {
        text.push_str(&format!("{},{},1\n", BASE + (k % 1000) * M, k));
    }
    std::fs::write(&path, text).unwrap();
    let s = Store::open("BTC", Some(&dir));
    assert_eq!(s.minutes().len(), 1000);
    assert_eq!(lines(&path), 1000);
    assert!(!dir.join("flow-BTC.csv.tmp").exists());
    let newest = (COMPACT_LINES as i64 + 9) / 1000 * 1000 + 9;
    assert_eq!(s.get(BASE + 9 * M).map(|m| m.buy), Some(newest as f64));
    let v = minutes(0..10, 1.0, 1.0);
    assert_eq!(keep_newest(v.clone(), 4), v[6..].to_vec());
    assert_eq!(keep_newest(v.clone(), 20), v);
    assert_eq!((KEEP_MINUTES, COMPACT_LINES), (400_000, 500_000));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn render_and_parse_round_trip_exactly() {
    let v = vec![
        Minute {
            t_ms: BASE,
            buy: 0.1 + 0.2,
            sell: 1e-9,
        },
        Minute {
            t_ms: BASE + M,
            buy: 12345.678901234567,
            sell: 0.0,
        },
    ];
    let p = parse_minutes(&render_minutes(&v));
    assert_eq!(p.minutes, v);
    assert_eq!(p.bad, 0);
}

#[test]
fn the_file_round_trips_and_survives_garbage() {
    let dir = tmp_dir("roundtrip");
    let mut s = Store::open("BTC", Some(&dir));
    put_all(&mut s, minutes(0..3, 2.0, 0.0));
    assert_eq!(s.flush_at(0), None);
    let path = dir.join("flow-BTC.csv");
    append_file(&path, "garbage\n").unwrap();
    let mut back = Store::open("BTC", Some(&dir));
    assert_eq!(back.candle_flow(BASE, 3 * M), Some((6.0, 0.0)));
    assert!(!back.take_notes().is_empty(), "skipped line reported");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn each_coin_has_its_own_file() {
    let dir = tmp_dir("coins");
    let mut a = Store::open("BTC", Some(&dir));
    put_all(&mut a, minutes(0..2, 1.0, 1.0));
    a.flush_at(0);
    let b = Store::open("kPEPE", Some(&dir));
    assert_eq!((b.minutes().len(), b.coin()), (0, "kPEPE"));
    assert!(!dir.join("flow-kPEPE.csv").exists());
    assert_eq!(Store::open("BTC", Some(&dir)).minutes().len(), 2);
    assert_eq!(flow_file_name("../ETH"), "flow-_2e_2e_2fETH.csv");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_append_cuts_a_half_written_line_and_never_completes_it() {
    let dir = tmp_dir("join");
    let path = dir.join("flow-BTC.csv");
    std::fs::write(&path, "abc").unwrap();
    append_file(&path, "1,2,3\n").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "1,2,3\n");
    std::fs::write(&path, "1,2,3\n4,5").unwrap();
    append_file(&path, "7,8,9\n").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "1,2,3\n7,8,9\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A write that stops after `n` bytes, as on a full disk.
fn stops_after(n: usize) -> impl FnOnce(&mut std::fs::File, &[u8]) -> std::io::Result<()> {
    move |f, bytes| {
        f.write_all(&bytes[..n.min(bytes.len())])?;
        Err(std::io::Error::other("disk full"))
    }
}

#[test]
fn a_failed_append_leaves_no_bytes_behind() {
    let dir = tmp_dir("failed");
    let path = dir.join("flow-BTC.csv");
    let before = format!("{BASE},1,1\n");
    std::fs::write(&path, &before).unwrap();
    let text = format!("{},12.345,6.789\n", BASE + M);
    assert!(append_with(&path, &text, stops_after(20)).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Reviewer case: a torn copy of a minute stays on disk (a failed write whose
/// cut back also failed), then a second write fails before reaching that
/// minute again. The minute must come back absent or exact, never as 6.
#[test]
fn two_failed_appends_never_turn_a_torn_line_into_a_minute() {
    let dir = tmp_dir("torn2");
    let path = dir.join("flow-BTC.csv");
    let mk = format!("{},12.345,6.789\n", BASE + M);
    let torn = &mk[..mk.len() - 5];
    assert!(torn.ends_with(",6"));
    std::fs::write(&path, format!("{BASE},1,1\n{torn}")).unwrap();
    let batch = format!("{mk}{},2,2\n", BASE + 2 * M);
    for n in [0, 1, 3, 10] {
        assert!(append_with(&path, &batch, stops_after(n)).is_err());
    }
    let back = Store::open("BTC", Some(&dir));
    assert_eq!(back.get(BASE).map(|m| (m.buy, m.sell)), Some((1.0, 1.0)));
    let got = back.get(BASE + M).map(|m| (m.buy, m.sell));
    assert!(got.is_none_or(|v| v == (12.345, 6.789)), "{got:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_amended_minute_is_never_the_one_dropped_when_unsaved_overflows() {
    let mut s = Store::new("BTC");
    put_all(&mut s, minutes(0..2, 1.0, 1.0));
    s.put(Minute {
        t_ms: BASE,
        buy: 2.0,
        sell: 1.0,
    });
    put_all(&mut s, minutes(2..(MAX_UNSAVED as i64 + 5), 1.0, 1.0));
    assert_eq!(s.unsaved_len(), MAX_UNSAVED);
    assert_eq!(s.unsaved.get(&BASE).map(|m| m.buy), Some(2.0));
    assert!(
        !s.unsaved.contains_key(&(BASE + M)),
        "the oldest plain one went"
    );
}

// T15 -----------------------------------------------------------------------

fn wavy_bars(volume: impl Fn(f64) -> f64) -> Vec<Bar> {
    (0..600)
        .map(|k| {
            let x = k as f64;
            let c = 100.0 + 8.0 * (x / 17.0).sin() + 3.0 * (x / 5.0).cos();
            Bar::ohlcv(BASE + k * M, c - 0.2, c + 1.0, c - 1.0, c, volume(x))
        })
        .collect()
}

#[test]
fn t15_a_preset_without_flow_nodes_backtests_identically_with_recorded_flow() {
    use kronos_backtest::{Config, run};
    let preset = kronos_core::Preset::example_band_reclaim("BTC");
    let compiled = preset.check().expect("example compiles");
    let bars = wavy_bars(|_| 10.0);
    let with = store(minutes(0..600, 6.0, 4.0)).apply(&bars, M);
    assert!(with.iter().all(|b| b.buy_volume == Some(6.0)));
    let cfg = Config::default();
    let a = run(&preset, &compiled, &bars, &cfg);
    let b = run(&preset, &compiled, &with, &cfg);
    assert!(!a.trades.is_empty(), "the fixture must trade");
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}

/// A preset that reads volume and a volume average, but no order flow.
fn volume_preset() -> kronos_core::Preset {
    use kronos_core::{Field, Node, Op};
    let n = |id: &str, op: Op, inputs: &[&str]| Node {
        id: id.into(),
        op,
        inputs: inputs.iter().map(|s| s.to_string()).collect(),
        label: String::new(),
        pos: [0.0, 0.0],
    };
    let mut p = kronos_core::Preset::example_band_reclaim("BTC");
    p.graph.nodes = vec![
        n(
            "close",
            Op::Field {
                field: Field::Close,
            },
            &[],
        ),
        n(
            "vol",
            Op::Field {
                field: Field::Volume,
            },
            &[],
        ),
        n("vavg", Op::Sma { len: 20 }, &["vol"]),
        n("rsi", Op::Rsi { len: 14 }, &["close"]),
        n("floor", Op::Const { value: 50.0 }, &[]),
        n("low", Op::Lt, &["rsi", "floor"]),
        n("busy", Op::Gt, &["vol", "vavg"]),
    ];
    p.conditions = vec!["low".into(), "busy".into()];
    p
}

#[test]
fn t15_volume_rules_ignore_the_recorded_split_even_when_it_differs_from_volume() {
    use kronos_backtest::{Config, run};
    let preset = volume_preset();
    let compiled = preset.check().expect("volume preset compiles");
    let bars = wavy_bars(|x| 10.0 + 6.0 * (x / 7.0).sin());
    // Splits whose sum is far from the candle volume, so the check rejects some
    // candles and a leak of buy_volume into a volume op would show.
    let mut flow = minutes(0..600, 5.0, 5.0);
    for m in flow.iter_mut().step_by(3) {
        m.buy = 40.0;
    }
    let with = store(flow).apply(&bars, M);
    assert!(with.iter().any(|b| b.buy_volume.is_none()), "some rejected");
    assert!(with.iter().any(|b| b.buy_volume.is_some()), "some applied");
    let cfg = Config::default();
    let a = run(&preset, &compiled, &bars, &cfg);
    let b = run(&preset, &compiled, &with, &cfg);
    assert!(!a.trades.is_empty(), "the fixture must trade");
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}
