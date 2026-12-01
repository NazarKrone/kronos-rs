// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Deribit parser tests.
//! tests/fixtures/deribit-chain-btc.json: 12 rows cut from
//! the full capture deribit-book-summary-btc-full.json (envelope kept, has usOut).
//! tests/fixtures/deribit-chain-usdc.json: 12 rows cut from
//! the full capture deribit-book-summary-usdc-sample.json. That capture was saved
//! as {"result": [...]} only, with no usOut, so it is kept that way.
//! tests/fixtures/deribit-trades-btc.json: 12 rows of
//! the full capture deribit-trades-btc-sample.json, the block trade included.
//! tests/fixtures/deribit-trades-usdc.json: 12 rows of
//! the full capture deribit-trades-usdc-sample.json.
//! The full captures (public responses saved on 2026-11-30) are not part of this
//! repository.

use kronos_options::deribit::{parse_chain, parse_trades};
use kronos_options::error::OptionsError;
use kronos_options::types::Venue;
use serde_json::{Value, json};

const CHAIN: &str = include_str!("fixtures/deribit-chain-btc.json");
const CHAIN_USDC: &str = include_str!("fixtures/deribit-chain-usdc.json");
const TRADES: &str = include_str!("fixtures/deribit-trades-btc.json");
const TRADES_USDC: &str = include_str!("fixtures/deribit-trades-usdc.json");

fn edit(raw: &str, f: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(raw).unwrap();
    f(&mut v);
    v.to_string()
}

#[test]
fn chain_fixture() {
    let c = parse_chain(CHAIN, "BTC").unwrap();
    assert_eq!(c.venue, Venue::Deribit);
    // usOut 1796067496003868 microseconds.
    assert_eq!(c.time_ms, 1_796_067_496_003);
    assert_eq!(c.spot, 58_046.21);
    // BTC-24SEP27-125000-P has open_interest 0.0.
    assert_eq!((c.rows.len(), c.skipped), (11, 0));
    let r = &c.rows[0]; // BTC-26MAR27-40000-C
    assert_eq!(r.strike, 40_000.0);
    assert_eq!(r.oi_coins, 104.1);
    assert!((r.iv - 0.6137).abs() < 1e-15);
    assert_eq!(r.forward, 58_862.98);
    assert_eq!(r.expiry_ms, 1_806_048_000_000);
}

#[test]
fn usdc_sample_has_no_usout_and_is_refused() {
    let e = parse_chain(CHAIN_USDC, "ETH").unwrap_err();
    assert!(
        matches!(&e, OptionsError::BadEnvelope(m) if m.contains("usOut")),
        "{e}"
    );
}

/// usOut added by this test only (the capture lost it), set to the rows'
/// creation_timestamp 1796067496037 ms, to exercise the coin filter.
fn usdc_with_time() -> String {
    edit(CHAIN_USDC, |v| {
        v["usOut"] = json!(1_796_067_496_037_000_i64)
    })
}

#[test]
fn usdc_answer_is_filtered_to_the_coin() {
    let raw = usdc_with_time();
    let eth = parse_chain(&raw, "ETH").unwrap();
    // ETH rows: 900-P oi 759, 11000-P oi 1645, 5200-C oi 290.7, 1400-C oi 0.
    assert_eq!((eth.rows.len(), eth.skipped), (3, 0));
    assert_eq!(eth.spot, 1_623.02);
    assert!((eth.rows[1].iv - 1.582).abs() < 1e-12);
    let trx = parse_chain(&raw, "TRX").unwrap();
    assert!(trx.rows.is_empty()); // both TRX rows have open_interest 0
    assert_eq!(trx.spot, 0.295_385);
    let sol = parse_chain(&raw, "SOL").unwrap();
    assert_eq!(sol.rows.len(), 1);
    assert_eq!(sol.rows[0].strike, 200.0);
    assert!(matches!(
        parse_chain(&raw, "DOGE"),
        Err(OptionsError::NoRows(_))
    ));
}

#[test]
fn name_and_base_currency_must_agree() {
    let raw = edit(&usdc_with_time(), |v| {
        v["result"][0]["base_currency"] = json!("SOL"); // name still says ETH
    });
    let eth = parse_chain(&raw, "ETH").unwrap();
    assert_eq!((eth.rows.len(), eth.skipped), (2, 1));
    let sol = parse_chain(&raw, "SOL").unwrap();
    assert_eq!(sol.skipped, 1);
}

#[test]
fn bad_rows_are_skipped_and_counted() {
    let raw = edit(CHAIN, |v| {
        let list = v["result"].as_array_mut().unwrap();
        list[0]["mark_iv"] = json!(0.0);
        list[2]["open_interest"] = json!(-0.1);
        list[3]["underlying_price"] = Value::Null;
        list[4]["estimated_delivery_price"] = json!("58046.21");
        list[5]["instrument_name"] = json!("BTC-4DEC26-62000-X");
        list[6]["mark_iv"] = json!(5000.0); // 5000% is out of range
    });
    let c = parse_chain(&raw, "BTC").unwrap();
    assert_eq!((c.rows.len(), c.skipped), (5, 6));
}

#[test]
fn error_envelopes() {
    let err = r#"{"jsonrpc":"2.0","error":{"message":"Invalid params","code":-32602},"usIn":1,"usOut":2}"#;
    assert_eq!(
        parse_chain(err, "BTC"),
        Err(OptionsError::Exchange {
            code: -32602,
            message: "Invalid params".into()
        })
    );
    assert!(matches!(
        parse_trades(err, "BTC"),
        Err(OptionsError::Exchange { .. })
    ));
    let bad_err = r#"{"error":"nope"}"#;
    assert!(matches!(
        parse_chain(bad_err, "BTC"),
        Err(OptionsError::BadEnvelope(_))
    ));
    let no_list = r#"{"result":{"trades":5},"usOut":1}"#;
    assert!(matches!(
        parse_trades(no_list, "BTC"),
        Err(OptionsError::BadEnvelope(_))
    ));
}

#[test]
fn inverse_trades_are_priced_in_coins() {
    let (t, skipped) = parse_trades(TRADES, "BTC").unwrap();
    assert_eq!((t.len(), skipped), (12, 0));
    // 479293056: BTC-29JAN27-58000-P, 0.5 BTC at 0.0715 BTC, index 58012.55, sell.
    let a = &t[0];
    assert_eq!(a.id, "479293056");
    assert!((a.premium_usd - 0.0715 * 58_012.55 * 0.5).abs() < 1e-9);
    assert_eq!(a.size_coins, 0.5);
    assert!(!a.call && !a.taker_buy && !a.block);
    // 479290225 carries block_trade_id BLOCK-308635.
    let b = t.iter().find(|x| x.id == "479290225").unwrap();
    assert!(b.block);
    assert_eq!(t.iter().filter(|x| x.block).count(), 1);
}

#[test]
fn usdc_trades_are_priced_in_usdc_and_use_amount() {
    let (eth, skipped) = parse_trades(TRADES_USDC, "ETH").unwrap();
    assert_eq!((eth.len(), skipped), (4, 0));
    // USDC-160053861: ETH_USDC-4DEC26-1600-P, 4 ETH at 32.0 USDC, buy.
    assert_eq!(eth[0].premium_usd, 128.0);
    assert!(eth[0].taker_buy);
    // USDC-160039794: SOL_USDC-1DEC26-71-C, amount 20 (contracts 2) at 0.59.
    let (sol, _) = parse_trades(TRADES_USDC, "SOL").unwrap();
    assert_eq!(sol.len(), 3);
    assert_eq!(sol[0].size_coins, 20.0);
    assert!((sol[0].premium_usd - 11.8).abs() < 1e-12);
    let (btc, _) = parse_trades(TRADES_USDC, "BTC").unwrap();
    assert_eq!(btc.len(), 4); // BTC_USDC rows count as BTC
}

#[test]
fn bad_trades_are_skipped_and_counted() {
    let raw = edit(TRADES, |v| {
        let list = v["result"]["trades"].as_array_mut().unwrap();
        list[0]["amount"] = json!(0.0);
        list[1]["price"] = json!(-0.1);
        list[2]["direction"] = json!("BUY");
        list[3]["timestamp"] = json!("1796067448180");
        list[4]["index_price"] = Value::Null;
        list[5]["trade_id"] = json!(479292791);
        list[6]["instrument_name"] = json!("BTC_USDT-26FEB27-70000-C"); // unknown price unit
        list[7]["block_trade_id"] = json!(5);
        list[8]["instrument_name"] = json!("ETH-11DEC26-1500-P"); // other coin: not counted
        list[9]["block_trade_id"] = Value::Null; // null means not a block trade
    });
    let (t, skipped) = parse_trades(&raw, "BTC").unwrap();
    assert_eq!(skipped, 8);
    assert_eq!(t.len(), 3);
    assert!(t.iter().any(|x| x.id == "479292621" && !x.block));
}
