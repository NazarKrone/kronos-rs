// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Signing against the official vectors of Hyperliquid's python SDK
//! (tests/signing_test.py) and rust SDK (create_signature.rs). The keys here
//! are the SDKs' published test keys, never a real one.

use serde::Serialize;

use super::*;
use crate::network::Network::{Mainnet, Testnet};
use crate::wire::tests::order;
use crate::wire::{Limit, OrderAction, OrderType, OrderWire};

/// The python SDK's public test key.
pub(crate) const TEST_KEY: &str =
    "0x0123456789012345678901234567890123456789012345678901234567890123";
pub(crate) const TEST_KEY_ADDRESS: &str = "0x14791697260e4c9a71f18484c9f997b308e59325";
/// The rust SDK's public test key (V12).
const RUST_SDK_KEY: &str = "e908f86dbb4d55ac876378565aafeabc187f6690f046459397b17d9b9a19688e";

#[derive(Serialize)]
struct Dummy {
    #[serde(rename = "type")]
    kind: &'static str,
    num: u64,
}

const DUMMY: Dummy = Dummy {
    kind: "dummy",
    num: 100_000_000_000,
};

#[derive(Serialize)]
struct ScheduleCancel {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    time: Option<u64>,
}

fn key() -> AgentKey {
    AgentKey::from_hex(TEST_KEY).unwrap()
}

/// A hex number as 32 big-endian bytes, left padded (python drops leading zeros).
fn h32(hex_text: &str) -> [u8; 32] {
    let digits = hex_text.trim_start_matches("0x");
    let padded = format!("{digits:0>64}");
    let mut out = [0u8; 32];
    hex::decode_to_slice(padded, &mut out).unwrap();
    out
}

fn check(sig: &Signature, r: &str, s: &str, v: u8) {
    assert_eq!(sig.r, h32(r), "r");
    assert_eq!(sig.s, h32(s), "s");
    assert_eq!(sig.v, v, "v");
}

fn both<T: Serialize>(action: &T, nonce: u64, main: (&str, &str, u8), test: (&str, &str, u8)) {
    let k = key();
    let m = sign_l1_action(&k, action, nonce, Mainnet).unwrap();
    check(&m, main.0, main.1, main.2);
    let t = sign_l1_action(&k, action, nonce, Testnet).unwrap();
    check(&t, test.0, test.1, test.2);
}

#[test]
fn the_test_key_has_the_sdk_address() {
    assert_eq!(key().address().to_hex(), TEST_KEY_ADDRESS);
}

#[test]
fn v1_action_hash_is_the_phantom_agent_of_production() {
    let a = order(4, true, "1670.1", "0.0147", false, "Ioc");
    let h = action_hash(&a, None, 1_677_777_606_040, None).unwrap();
    assert_eq!(
        h,
        h32("0x0fcbeda5ae3c4950a548021552a4fea2226858c4453571bf3f24ba017eac2908")
    );
}

#[test]
fn v3_action_hash_and_both_eip712_digests_match() {
    let a = order(1, true, "100", "100", false, "Gtc");
    let h = action_hash(&a, None, 0, None).unwrap();
    assert_eq!(
        h,
        h32("0x884f2c32bb6dbdd65f6033e32fb28c0cb6f5b345db0f6471fd3366d85c9252c1")
    );
    assert_eq!(
        agent_digest(&h, Mainnet),
        h32("0xa5cfed1f2d7948de30aecacc7fea3c5e05c1e759020e96239847879b906f801e")
    );
    assert_eq!(
        agent_digest(&h, Testnet),
        h32("0x606be2d25f68768f876dc04a2c3c86ceafd2d6a3c3cbb963454462d6734ebfa6")
    );
}

#[test]
fn v2_dummy_action_signatures_match() {
    both(
        &DUMMY,
        0,
        (
            "0x53749d5b30552aeb2fca34b530185976545bb22d0b3ce6f62e31be961a59298",
            "0x755c40ba9bf05223521753995abb2f73ab3229be8ec921f350cb447e384d8ed8",
            27,
        ),
        (
            "0x542af61ef1f429707e3c76c5293c80d01f74ef853e34b76efffcb57e574f9510",
            "0x17b8b32f086e8cdede991f1e2c529f5dd5297cbe8128500e00cbaf766204a613",
            28,
        ),
    );
}

#[test]
fn v3_order_signatures_match() {
    both(
        &order(1, true, "100", "100", false, "Gtc"),
        0,
        (
            "0xd65369825a9df5d80099e513cce430311d7d26ddf477f5b3a33d2806b100d78e",
            "0x2b54116ff64054968aa237c20ca9ff68000f977c93289157748a3162b6ea940e",
            28,
        ),
        (
            "0x82b2ba28e76b3d761093aaded1b1cdad4960b3af30212b343fb2e6cdfa4e3d54",
            "0x6b53878fc99d26047f4d7e8c90eb98955a109f44209163f52d8dc4278cbbd9f5",
            27,
        ),
    );
}

#[test]
fn v4_order_with_a_client_id_signatures_match() {
    let a = OrderAction {
        kind: "order",
        orders: vec![OrderWire {
            a: 1,
            b: true,
            p: "100".into(),
            s: "100".into(),
            r: false,
            t: OrderType {
                limit: Limit { tif: "Gtc" },
            },
            c: Some("0x00000000000000000000000000000001".into()),
        }],
        grouping: "na",
    };
    both(
        &a,
        0,
        (
            "0x41ae18e8239a56cacbc5dad94d45d0b747e5da11ad564077fcac71277a946e3",
            "0x3c61f667e747404fe7eea8f90ab0e76cc12ce60270438b2058324681a00116da",
            27,
        ),
        (
            "0xeba0664bed2676fc4e5a743bf89e5c7501aa6d870bdb9446e122c9466c5cd16d",
            "0x7f3e74825c9114bc59086f1eebea2928c190fdfbfde144827cb02b85bbe90988",
            28,
        ),
    );
}

#[test]
fn v9_schedule_cancel_signatures_match_with_and_without_a_time() {
    both(
        &ScheduleCancel {
            kind: "scheduleCancel",
            time: None,
        },
        0,
        (
            "0x6cdfb286702f5917e76cd9b3b8bf678fcc49aec194c02a73e6d4f16891195df9",
            "0x6557ac307fa05d25b8d61f21fb8a938e703b3d9bf575f6717ba21ec61261b2a0",
            27,
        ),
        (
            "0xc75bb195c3f6a4e06b7d395acc20bbb224f6d23ccff7c6a26d327304e6efaeed",
            "0x342f8ede109a29f2c0723bd5efb9e9100e3bbb493f8fb5164ee3d385908233df",
            28,
        ),
    );
    both(
        &ScheduleCancel {
            kind: "scheduleCancel",
            time: Some(123_456_789),
        },
        0,
        (
            "0x609cb20c737945d070716dcc696ba030e9976fcf5edad87afa7d877493109d55",
            "0x16c685d63b5c7a04512d73f183b3d7a00da5406ff1f8aad33f8ae2163bab758b",
            28,
        ),
        (
            "0x4e4f2dbd4107c69783e251b7e1057d9f2b9d11cee213441ccfa2be63516dc5bc",
            "0x706c656b23428c8ba356d68db207e11139ede1670481a9e01ae2dfcdb0e1a678",
            27,
        ),
    );
}

#[test]
fn v11_ioc_buy_and_reduce_only_sell_signatures_match() {
    both(
        &order(0, true, "100000", "0.001", false, "Ioc"),
        1_700_000_000_000,
        (
            "0x8262ed5d46fad412e588214c082defb0c24bceea800746a153cfa1420ca73d89",
            "0x327353b2ecf050e7bc3568f9a88ba5b9e35b4fde8e12aa22806b93fa33afd642",
            27,
        ),
        (
            "0xcc73f6ac1785737c32841e947a0b75067f53c0350ece2d021084ec3f9376c4e7",
            "0x10e937d9afebe704dafd815c73a0ef29826dcfe2d786b5726fb749b91f0c0835",
            27,
        ),
    );
    let sell = order(0, false, "90000", "0.001", true, "Ioc");
    assert_eq!(
        action_hash(&sell, None, 1_700_000_000_001, None).unwrap(),
        h32("0xda0ecd23d003424b7beaf27df957c63838d3c26d3ad855eb2f3e75969dac6bfc")
    );
    both(
        &sell,
        1_700_000_000_001,
        (
            "0x4c54312f2f70a90b6937d8fe2c836b88e2c2cbf84ac1f4bb8ff648c21c16d3b0",
            "0x2974a9af4b9b614061d0c0ae7325d9c41ef7f0893d06edcee1bccf72fb8a405b",
            27,
        ),
        (
            "0xeafdee5385943feb0762a449cdcf4ea72ed165be338b309b9ed210e710ada738",
            "0x50834a4e5c1a30475d500f6554c385d4b3d0f7f507c9f426ac136ce14d12036a",
            28,
        ),
    );
}

#[test]
fn a_vault_and_an_expiry_change_the_action_hash() {
    let vault = Address::from_bytes([0u8; 20]);
    let a = order(0, true, "1", "1", false, "Ioc");
    let plain = action_hash(&a, None, 7, None).unwrap();
    let with_vault = action_hash(&a, Some(&vault), 7, None).unwrap();
    let with_expiry = action_hash(&a, None, 7, Some(9)).unwrap();
    assert_ne!(plain, with_vault);
    assert_ne!(plain, with_expiry);
    let full = sign_l1_action_full(&key(), &a, None, 7, None, Testnet).unwrap();
    let short = sign_l1_action(&key(), &a, 7, Testnet).unwrap();
    assert_eq!((full.r, full.s, full.v), (short.r, short.s, short.v));
}

#[test]
fn v12_rust_sdk_signatures_match_from_the_connection_id() {
    let k = AgentKey::from_hex(RUST_SDK_KEY).unwrap();
    let conn = h32("0xde6c4037798a4434ca03cd05f00e3b803126221375cd1e7eaaaf041768be06eb");
    for (net, want) in [
        (
            Mainnet,
            "fa8a41f6a3fa728206df80801a83bcbfbab08649cd34d9c0bfba7c7b2f99340f53a00226604567b98a1492803190d65a201d6805e5831b7044f17fd530aec7841c",
        ),
        (
            Testnet,
            "1713c0fc661b792a50e8ffdd59b637b1ed172d9a3aa4d801d9d88646710fb74b33959f4d075a7ccbec9f2374a6da21ffa4448d58d0413a0d335775f680a881431c",
        ),
    ] {
        let sig = sign_digest(&k, &agent_digest(&conn, net)).unwrap();
        let mut got = Vec::new();
        got.extend_from_slice(&sig.r);
        got.extend_from_slice(&sig.s);
        got.push(sig.v);
        assert_eq!(hex::encode(got), want);
    }
}

#[test]
fn the_wire_form_has_minimal_lowercase_hex_and_v_27_or_28() {
    let sig = sign_l1_action(&key(), &DUMMY, 0, Mainnet).unwrap();
    let w = serde_json::to_string(&sig.wire()).unwrap();
    // r of this vector has 63 digits: python drops the leading zero.
    assert_eq!(
        w,
        r#"{"r":"0x53749d5b30552aeb2fca34b530185976545bb22d0b3ce6f62e31be961a59298","s":"0x755c40ba9bf05223521753995abb2f73ab3229be8ec921f350cb447e384d8ed8","v":27}"#
    );
    for nonce in 0..20 {
        let s = sign_l1_action(&key(), &DUMMY, nonce, Testnet).unwrap();
        assert!(s.v == 27 || s.v == 28);
        let w = s.wire();
        for part in [&w.r, &w.s] {
            assert!(part.starts_with("0x") && !part.starts_with("0x0"), "{part}");
            assert_eq!(part.to_lowercase(), *part);
        }
    }
}

#[test]
fn nonces_rise_even_when_the_clock_stands_still_or_goes_back() {
    let c = NonceClock::new();
    assert_eq!(c.next(1_000), 1_000);
    assert_eq!(c.next(1_000), 1_001);
    assert_eq!(c.next(500), 1_002);
    assert_eq!(c.next(5_000), 5_000);
    assert_eq!(c.next(0), 5_001);
}

#[test]
fn bad_keys_are_refused_and_good_spellings_accepted() {
    let digits = &TEST_KEY[2..];
    for bad in [
        digits[..63].to_string(),
        format!("{digits}0"),
        format!("{}g", &digits[..63]),
        "0".repeat(64),
        "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141".to_string(),
        "zebra quartz velvet ignite harbor mosaic lantern pepper canyon orbit fossil tundra"
            .to_string(),
        String::new(),
    ] {
        assert!(
            matches!(AgentKey::from_hex(&bad), Err(HlError::BadKey)),
            "{bad}"
        );
    }
    let addr = key().address();
    assert_eq!(
        AgentKey::from_hex(&digits.to_uppercase())
            .unwrap()
            .address(),
        addr
    );
    assert_eq!(
        AgentKey::from_hex(&format!("0X{digits}"))
            .unwrap()
            .address(),
        addr
    );
    assert_eq!(
        AgentKey::from_hex(&format!("  {TEST_KEY}\n"))
            .unwrap()
            .address(),
        addr
    );
}

/// Every 8 character window of `secret`.
fn windows(secret: &str) -> Vec<&str> {
    (0..=secret.len().saturating_sub(8))
        .map(|i| &secret[i..i + 8])
        .collect()
}

#[test]
fn debug_and_errors_never_show_the_key() {
    let digits = &RUST_SDK_KEY;
    let k = AgentKey::from_hex(digits).unwrap();
    let debug = format!("{k:?}");
    assert!(debug.starts_with("AgentKey(0x"), "{debug}");
    let err = AgentKey::from_hex(&format!("{}x", &digits[..63]))
        .err()
        .unwrap();
    let texts = [debug, err.to_string(), format!("{err:?}")];
    for text in &texts {
        for w in windows(digits) {
            assert!(!text.contains(w), "{text} shows {w}");
        }
    }
    let test_digits = &TEST_KEY[2..];
    let debug = format!("{:?}", key());
    assert!(windows(test_digits).iter().all(|w| !debug.contains(w)));
}
