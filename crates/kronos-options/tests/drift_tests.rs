// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use kronos_options::drift::{TradeBook, drift, net_premium, utc_day_start};
use kronos_options::types::OptionTrade;

fn t(id: u32, time_ms: i64, call: bool, buy: bool, usd: f64) -> OptionTrade {
    OptionTrade {
        id: format!("id{id}"),
        time_ms,
        expiry_ms: 2_000_000_000_000,
        strike: 60_000.0,
        call,
        taker_buy: buy,
        premium_usd: usd,
        size_coins: usd / 1_000.0,
        index: 58_000.0 + f64::from(id),
        block: false,
    }
}

fn sample() -> Vec<OptionTrade> {
    vec![
        t(1, 1_000, true, true, 100.0),
        t(2, 1_005, false, false, 50.0),
        t(3, 1_012, true, false, 30.0),
        t(4, 1_020, false, true, 20.0),
        t(5, 1_021, true, true, 5.0),
    ]
}

#[test]
fn taker_buys_add_and_sells_subtract() {
    let mut b = TradeBook::new();
    assert_eq!(b.insert(sample()), 5);
    let pts = drift(&b, 1_000, 10, true);
    // Buckets [1000,1010), [1010,1020), [1020,1030); time_ms is the bucket end.
    assert_eq!(
        pts.iter().map(|p| p.time_ms).collect::<Vec<_>>(),
        vec![1_010, 1_020, 1_030]
    );
    assert_eq!((pts[0].call_net_usd, pts[0].put_net_usd), (100.0, -50.0));
    assert_eq!((pts[1].call_net_usd, pts[1].put_net_usd), (70.0, -50.0));
    assert_eq!((pts[2].call_net_usd, pts[2].put_net_usd), (75.0, -30.0));
    assert!((pts[2].call_net_coins - 0.075).abs() < 1e-12);
    assert!((pts[2].put_net_coins + 0.03).abs() < 1e-12);
    assert_eq!(pts[2].index, 58_005.0); // index of the last trade in the bucket
}

#[test]
fn overlapping_pages_are_deduplicated() {
    let all = sample();
    let mut b = TradeBook::new();
    assert_eq!(b.insert(all[..3].to_vec()), 3);
    assert_eq!(b.insert(all[1..].to_vec()), 2);
    assert_eq!(b.len(), 5);
    let mut once = TradeBook::new();
    once.insert(all);
    assert_eq!(drift(&b, 0, 7, true), drift(&once, 0, 7, true));
}

#[test]
fn input_order_does_not_matter() {
    let mut shuffled = sample();
    shuffled.reverse();
    shuffled.swap(0, 3);
    let (mut a, mut b) = (TradeBook::new(), TradeBook::new());
    a.insert(sample());
    b.insert(shuffled);
    assert_eq!(drift(&a, 900, 4, true), drift(&b, 900, 4, true));
    // Two trades at the same millisecond in either order.
    let same = vec![t(8, 1_000, true, true, 1.0), t(9, 1_000, true, true, 2.0)];
    let mut c = TradeBook::new();
    c.insert(same.iter().rev().cloned());
    let mut d = TradeBook::new();
    d.insert(same);
    assert_eq!(drift(&c, 0, 1, true), drift(&d, 0, 1, true));
}

#[test]
fn block_trades_in_and_out() {
    let mut big = t(6, 1_001, true, true, 1_000.0);
    big.block = true;
    let mut b = TradeBook::new();
    b.insert(sample().into_iter().chain([big]));
    assert_eq!(drift(&b, 0, 1_000_000, true)[0].call_net_usd, 1_075.0);
    assert_eq!(drift(&b, 0, 1_000_000, false)[0].call_net_usd, 75.0);
    assert_eq!(
        net_premium(&[t(1, 1, true, true, 2.0)], false).call_net_usd,
        2.0
    );
}

#[test]
fn the_cap_drops_the_oldest() {
    let mut b = TradeBook::with_cap(3);
    b.insert(sample());
    assert_eq!(b.len(), 3);
    assert!(b.truncated());
    assert_eq!(b.oldest_ms(), Some(1_012));
    assert_eq!(b.newest_ms(), Some(1_021));
    // A dropped trade that comes back is older than all kept ones: dropped again.
    b.insert([t(1, 1_000, true, true, 100.0)]);
    assert_eq!(b.oldest_ms(), Some(1_012));
    assert_eq!(b.len(), 3);
}

#[test]
fn bucket_edges_and_from() {
    let mut b = TradeBook::new();
    b.insert(sample());
    // A trade exactly on a bucket edge opens the next bucket.
    let pts = drift(&b, 1_000, 5, true);
    assert_eq!(
        pts.iter().map(|p| p.time_ms).collect::<Vec<_>>(),
        vec![1_005, 1_010, 1_015, 1_025]
    );
    // Trades before from_ms are left out of the running totals.
    let late = drift(&b, 1_012, 100, true);
    assert_eq!(late.len(), 1);
    assert_eq!(late[0].call_net_usd, -25.0);
    assert_eq!(late[0].put_net_usd, 20.0);
}

#[test]
fn empty_and_degenerate() {
    let b = TradeBook::new();
    assert!(b.is_empty());
    assert_eq!(b.oldest_ms(), None);
    assert!(drift(&b, 0, 10, true).is_empty());
    let mut c = TradeBook::new();
    c.insert(sample());
    assert!(drift(&c, 0, 0, true).is_empty());
    assert!(drift(&c, 0, -5, true).is_empty());
    assert_eq!(drift(&c, i64::MIN, i64::MAX, true).len(), 1);
    assert!(drift(&c, i64::MAX, 10, true).is_empty());
}

#[test]
fn prune_before_removes_old_trades() {
    let mut b = TradeBook::new();
    b.insert(sample());
    b.prune_before(1_012);
    assert_eq!(b.len(), 3);
    assert_eq!(b.oldest_ms(), Some(1_012));
    // Pruned ids may come back later; they are new to the book then.
    assert_eq!(b.insert([t(1, 1_000, true, true, 100.0)]), 1);
}

#[test]
fn utc_days() {
    // 2026-11-30 00:00:00 UTC is 1795996800000.
    assert_eq!(utc_day_start(1_796_067_494_960), 1_795_996_800_000);
    assert_eq!(utc_day_start(1_795_996_800_000), 1_795_996_800_000);
    assert_eq!(utc_day_start(-1), -86_400_000);
    assert_eq!(utc_day_start(i64::MIN), i64::MIN);
}
