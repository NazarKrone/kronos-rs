// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Number format and msgpack bytes against the official SDK vectors, plus a
//! sweep that every price KRONOS can send is one Hyperliquid accepts.

use super::*;
use crate::exec::IOC_BAND;
use kronos_core::exchange::round_price_perp;

pub(crate) fn order(a: u32, b: bool, p: &str, s: &str, r: bool, tif: &'static str) -> OrderAction {
    OrderAction {
        kind: "order",
        orders: vec![OrderWire {
            a,
            b,
            p: p.into(),
            s: s.into(),
            r,
            t: OrderType {
                limit: Limit { tif },
            },
            c: None,
        }],
        grouping: "na",
    }
}

fn msgpack_hex<T: serde::Serialize>(x: &T) -> String {
    hex::encode(rmp_serde::to_vec_named(x).unwrap())
}

#[test]
fn float_to_wire_matches_the_sdk_examples() {
    for (x, want) in [
        (1670.1, "1670.1"),
        (0.0147, "0.0147"),
        (100.0, "100"),
        (0.0001, "0.0001"),
        (0.0, "0"),
        (-0.0, "0"),
        (0.00076, "0.00076"),
        (0.00000001, "0.00000001"),
        (0.12345678, "0.12345678"),
        (87654321.12345678, "87654321.12345678"),
        (987654321.0, "987654321"),
        (100500.0, "100500"),
    ] {
        assert_eq!(float_to_wire(x).unwrap(), want, "{x}");
    }
}

#[test]
fn float_to_wire_refuses_what_eight_decimals_cannot_hold() {
    assert!(float_to_wire(0.000000001).is_err());
    assert!(float_to_wire(f64::NAN).is_err());
    assert!(float_to_wire(f64::INFINITY).is_err());
}

#[test]
fn msgpack_of_the_v1_order_matches() {
    let a = order(4, true, "1670.1", "0.0147", false, "Ioc");
    assert_eq!(
        msgpack_hex(&a),
        "83a474797065a56f72646572a66f72646572739186a16104a162c3a170a6313637302e31a173a6302e30313437a172c2a17481a56c696d697481a3746966a3496f63a867726f7570696e67a26e61"
    );
}

#[test]
fn msgpack_of_the_v3_order_matches() {
    let a = order(1, true, "100", "100", false, "Gtc");
    assert_eq!(
        msgpack_hex(&a),
        "83a474797065a56f72646572a66f72646572739186a16101a162c3a170a3313030a173a3313030a172c2a17481a56c696d697481a3746966a3477463a867726f7570696e67a26e61"
    );
}

#[test]
fn msgpack_of_the_v11_ioc_orders_matches() {
    let buy = order(0, true, "100000", "0.001", false, "Ioc");
    assert_eq!(
        msgpack_hex(&buy),
        "83a474797065a56f72646572a66f72646572739186a16100a162c3a170a6313030303030a173a5302e303031a172c2a17481a56c696d697481a3746966a3496f63a867726f7570696e67a26e61"
    );
    let sell = order(0, false, "90000", "0.001", true, "Ioc");
    assert_eq!(
        msgpack_hex(&sell),
        "83a474797065a56f72646572a66f72646572739186a16100a162c2a170a53930303030a173a5302e303031a172c3a17481a56c696d697481a3746966a3496f63a867726f7570696e67a26e61"
    );
}

#[test]
fn an_order_without_a_client_id_has_no_c_key() {
    let a = order(0, true, "1", "1", false, "Ioc");
    let json = serde_json::to_string(&a).unwrap();
    assert_eq!(
        json,
        r#"{"type":"order","orders":[{"a":0,"b":true,"p":"1","s":"1","r":false,"t":{"limit":{"tif":"Ioc"}}}],"grouping":"na"}"#
    );
    // "c" as a msgpack key would be a1 63.
    assert!(!msgpack_hex(&a).contains("a163"));
}

/// Significant figures of a wire number with a dot.
fn sig_figs(wire: &str) -> usize {
    wire.replace('.', "").trim_start_matches('0').len()
}

#[test]
fn every_ioc_price_kronos_can_make_is_a_valid_wire_price() {
    for szd in 0u32..=5 {
        let lo = (szd as f64 - 4.0) * std::f64::consts::LN_10;
        let hi = 6.0 * std::f64::consts::LN_10;
        for k in 0..2_000 {
            let mid = (lo + (hi - lo) * k as f64 / 1_999.0).exp();
            for side in [1.0 + IOC_BAND, 1.0 - IOC_BAND] {
                let p = round_price_perp(mid * side, szd);
                assert!(p.is_finite() && p > 0.0, "{mid} {szd}");
                let w = float_to_wire(p).unwrap();
                assert_eq!(w.parse::<f64>().unwrap(), p, "{w}");
                if let Some((_, dec)) = w.split_once('.') {
                    assert!(sig_figs(&w) <= 5, "{w} has more than 5 figures");
                    assert!(dec.len() as u32 <= 6 - szd, "{w} szd {szd}");
                }
            }
        }
    }
}
