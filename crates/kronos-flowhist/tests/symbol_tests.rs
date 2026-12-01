// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Coin names, symbols and intervals.

use kronos_flowhist::error::FlowError;
use kronos_flowhist::symbol::{DAY_MS, HOUR_MS, MINUTE_MS, WEEK_MS};
use kronos_flowhist::{interval_ms, source_interval, symbol};

#[test]
fn coins_to_symbols() {
    let cases = [
        ("BTC", "BTCUSDT"),
        ("btc", "BTCUSDT"),
        ("Eth", "ETHUSDT"),
        ("HYPE", "HYPEUSDT"),
        ("kPEPE", "1000PEPEUSDT"),
        ("kBONK", "1000BONKUSDT"),
        ("kSHIB", "1000SHIBUSDT"),
        ("kas", "KASUSDT"),
        ("k", "KUSDT"),
        ("KPEPE", "KPEPEUSDT"),
        ("kPEPe", "KPEPEUSDT"),
        ("k1INCH", "K1INCHUSDT"),
        ("1INCH", "1INCHUSDT"),
        ("ABCDEFGHIJKL", "ABCDEFGHIJKLUSDT"),
    ];
    for (coin, want) in cases {
        assert_eq!(symbol(coin).unwrap(), want, "{coin}");
    }
}

#[test]
fn bad_coins() {
    for bad in [
        "",
        "ABCDEFGHIJKLM",
        "BTC&x=1",
        "B C",
        "BTC-USD",
        "BTC/USDT",
        "ÉTH",
        "BTC\n",
        "../",
        "btc?",
        "%41",
    ] {
        assert!(matches!(symbol(bad), Err(FlowError::BadCoin(_))), "{bad:?}");
    }
}

#[test]
fn intervals() {
    assert_eq!(interval_ms("1m"), Some(MINUTE_MS));
    assert_eq!(interval_ms("5m"), Some(300_000));
    assert_eq!(interval_ms("15m"), Some(900_000));
    assert_eq!(interval_ms("1h"), Some(HOUR_MS));
    assert_eq!(interval_ms("4h"), Some(14_400_000));
    assert_eq!(interval_ms("1d"), Some(DAY_MS));
    assert_eq!(interval_ms("1w"), Some(WEEK_MS));
    assert_eq!(WEEK_MS, 604_800_000);
    for bad in ["", "2h", "1M", "1W", "4H", "3m", "1d "] {
        assert_eq!(interval_ms(bad), None, "{bad:?}");
    }
    assert_eq!(source_interval("1w"), "1d");
    for same in ["1m", "5m", "15m", "1h", "4h", "1d"] {
        assert_eq!(source_interval(same), same);
    }
}
