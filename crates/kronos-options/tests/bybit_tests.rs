// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Bybit parser tests.
//! tests/fixtures/bybit-chain-btc.json: 12 rows cut from
//! the full capture bybit-tickers-btc-full.json (envelope kept).
//! tests/fixtures/bybit-trades-btc.json: the first 12 rows of
//! the full capture bybit-trades-btc-sample.json (envelope kept).
//! The full captures (public responses saved on 2026-11-30) are not part of this
//! repository.

use kronos_options::bybit::{parse_chain, parse_trades};
use kronos_options::error::OptionsError;
use kronos_options::types::Venue;
use serde_json::{Value, json};

const CHAIN: &str = include_str!("fixtures/bybit-chain-btc.json");
const TRADES: &str = include_str!("fixtures/bybit-trades-btc.json");

fn edit(raw: &str, f: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(raw).unwrap();
    f(&mut v);
    v.to_string()
}

#[test]
fn chain_fixture() {
    let c = parse_chain(CHAIN, "BTC").unwrap();
    assert_eq!(c.venue, Venue::Bybit);
    assert_eq!(c.coin, "BTC");
    assert_eq!(c.time_ms, 1_796_067_494_960);
    assert_eq!(c.spot, 58_118.246_036_53);
    // 12 rows, one with openInterest "0" (BTC-24SEP27-115000-P-USDT).
    assert_eq!(c.rows.len(), 11);
    assert_eq!(c.skipped, 0);
    let r = &c.rows[0]; // BTC-24SEP27-110000-C-USDT
    assert_eq!(r.expiry_ms, 1_821_772_800_000);
    assert_eq!(r.strike, 110_000.0);
    assert!(r.call);
    assert_eq!(r.oi_coins, 2.81);
    assert_eq!(r.iv, 0.4574);
    assert_eq!(r.forward, 60_529.0);
}

#[test]
fn lower_case_coin_argument_is_accepted() {
    assert_eq!(parse_chain(CHAIN, "btc").unwrap().rows.len(), 11);
}

#[test]
fn bad_rows_are_skipped_and_counted() {
    let raw = edit(CHAIN, |v| {
        let list = v["result"]["list"].as_array_mut().unwrap();
        list[1]["markIv"] = json!("0");
        list[2]["openInterest"] = json!("-1");
        list[3]["underlyingPrice"] = json!("abc");
        list[4]["indexPrice"] = json!("NaN");
        list[5]["symbol"] = json!("BTC-31NOV26-1-C-USDT");
        list[6]["markIv"] = json!(0.5); // a number where Bybit sends a string
        list[7].as_object_mut().unwrap().remove("openInterest");
    });
    let c = parse_chain(&raw, "BTC").unwrap();
    assert_eq!(c.skipped, 7);
    assert_eq!(c.rows.len(), 4);
}

#[test]
fn rows_expired_at_snapshot_time_are_skipped() {
    // Put the snapshot at 1DEC26 08:00 UTC: the two 1DEC26 rows have expired.
    let raw = edit(CHAIN, |v| v["time"] = json!(1_796_112_000_000_i64));
    let c = parse_chain(&raw, "BTC").unwrap();
    assert_eq!(c.skipped, 2);
    assert_eq!(c.rows.len(), 9);
}

#[test]
fn other_coins_are_left_out_without_counting() {
    let raw = edit(CHAIN, |v| {
        v["result"]["list"][1]["symbol"] = json!("ETH-24SEP27-1100-C-USDT");
    });
    let c = parse_chain(&raw, "BTC").unwrap();
    assert_eq!((c.rows.len(), c.skipped), (10, 0));
    assert!(matches!(
        parse_chain(CHAIN, "ETH"),
        Err(OptionsError::NoRows(_))
    ));
}

#[test]
fn error_envelopes() {
    let err = r#"{"retCode":10001,"retMsg":"params error","result":{},"time":1}"#;
    assert_eq!(
        parse_chain(err, "BTC"),
        Err(OptionsError::Exchange {
            code: 10001,
            message: "params error".into()
        })
    );
    let no_time = edit(CHAIN, |v| {
        v.as_object_mut().unwrap().remove("time");
    });
    assert!(matches!(
        parse_chain(&no_time, "BTC"),
        Err(OptionsError::BadEnvelope(_))
    ));
    let no_code = edit(CHAIN, |v| {
        v.as_object_mut().unwrap().remove("retCode");
    });
    assert!(matches!(
        parse_chain(&no_code, "BTC"),
        Err(OptionsError::BadEnvelope(_))
    ));
    assert!(matches!(
        parse_chain(CHAIN, "B-C"),
        Err(OptionsError::BadCoin(_))
    ));
}

#[test]
fn too_many_rows() {
    let raw = edit(CHAIN, |v| {
        let row = v["result"]["list"][1].clone();
        v["result"]["list"] = Value::Array(vec![row; 20_001]);
    });
    assert!(matches!(
        parse_chain(&raw, "BTC"),
        Err(OptionsError::TooLarge(_))
    ));
}

#[test]
fn trades_fixture() {
    let (t, skipped) = parse_trades(TRADES, "BTC").unwrap();
    assert_eq!((t.len(), skipped), (12, 0));
    // execId d74b03a2...: BTC-11DEC26-62000-C-USDT, 1 coin at 750 USDT, taker Buy.
    let a = &t[0];
    assert_eq!(a.id, "d74b03a2-c7ed-55ef-a58d-64e5c6655011");
    assert_eq!(a.time_ms, 1_796_067_494_530);
    assert_eq!(a.premium_usd, 750.0);
    assert_eq!(a.size_coins, 1.0);
    assert_eq!(a.index, 58_118.246_036_53);
    assert_eq!(a.strike, 62_000.0);
    assert!(a.call && a.taker_buy && !a.block);
    // 36a6bc4d...: 0.01 coin at 60, taker Sell, so 0.60 USD.
    let b = &t[1];
    assert!((b.premium_usd - 0.6).abs() < 1e-12);
    assert!(!b.taker_buy);
    assert_eq!(b.expiry_ms, 1_796_112_000_000);
}

#[test]
fn bad_trades_are_skipped_and_counted() {
    let raw = edit(TRADES, |v| {
        let list = v["result"]["list"].as_array_mut().unwrap();
        list[0]["size"] = json!("0");
        list[1]["price"] = json!("-1");
        list[2]["side"] = json!("Hold");
        list[3]["time"] = json!("abc");
        list[4]["isBlockTrade"] = json!("false");
        list[5]["execId"] = json!("");
        list[6]["iP"] = json!("0");
        list[7]["symbol"] = json!("ETH-1DEC26-1600-C-USDT"); // other coin: not counted
        list[8]["isBlockTrade"] = json!(true);
    });
    let (t, skipped) = parse_trades(&raw, "BTC").unwrap();
    assert_eq!(skipped, 7);
    assert_eq!(t.len(), 4);
    assert!(t.iter().any(|x| x.block));
}
