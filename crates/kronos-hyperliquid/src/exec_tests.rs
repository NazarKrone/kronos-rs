// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The live executor against the local mock server only. No test here can
//! send anything to Hyperliquid: every endpoint is a 127.0.0.1 mock.

use std::sync::Arc;

use k256::ecdsa::{RecoveryId, Signature as EcdsaSig, VerifyingKey};
use kronos_core::exchange::{Executor, OrderIntent, Tif};
use serde::{Deserialize, Serialize};

use super::*;
use crate::info::{AssetInfo, AssetTable};
use crate::mock_server::{Canned, MockServer};
use crate::sign::tests::{TEST_KEY, TEST_KEY_ADDRESS};
use crate::sign::{AgentKey, NonceClock, action_hash, address_of, agent_digest};

const META: &str = include_str!("../fixtures/meta.trimmed.json");
const NOW: u64 = 1_700_000_000_000;
const FILLED: &str = r#"{"status":"ok","response":{"type":"order","data":{"statuses":[{"filled":{"totalSz":"0.00024","avgPx":"100100","oid":1}}]}}}"#;
const BTC_MID: &str = r#"{"BTC":"100000"}"#;

fn frozen() -> u64 {
    NOW
}

fn key() -> Arc<AgentKey> {
    Arc::new(AgentKey::from_hex(TEST_KEY).unwrap())
}

fn meta(network: Network) -> Arc<AssetTable> {
    Arc::new(crate::parse::parse_meta(META, network).unwrap())
}

fn one_asset(name: &str, sz_decimals: u32, delisted: bool) -> Arc<AssetTable> {
    let a = AssetInfo {
        name: name.into(),
        index: 0,
        sz_decimals,
        delisted,
    };
    Arc::new(AssetTable::from_assets(Network::Testnet, vec![a]))
}

fn exec_on(
    s: &MockServer,
    assets: Arc<AssetTable>,
    cap: f64,
    nonce: Arc<NonceClock>,
) -> LiveExecutor {
    let ep = Endpoint::mock(s.base(), Network::Testnet);
    LiveExecutor::with_endpoint(ep, key(), assets, cap, nonce, frozen).unwrap()
}

fn exec(s: &MockServer, cap: f64) -> LiveExecutor {
    exec_on(s, meta(Network::Testnet), cap, Arc::new(NonceClock::new()))
}

fn buy(coin: &str, sz: f64, px: f64) -> OrderIntent {
    OrderIntent {
        coin: coin.into(),
        is_buy: true,
        px,
        sz,
        reduce_only: false,
        tif: Tif::Ioc,
    }
}

/// A BTC buy against a mock that gives the mid and then `answer`.
fn btc_with(answer: Canned) -> (MockServer, Result<kronos_core::exchange::Fill, PlaceError>) {
    let s = MockServer::start(vec![Canned::ok(BTC_MID), answer]);
    let got = exec(&s, 25.0).send(&buy("BTC", 0.01, 100_000.0));
    (s, got)
}

fn exchange_count(s: &MockServer) -> usize {
    s.requests()
        .iter()
        .filter(|(p, _)| p == "/exchange")
        .count()
}

#[derive(Deserialize)]
struct BodyIn {
    action: ActionIn,
    nonce: u64,
    signature: SigIn,
    #[serde(rename = "vaultAddress")]
    vault_address: Option<String>,
    #[serde(rename = "expiresAfter")]
    expires_after: Option<u64>,
}

/// The action as received, re-hashed in the same field order.
#[derive(Deserialize, Serialize)]
struct ActionIn {
    #[serde(rename = "type")]
    kind: String,
    orders: Vec<OrderIn>,
    grouping: String,
}

#[derive(Deserialize, Serialize)]
struct OrderIn {
    a: u32,
    b: bool,
    p: String,
    s: String,
    r: bool,
    t: TypeIn,
}

#[derive(Deserialize, Serialize)]
struct TypeIn {
    limit: LimitIn,
}

#[derive(Deserialize, Serialize)]
struct LimitIn {
    tif: String,
}

#[derive(Deserialize)]
struct SigIn {
    r: String,
    s: String,
    v: u8,
}

fn scalar(hex_text: &str) -> [u8; 32] {
    let padded = format!("{:0>64}", hex_text.trim_start_matches("0x"));
    let mut out = [0u8; 32];
    hex::decode_to_slice(padded, &mut out).unwrap();
    out
}

fn body_of(s: &MockServer) -> BodyIn {
    let (_, body) = s
        .requests()
        .into_iter()
        .find(|(p, _)| p == "/exchange")
        .unwrap();
    serde_json::from_str(&body).unwrap()
}

#[test]
fn a_happy_ioc_buy_sends_the_exact_body_signed_by_the_key() {
    let (s, got) = btc_with(Canned::ok(FILLED));
    let fill = got.unwrap();
    assert_eq!((fill.px, fill.sz), (100_100.0, 0.00024));
    assert!((fill.fee - 100_100.0 * 0.00024 * TAKER_FEE_EST).abs() < 1e-12);
    let reqs = s.requests();
    let paths: Vec<&str> = reqs.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(paths, ["/info", "/exchange"]);
    assert_eq!(reqs[0].1, r#"{"type":"allMids"}"#);
    let raw = &reqs[1].1;
    assert!(raw.starts_with(r#"{"action":{"type":"order","orders":[{"a":0,"b":true,"p":"100500","s":"0.00024","r":false,"t":{"limit":{"tif":"Ioc"}}}],"grouping":"na"},"nonce":1700000000000,"signature":{"r":"0x"#), "{raw}");
    assert!(
        raw.ends_with(r#","vaultAddress":null,"expiresAfter":null}"#),
        "{raw}"
    );

    let body = body_of(&s);
    assert_eq!(body.nonce, NOW);
    assert!(body.vault_address.is_none() && body.expires_after.is_none());
    let hash = action_hash(&body.action, None, body.nonce, None).unwrap();
    let digest = agent_digest(&hash, Network::Testnet);
    let sig = EcdsaSig::from_scalars(scalar(&body.signature.r), scalar(&body.signature.s)).unwrap();
    let rid = RecoveryId::from_byte(body.signature.v - 27).unwrap();
    let vk = VerifyingKey::recover_from_prehash(&digest, &sig, rid).unwrap();
    assert_eq!(address_of(&vk).to_hex(), TEST_KEY_ADDRESS);
}

#[test]
fn the_cap_cuts_a_large_order() {
    let s = MockServer::start(vec![Canned::ok(r#"{"ETH":"2000"}"#), Canned::ok(FILLED)]);
    let _ = exec(&s, 25.0).send(&buy("ETH", 0.5, 2_000.0));
    let o = &body_of(&s).action.orders[0];
    let worth = o.p.parse::<f64>().unwrap() * o.s.parse::<f64>().unwrap();
    assert!(worth <= 25.0, "{worth}");
    assert_eq!((o.p.as_str(), o.s.as_str()), ("2010", "0.0124"));
}

#[test]
fn the_cap_holds_for_a_sell_that_fills_above_its_limit() {
    let s = MockServer::start(vec![Canned::ok(r#"{"ETH":"2000"}"#), Canned::ok(FILLED)]);
    let sell = OrderIntent {
        is_buy: false,
        ..buy("ETH", 0.5, 2_000.0)
    };
    let _ = exec(&s, 25.0).send(&sell);
    let o = &body_of(&s).action.orders[0];
    assert!(!o.b);
    let sz = o.s.parse::<f64>().unwrap();
    let worst = 2_000.0 * (1.0 + IOC_BAND);
    assert!(sz * worst <= 25.0, "{}", sz * worst);
    assert_eq!((o.p.as_str(), o.s.as_str()), ("1990", "0.0124"));
}

#[test]
fn an_order_under_one_lot_or_under_ten_dollars_is_never_sent() {
    let s = MockServer::start(vec![Canned::ok(r#"{"TEST":"30"}"#)]);
    let e = exec_on(
        &s,
        one_asset("TEST", 0, false),
        25.0,
        Arc::new(NonceClock::new()),
    )
    .send(&buy("TEST", 5.0, 30.0))
    .unwrap_err();
    assert_eq!(e.kind, PlaceKind::NotSent);
    assert!(e.text.contains("less than one lot"), "{}", e.text);
    assert_eq!(exchange_count(&s), 0);

    let s = MockServer::start(vec![Canned::ok(r#"{"TEST":"700"}"#)]);
    let e = exec_on(
        &s,
        one_asset("TEST", 2, false),
        12.0,
        Arc::new(NonceClock::new()),
    )
    .send(&buy("TEST", 5.0, 700.0))
    .unwrap_err();
    assert_eq!(e.kind, PlaceKind::NotSent);
    assert!(
        e.text.contains("$7.04, under Hyperliquid's $10 minimum"),
        "{}",
        e.text
    );
    assert_eq!(exchange_count(&s), 0);
}

#[test]
fn a_coin_not_listed_or_delisted_sends_nothing() {
    let s = MockServer::start(vec![]);
    let e = exec(&s, 25.0).send(&buy("NOPE", 1.0, 1.0)).unwrap_err();
    assert_eq!(e.kind, PlaceKind::NotSent);
    assert_eq!(e.text, "NOPE is not listed on testnet.");
    let e = exec_on(
        &s,
        one_asset("OLD", 2, true),
        25.0,
        Arc::new(NonceClock::new()),
    )
    .send(&buy("OLD", 1.0, 1.0))
    .unwrap_err();
    assert_eq!(e.text, "OLD is delisted on testnet.");
    assert!(s.requests().is_empty());
}

#[test]
fn a_bad_intent_or_a_missing_price_sends_nothing() {
    let s = MockServer::start(vec![Canned::ok(r#"{"ETH":"2000"}"#)]);
    let mut ex = exec(&s, 25.0);
    let mut gtc = buy("BTC", 0.01, 100_000.0);
    gtc.tif = Tif::Gtc;
    for bad in [
        buy("BTC", 0.0, 1.0),
        buy("BTC", f64::NAN, 1.0),
        buy("BTC", 1.0, -1.0),
        gtc,
    ] {
        assert_eq!(ex.send(&bad).unwrap_err().kind, PlaceKind::NotSent);
    }
    let e = ex.send(&buy("BTC", 0.01, 100_000.0)).unwrap_err();
    assert_eq!(e.text, "Hyperliquid gave no price for BTC.");
    assert_eq!(exchange_count(&s), 0);
}

fn statuses(inner: &str) -> String {
    format!(r#"{{"status":"ok","response":{{"type":"order","data":{{"statuses":[{inner}]}}}}}}"#)
}

#[test]
fn exchange_answers_map_through_the_plain_words() {
    let (_, e) = btc_with(Canned::ok(&statuses(
        r#"{"error":"Order must have minimum value of $10."}"#,
    )));
    let e = e.unwrap_err();
    assert_eq!(e.kind, PlaceKind::Refused);
    assert_eq!(
        e.text,
        "Hyperliquid refuses orders worth less than $10. Raise Max order."
    );

    let (_, e) = btc_with(Canned::ok(
        r#"{"status":"err","response":"L1 error: User or API Wallet 0xabc does not exist."}"#,
    ));
    assert_eq!(e.unwrap_err().kind, PlaceKind::Fatal);

    let (_, e) = btc_with(Canned::ok(
        r#"{"status":"err","response":"Must deposit before performing actions. User: 0xabc"}"#,
    ));
    let e = e.unwrap_err();
    assert_eq!(e.kind, PlaceKind::Fatal);
    assert_eq!(e.text, "The account has no deposit on testnet yet.");

    let (_, e) = btc_with(Canned::ok(&statuses(r#"{"resting":{"oid":77}}"#)));
    let e = e.unwrap_err();
    assert_eq!(e.kind, PlaceKind::Fatal);
    assert!(
        e.text.contains("resting on the book as order 77"),
        "{}",
        e.text
    );

    for status in [400, 401, 403, 404, 413, 415, 422, 429] {
        let (_, e) = btc_with(Canned::status(status, "nope"));
        assert_eq!(e.unwrap_err().kind, PlaceKind::Refused, "{status}");
    }
}

#[test]
fn a_partial_fill_returns_the_smaller_size() {
    let body = statuses(r#"{"filled":{"totalSz":"0.0001","avgPx":"100050","oid":2}}"#);
    let (_, got) = btc_with(Canned::ok(&body));
    assert_eq!(got.unwrap().sz, 0.0001);
}

#[test]
fn every_unclear_answer_is_unknown_and_says_it_may_have_filled() {
    let answers = vec![
        Canned::ok(&statuses(
            r#"{"filled":{"totalSz":"0.00025","avgPx":"100100","oid":3}}"#,
        )),
        Canned::ok(&statuses(
            r#"{"filled":{"totalSz":"x","avgPx":"100100","oid":3}}"#,
        )),
        Canned::CloseAfterBody,
        Canned::status(408, "request timeout"),
        Canned::status(409, "conflict"),
        Canned::status(425, "too early"),
        Canned::status(499, "client closed"),
        Canned::status(502, "bad gateway"),
        Canned::status(504, "timeout"),
        Canned::ok("not json"),
        Canned::ok(&statuses("")),
        Canned::ok(r#"{"status":"ok"}"#),
    ];
    for answer in answers {
        let (_, e) = btc_with(answer);
        let e = e.unwrap_err();
        assert_eq!(e.kind, PlaceKind::Unknown, "{}", e.text);
        assert!(e.text.contains("may have filled"), "{}", e.text);
    }
}

#[test]
fn a_redirect_is_unknown_and_never_followed() {
    let second = MockServer::start(vec![Canned::ok(FILLED)]);
    let (_, e) = btc_with(Canned::Reply {
        status: 307,
        headers: vec![("Location".into(), format!("{}/exchange", second.base()))],
        body: String::new(),
    });
    assert_eq!(e.unwrap_err().kind, PlaceKind::Unknown);
    assert!(second.requests().is_empty());
}

#[test]
fn two_executors_sharing_a_clock_never_reuse_a_nonce() {
    let clock = Arc::new(NonceClock::new());
    let mut nonces = Vec::new();
    for _ in 0..2 {
        let s = MockServer::start(vec![Canned::ok(BTC_MID), Canned::ok(FILLED)]);
        let mut ex = exec_on(&s, meta(Network::Testnet), 25.0, clock.clone());
        ex.send(&buy("BTC", 0.01, 100_000.0)).unwrap();
        nonces.push(body_of(&s).nonce);
    }
    assert_eq!(nonces, [NOW, NOW + 1]);
}

#[test]
fn new_refuses_a_cap_out_of_range_and_a_table_of_the_other_network() {
    let n = || Arc::new(NonceClock::new());
    let t = meta(Network::Testnet);
    let e = LiveExecutor::new(Network::Testnet, key(), t.clone(), 5.0, n())
        .err()
        .unwrap();
    assert_eq!(e.kind, PlaceKind::NotSent);
    let e = LiveExecutor::new(Network::Testnet, key(), t, 20_000.0, n())
        .err()
        .unwrap();
    assert_eq!(e.kind, PlaceKind::NotSent);
    let e = LiveExecutor::new(Network::Testnet, key(), meta(Network::Mainnet), 25.0, n())
        .err()
        .unwrap();
    assert_eq!(e.kind, PlaceKind::NotSent);
}

#[test]
fn the_executor_trait_reports_live_and_the_same_text() {
    let s = MockServer::start(vec![]);
    let mut ex = exec(&s, 25.0);
    assert!(ex.is_live());
    let o = buy("NOPE", 1.0, 1.0);
    let via_trait = Executor::place(&mut ex, &o).unwrap_err();
    assert_eq!(via_trait, ex.send(&o).unwrap_err().text);
    let ep = Endpoint::mock(s.base(), Network::Testnet);
    let bad = LiveExecutor::with_endpoint(
        ep,
        key(),
        meta(Network::Testnet),
        f64::NAN,
        Arc::new(NonceClock::new()),
        frozen,
    );
    assert!(bad.is_err());
}

#[test]
fn order_error_matches_hyperliquid_text_and_names_the_network() {
    use crate::plain::order_error;
    let cases = [
        ("Insufficient margin to place order.", PlaceKind::Refused),
        (
            "Order could not immediately match against any resting orders.",
            PlaceKind::Refused,
        ),
        ("Price must be divisible by tick size.", PlaceKind::Refused),
        (
            "Order price cannot be more than 80% away from the reference price",
            PlaceKind::Refused,
        ),
        ("Order price too far from oracle.", PlaceKind::Refused),
        ("something new", PlaceKind::Refused),
    ];
    for (text, kind) in cases {
        assert_eq!(order_error(text, Network::Mainnet).kind, kind, "{text}");
    }
    let e = order_error("User or API Wallet 0xabc does not exist.", Network::Mainnet);
    assert!(e.text.contains("on mainnet"), "{}", e.text);
    let reference_price =
        "The price was too far from Hyperliquid's reference price, so nothing filled.";
    for text in [
        "Order price cannot be more than 80% away from the reference price",
        "Order price too far from oracle.",
    ] {
        assert_eq!(
            order_error(text, Network::Mainnet).text,
            reference_price,
            "{text}"
        );
    }
    let e = order_error("something new", Network::Testnet);
    assert_eq!(e.text, "Hyperliquid said: something new");
}
