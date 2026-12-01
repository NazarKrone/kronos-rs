// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use kronos_options::black76::MS_PER_YEAR;
use kronos_options::exposure::{by_strike, flip_level, gex_profile, totals};
use kronos_options::types::{Chain, OptionRow, Venue};

const NOW: i64 = 1_800_000_000_000;
/// 0.25 years after NOW.
const EXP: i64 = NOW + (MS_PER_YEAR as i64) / 4;
const DAY_MS: i64 = 86_400_000;

fn row(strike: f64, call: bool, oi: f64, forward: f64, expiry_ms: i64) -> OptionRow {
    OptionRow {
        expiry_ms,
        strike,
        call,
        oi_coins: oi,
        iv: 0.5,
        forward,
    }
}

fn chain(spot: f64, rows: Vec<OptionRow>) -> Chain {
    Chain {
        venue: Venue::Bybit,
        coin: "BTC".into(),
        time_ms: NOW,
        spot,
        rows,
        skipped: 0,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

/// One call and one put, K = F = spot = 100, iv 0.5, t = 0.25 y, 10 coins each.
/// d1 = (ln 1 + 0.5 * 0.25 * 0.25) / (0.5 * 0.5) = 0.125.
/// N(0.125) = 0.5497382248301128, pdf(0.125) = 0.3958376869447495.
/// gamma = 0.39584 / (100 * 0.5 * 0.5) = 0.01583350747778998 per USD per coin.
/// call DEX = 0.54974 * 10 * 100 = 549.7382248301128 USD
/// put DEX = (0.54974 - 1) * 10 * 100 = -450.2617751698872 USD
/// call GEX = 0.0158335 * 100 * 0.01 * 10 * 100 = 15.833507477789983 USD per 1%
fn atm_pair() -> Chain {
    chain(
        100.0,
        vec![
            row(100.0, true, 10.0, 100.0, EXP),
            row(100.0, false, 10.0, 100.0, EXP),
        ],
    )
}

#[test]
fn hand_computed_pair() {
    let s = by_strike(&atm_pair(), NOW, None);
    assert_eq!(s.len(), 1);
    let r = &s[0];
    assert_eq!(r.strike, 100.0);
    assert_eq!((r.call_oi_coins, r.put_oi_coins), (10.0, 10.0));
    assert!(close(r.call_dex_usd, 549.738_224_830_112_8));
    assert!(close(r.put_dex_usd, -450.261_775_169_887_2));
    assert!(close(
        r.net_dex_usd,
        549.738_224_830_112_8 - 450.261_775_169_887_2
    ));
    assert!(close(r.call_gex_usd_per_1pct, 15.833_507_477_789_983));
    assert!(close(r.put_gex_usd_per_1pct, -15.833_507_477_789_983));
    assert!(r.net_gex_usd_per_1pct.abs() < 1e-9);
    let t = totals(&atm_pair(), NOW, None);
    assert_eq!((t.rows_used, t.rows_skipped), (2, 0));
    assert_eq!(t.top_call_gamma_strike, Some(100.0));
    assert_eq!(t.top_put_gamma_strike, Some(100.0));
    assert!(close(t.net_dex_usd, r.net_dex_usd));
}

#[test]
fn doubling_open_interest_doubles_everything() {
    let a = totals(&atm_pair(), NOW, None);
    let mut c = atm_pair();
    c.rows = c
        .rows
        .iter()
        .map(|r| OptionRow {
            oi_coins: r.oi_coins * 2.0,
            ..r.clone()
        })
        .collect();
    let b = totals(&c, NOW, None);
    assert!(close(b.net_dex_usd, 2.0 * a.net_dex_usd));
    assert!(close(b.call_oi_coins, 2.0 * a.call_oi_coins));
    let sa = by_strike(&atm_pair(), NOW, None);
    let sb = by_strike(&c, NOW, None);
    assert!(close(
        sb[0].call_gex_usd_per_1pct,
        2.0 * sa[0].call_gex_usd_per_1pct
    ));
    assert!(close(sb[0].put_dex_usd, 2.0 * sa[0].put_dex_usd));
}

#[test]
fn scaling_prices_by_ten_scales_dollar_exposure_by_ten() {
    let base = chain(
        100.0,
        vec![
            row(90.0, true, 3.0, 101.0, EXP),
            row(95.0, false, 5.0, 101.0, EXP),
        ],
    );
    let big = chain(
        1_000.0,
        vec![
            row(900.0, true, 3.0, 1_010.0, EXP),
            row(950.0, false, 5.0, 1_010.0, EXP),
        ],
    );
    let (a, b) = (totals(&base, NOW, None), totals(&big, NOW, None));
    assert!(close(b.net_gex_usd_per_1pct, 10.0 * a.net_gex_usd_per_1pct));
    assert!(close(b.net_dex_usd, 10.0 * a.net_dex_usd));
    assert_eq!(b.top_call_gamma_strike, Some(900.0));
}

#[test]
fn expiry_filter_in_days() {
    let soon = NOW + 2 * DAY_MS;
    let c = chain(
        100.0,
        vec![
            row(100.0, true, 1.0, 100.0, soon),
            row(100.0, true, 7.0, 100.0, EXP),
        ],
    );
    assert_eq!(totals(&c, NOW, Some(3.0)).call_oi_coins, 1.0);
    assert_eq!(totals(&c, NOW, Some(3.0)).rows_used, 1);
    assert_eq!(totals(&c, NOW, None).call_oi_coins, 8.0);
    assert_eq!(totals(&c, NOW, Some(2.0)).rows_used, 1); // the edge is included
    assert_eq!(totals(&c, NOW, Some(1.0)).rows_used, 0);
    assert_eq!(totals(&c, NOW, Some(f64::NAN)).rows_used, 0);
}

/// Call at 110 and put at 90, equal oi, iv and expiry, spot = forward = 100.
/// Net gamma is zero where pdf(d1(110)) = pdf(d1(90)), so d1(110) = -d1(90),
/// which gives F = sqrt(110 * 90) * exp(-iv^2 t / 2) = 96.43748919301773.
/// Linear interpolation on the 0.005 grid lands within 0.0002 of it.
#[test]
fn flip_level_on_a_known_chain() {
    let c = chain(
        100.0,
        vec![
            row(110.0, true, 10.0, 100.0, EXP),
            row(90.0, false, 10.0, 100.0, EXP),
        ],
    );
    let p = gex_profile(&c, NOW, None);
    assert_eq!(p.len(), 121);
    assert!(close(p[0].0, 70.0) && close(p[120].0, 130.0));
    let flip = flip_level(&p, c.spot).unwrap();
    assert!((flip - 96.437_489_193_017_73).abs() < 1e-3, "flip {flip}");
}

#[test]
fn flip_picks_the_crossing_nearest_spot() {
    let p = vec![
        (90.0, -1.0),
        (95.0, 1.0),
        (100.0, 1.0),
        (105.0, 1.0),
        (110.0, -1.0),
    ];
    assert_eq!(flip_level(&p, 101.0), Some(107.5));
    assert_eq!(flip_level(&p, 93.0), Some(92.5));
    assert_eq!(flip_level(&[(1.0, 1.0), (2.0, 0.0), (3.0, 1.0)], 2.0), None);
    assert_eq!(
        flip_level(&[(1.0, -1.0), (2.0, 0.0), (3.0, 1.0)], 2.0),
        Some(2.0)
    );
    assert_eq!(flip_level(&[], 2.0), None);
}

#[test]
fn profile_at_one_equals_the_total() {
    let c = chain(
        100.0,
        vec![
            row(110.0, true, 10.0, 101.0, EXP),
            row(90.0, false, 4.0, 101.0, EXP),
            row(100.0, true, 2.0, 100.5, NOW + 3 * DAY_MS),
        ],
    );
    let p = gex_profile(&c, NOW, None);
    let at_one = p.iter().find(|(x, _)| *x == c.spot).unwrap();
    assert!(close(at_one.1, totals(&c, NOW, None).net_gex_usd_per_1pct));
}

#[test]
fn empty_chain() {
    let c = chain(100.0, vec![]);
    assert!(by_strike(&c, NOW, None).is_empty());
    let t = totals(&c, NOW, None);
    assert_eq!((t.rows_used, t.rows_skipped), (0, 0));
    assert_eq!(t.net_gex_usd_per_1pct, 0.0);
    assert_eq!(t.top_call_gamma_strike, None);
    assert_eq!(flip_level(&gex_profile(&c, NOW, None), c.spot), None);
}

#[test]
fn every_row_unusable() {
    // Expired at NOW, and a zero iv row: no greeks for any row.
    let mut bad_iv = row(100.0, false, 1.0, 100.0, EXP);
    bad_iv.iv = 0.0;
    let c = chain(100.0, vec![row(100.0, true, 1.0, 100.0, NOW), bad_iv]);
    assert!(by_strike(&c, NOW, None).is_empty());
    let t = totals(&c, NOW, None);
    assert_eq!((t.rows_used, t.rows_skipped), (0, 2));
    assert!(gex_profile(&c, NOW, None).iter().all(|(_, g)| *g == 0.0));
}

#[test]
fn strikes_are_merged_and_sorted() {
    let c = chain(
        100.0,
        vec![
            row(120.0, true, 1.0, 100.0, EXP),
            row(80.0, false, 1.0, 100.0, EXP),
            row(120.0, true, 2.0, 100.0, NOW + 5 * DAY_MS),
        ],
    );
    let s = by_strike(&c, NOW, None);
    assert_eq!(
        s.iter().map(|r| r.strike).collect::<Vec<_>>(),
        vec![80.0, 120.0]
    );
    assert_eq!(s[1].call_oi_coins, 3.0);
    assert!(s[0].put_dex_usd < 0.0 && s[1].call_dex_usd > 0.0);
}

#[test]
fn overflowing_rows_are_skipped_not_infinite() {
    // 0.55 * 1e307 coins * 100 USD overflows to infinity. (This test used
    // spot 1e300 before; such a spot now puts even the normal row above
    // MAX_ROW_EXPOSURE_USD.)
    let c = chain(
        100.0,
        vec![
            row(100.0, true, 1e307, 100.0, EXP),
            row(100.0, true, 1.0, 100.0, EXP),
        ],
    );
    let t = totals(&c, NOW, None);
    assert_eq!((t.rows_used, t.rows_skipped), (1, 1));
    assert!(t.net_gex_usd_per_1pct.is_finite());
}

#[test]
fn absurd_rows_are_skipped_and_totals_stay_finite() {
    // Reviewer probe: five call rows of 1e303 coins at K = F = spot = 60000.
    // Each row alone is finite (about 1.6e307 USD of delta); five would sum
    // to infinity. A row of 1e20 coins (about 3e24 USD) is also absurd.
    let mut rows = vec![row(60_000.0, true, 1e303, 60_000.0, EXP); 5];
    rows.push(row(60_000.0, true, 1e20, 60_000.0, EXP));
    rows.push(row(60_000.0, true, 1.0, 60_000.0, EXP));
    let c = chain(60_000.0, rows);
    let t = totals(&c, NOW, None);
    assert_eq!((t.rows_used, t.rows_skipped), (1, 6));
    assert!(t.net_dex_usd.is_finite() && t.net_gex_usd_per_1pct.is_finite());
    assert!(t.net_dex_usd < 60_000.0);
}

#[test]
fn empty_sums_are_positive_zero() {
    let c = chain(100.0, vec![]);
    let t = totals(&c, NOW, None);
    for v in [
        t.net_gex_usd_per_1pct,
        t.net_dex_usd,
        t.call_oi_coins,
        t.put_oi_coins,
    ] {
        assert!(v == 0.0 && v.is_sign_positive(), "{v:?}");
    }
    assert!(
        gex_profile(&c, NOW, None)
            .iter()
            .all(|(_, g)| g.is_sign_positive())
    );
}
