// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use kronos_options::symbol::{Instrument, expiry_ms, parse_bybit, parse_date, parse_deribit};

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

#[test]
fn bybit_anchor_from_instruments_info() {
    // bybit-instruments-info-btc.json: deliveryTime "1821772800000".
    let i = parse_bybit("BTC-24SEP27-10000-P-USDT").unwrap();
    assert_eq!(i.expiry_ms, 1_821_772_800_000);
    assert_eq!(i.coin, "BTC");
    assert_eq!(i.settle.as_deref(), Some("USDT"));
    assert_eq!(i.strike, 10_000.0);
    assert!(!i.call);
}

#[test]
fn deribit_anchor_from_get_instruments() {
    // deribit-instruments-btc-sample.json: expiration_timestamp 1796112000000.
    let i = parse_deribit("BTC-1DEC26-53000-C").unwrap();
    assert_eq!(i.expiry_ms, 1_796_112_000_000);
    assert_eq!(
        i,
        Instrument {
            coin: "BTC".into(),
            settle: None,
            expiry_ms: 1_796_112_000_000,
            strike: 53_000.0,
            call: true,
        }
    );
}

#[test]
fn bybit_without_settle_suffix() {
    let i = parse_bybit("BTC-1DEC26-57000-C").unwrap();
    assert_eq!(i.settle, None);
    assert_eq!(i.expiry_ms, 1_796_112_000_000);
    assert!(i.call);
}

#[test]
fn deribit_linear_names_and_decimal_strikes() {
    let sol = parse_deribit("SOL_USDC-2DEC26-78-C").unwrap();
    assert_eq!(sol.coin, "SOL");
    assert_eq!(sol.settle.as_deref(), Some("USDC"));
    assert_eq!(sol.strike, 78.0);
    assert_eq!(sol.expiry_ms, 1_796_112_000_000 + DAY_MS);
    let trx = parse_deribit("TRX_USDC-2DEC26-0d295-P").unwrap();
    assert_eq!(trx.coin, "TRX");
    assert!((trx.strike - 0.295).abs() < 1e-12);
    assert!(!trx.call);
    let xrp = parse_deribit("XRP_USDC-1DEC26-1d02-P").unwrap();
    assert!((xrp.strike - 1.02).abs() < 1e-12);
}

#[test]
fn deribit_rejects_dot_and_bybit_rejects_d() {
    assert!(parse_deribit("TRX_USDC-2DEC26-0.295-P").is_none());
    assert!(parse_bybit("TRX-2DEC26-0d295-P-USDT").is_none());
}

#[test]
fn expiry_is_eight_utc() {
    // 2026-12-01 00:00:00 UTC is 1796083200000.
    assert_eq!(
        expiry_ms(2026, 12, 1),
        Some(1_796_083_200_000 + 8 * HOUR_MS)
    );
    // 2000-01-01 08:00 UTC.
    assert_eq!(expiry_ms(2000, 1, 1), Some(946_713_600_000));
    // 2099-12-31 08:00 UTC.
    assert_eq!(expiry_ms(2099, 12, 31), Some(4_102_387_200_000));
    // Outside 2000 to 2099 or impossible dates.
    assert_eq!(expiry_ms(1999, 12, 31), None);
    assert_eq!(expiry_ms(2100, 1, 1), None);
    assert_eq!(expiry_ms(2026, 13, 1), None);
    assert_eq!(expiry_ms(2026, 0, 1), None);
    assert_eq!(expiry_ms(2026, 4, 31), None);
}

#[test]
fn leap_days() {
    assert!(parse_date("29FEB28").is_some());
    assert!(parse_date("29FEB00").is_some()); // 2000 is a leap year
    assert!(parse_date("29FEB27").is_none());
    assert!(parse_date("30FEB28").is_none());
    assert_eq!(
        parse_date("1MAR28").unwrap() - parse_date("28FEB28").unwrap(),
        2 * DAY_MS
    );
}

#[test]
fn every_month_name() {
    let names = [
        "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
    ];
    let last_day = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for (i, name) in names.iter().enumerate() {
        let month = i as u32 + 1;
        let first = parse_date(&format!("1{name}27")).unwrap();
        assert_eq!(Some(first), expiry_ms(2027, month, 1), "{name}");
        let end = last_day[i];
        assert!(parse_date(&format!("{end}{name}27")).is_some(), "{name}");
        assert!(
            parse_date(&format!("{}{name}27", end + 1)).is_none(),
            "{name}"
        );
    }
}

#[test]
fn lower_case_is_rejected() {
    assert!(parse_bybit("btc-1DEC26-57000-C-USDT").is_none());
    assert!(parse_bybit("BTC-1dec26-57000-C-USDT").is_none());
    assert!(parse_bybit("BTC-1DEC26-57000-c-USDT").is_none());
    assert!(parse_deribit("sol_usdc-2DEC26-78-C").is_none());
    assert!(parse_date("1dec26").is_none());
}

#[test]
fn garbage_is_rejected() {
    let bad = [
        "",
        "-",
        "BTC",
        "BTC-1DEC26-57000",
        "BTC-1DEC26-57000-X",
        "BTC-0DEC26-57000-C",
        "BTC-32DEC26-57000-C",
        "BTC-001DEC26-57000-C",
        "BTC-1XYZ26-57000-C",
        "BTC-1DEC2-57000-C",
        "BTC-1DEC266-57000-C",
        "BTC-1DEC26-0-C",
        "BTC-1DEC26--C",
        "BTC-1DEC26-5e3-C",
        "BTC-1DEC26-+5-C",
        "BTC-1DEC26-57000-C-USDT-X",
        "BTC-1DEC26-57000-C-",
        "BTC-1DEC26-1d2d3-C",
        "BTC-1DEC26-d5-C",
        "BTC-1DEC26-5d-C",
        "B C-1DEC26-57000-C",
        "ÄBC-1DEC26-57000-C",
        "TOOLONGCOINX-1DEC26-57000-C",
        "BTC-1DEC26-99999999999999999999999-C",
    ];
    for name in bad {
        assert!(parse_deribit(name).is_none(), "deribit accepted {name:?}");
        assert!(parse_bybit(name).is_none(), "bybit accepted {name:?}");
    }
}
