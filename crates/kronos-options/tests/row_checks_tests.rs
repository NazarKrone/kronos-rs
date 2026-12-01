// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Row and trade checks added after review: duplicate rows, unreadable
//! names, implausible iv or forward, repeated trade ids, out of range numbers.
//! Fixtures are the same cuts as in bybit_tests.rs and deribit_tests.rs.

use kronos_options::error::OptionsError;
use kronos_options::{bybit, deribit};
use serde_json::{Value, json};

const BYBIT_CHAIN: &str = include_str!("fixtures/bybit-chain-btc.json");
const BYBIT_TRADES: &str = include_str!("fixtures/bybit-trades-btc.json");
const DERIBIT_CHAIN: &str = include_str!("fixtures/deribit-chain-btc.json");
const DERIBIT_TRADES: &str = include_str!("fixtures/deribit-trades-btc.json");

fn edit(raw: &str, f: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(raw).unwrap();
    f(&mut v);
    v.to_string()
}

fn bybit_list(v: &mut Value) -> &mut Vec<Value> {
    v["result"]["list"].as_array_mut().unwrap()
}

fn deribit_list(v: &mut Value) -> &mut Vec<Value> {
    v["result"].as_array_mut().unwrap()
}

#[test]
fn bybit_duplicate_instruments_are_not_counted_twice() {
    // Unchanged fixture: 11 rows with open interest, 0 skipped.
    let raw = edit(BYBIT_CHAIN, |v| {
        let list = bybit_list(v);
        let same = list[1].clone();
        let mut differs = list[2].clone();
        differs["openInterest"] = json!("999");
        list.push(same);
        list.push(differs);
    });
    let c = bybit::parse_chain(&raw, "BTC").unwrap();
    // Identical copy: one kept, one counted. Copies that disagree: both
    // dropped and counted, since which one is right is not known.
    assert_eq!((c.rows.len(), c.skipped), (10, 3));
}

#[test]
fn deribit_duplicate_instruments_are_not_counted_twice() {
    let raw = edit(DERIBIT_CHAIN, |v| {
        let list = deribit_list(v);
        let same = list[0].clone();
        list.push(same);
    });
    let c = deribit::parse_chain(&raw, "BTC").unwrap();
    assert_eq!((c.rows.len(), c.skipped), (11, 1));
    let oi: f64 = c
        .rows
        .iter()
        .filter(|r| r.strike == 40_000.0)
        .map(|r| r.oi_coins)
        .sum();
    assert_eq!(oi, 104.1);
}

#[test]
fn bybit_unreadable_symbols_are_counted() {
    let raw = edit(BYBIT_CHAIN, |v| {
        let list = bybit_list(v);
        list[1].as_object_mut().unwrap().remove("symbol");
        list[2]["symbol"] = Value::Null;
        list[3]["symbol"] = json!("btc-1dec26-57000-c-usdt");
        list[4]["symbol"] = json!(5);
    });
    let c = bybit::parse_chain(&raw, "BTC").unwrap();
    assert_eq!((c.rows.len(), c.skipped), (7, 4));
}

#[test]
fn deribit_unreadable_names_are_counted() {
    let raw = edit(DERIBIT_CHAIN, |v| {
        let list = deribit_list(v);
        // Row 1 has open interest 0, so rows 2 and 3 are used.
        list[2].as_object_mut().unwrap().remove("instrument_name");
        list[3]["instrument_name"] = json!("btc-26mar27-40000-c");
    });
    let c = deribit::parse_chain(&raw, "BTC").unwrap();
    assert_eq!((c.rows.len(), c.skipped), (9, 2));
}

#[test]
fn trades_with_unreadable_names_are_counted() {
    let raw = edit(BYBIT_TRADES, |v| {
        bybit_list(v)[0]["symbol"] = Value::Null;
    });
    assert_eq!(bybit::parse_trades(&raw, "BTC").unwrap().1, 1);
    let raw = edit(DERIBIT_TRADES, |v| {
        v["result"]["trades"][0]["instrument_name"] = json!("btc-1dec26-1-c");
    });
    let (t, skipped) = deribit::parse_trades(&raw, "BTC").unwrap();
    assert_eq!((t.len(), skipped), (11, 1));
    // A row whose coin cannot be read counts for whichever coin was asked.
    assert_eq!(deribit::parse_trades(&raw, "ETH").unwrap().1, 1);
}

#[test]
fn implausible_iv_and_forward_are_skipped() {
    let raw = edit(DERIBIT_CHAIN, |v| {
        let list = deribit_list(v);
        list[0]["mark_iv"] = json!(0.6137); // a decimal sent where percent is due
        let index = list[2]["estimated_delivery_price"].as_f64().unwrap();
        list[2]["underlying_price"] = json!(index * 3.0);
        list[3]["underlying_price"] = json!(index / 3.0);
    });
    let c = deribit::parse_chain(&raw, "BTC").unwrap();
    assert_eq!((c.rows.len(), c.skipped), (8, 3));
    let raw = edit(BYBIT_CHAIN, |v| {
        let list = bybit_list(v);
        list[1]["markIv"] = json!("0.006");
        list[2]["underlyingPrice"] = json!("1e300");
    });
    let c = bybit::parse_chain(&raw, "BTC").unwrap();
    assert_eq!((c.rows.len(), c.skipped), (9, 2));
}

#[test]
fn repeated_trade_ids_in_one_answer_count_once() {
    let raw = edit(BYBIT_TRADES, |v| {
        let list = bybit_list(v);
        let copy = list[0].clone();
        list.push(copy);
    });
    let (t, skipped) = bybit::parse_trades(&raw, "BTC").unwrap();
    assert_eq!((t.len(), skipped), (12, 1));
    let raw = edit(DERIBIT_TRADES, |v| {
        let list = v["result"]["trades"].as_array_mut().unwrap();
        let copy = list[0].clone();
        list.push(copy);
    });
    let (t, skipped) = deribit::parse_trades(&raw, "BTC").unwrap();
    assert_eq!((t.len(), skipped), (12, 1));
}

#[test]
fn out_of_range_number_fails_the_whole_response() {
    // Documented: serde_json refuses 1e999, so the answer is refused as a
    // whole and no number from it is shown.
    let raw = DERIBIT_CHAIN.replacen("\"open_interest\": 104.1", "\"open_interest\": 1e999", 1);
    assert_ne!(raw, DERIBIT_CHAIN);
    assert!(matches!(
        deribit::parse_chain(&raw, "BTC"),
        Err(OptionsError::BadEnvelope(m)) if m.contains("number out of range")
    ));
}
