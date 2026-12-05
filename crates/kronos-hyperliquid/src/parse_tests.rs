// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Parsing of the three info answers, from the fixtures and small inline bodies.

use super::*;
use crate::network::Network;

const META: &str = include_str!("../fixtures/meta.trimmed.json");
const MIDS: &str = include_str!("../fixtures/allMids.trimmed.json");
const AGENT: &str = include_str!("../fixtures/userRole.agent.json");
const MISSING: &str = include_str!("../fixtures/userRole.missing.json");
const USER: &str = include_str!("../fixtures/userRole.user.json");
const BAD_422: &str = include_str!("../fixtures/error.badaddr.422.txt");
const HLP: &str = "0xdfc24b077bc1425ad1dea75bcb6f8158e10df303";

#[test]
fn the_meta_fixture_gives_seven_assets_by_position() {
    let t = parse_meta(META, Network::Mainnet).unwrap();
    assert_eq!(t.len(), 7);
    assert!(!t.is_empty());
    assert_eq!(t.network, Network::Mainnet);
    let btc = t.get("BTC").unwrap();
    assert_eq!((btc.index, btc.sz_decimals, btc.delisted), (0, 5, false));
    let eth = t.get("ETH").unwrap();
    assert_eq!((eth.index, eth.sz_decimals), (1, 4));
    assert!(t.get("NOPE").is_none());
}

#[test]
fn a_delisted_row_keeps_the_index_of_the_rows_after_it() {
    let json = r#"{"universe":[{"name":"A","szDecimals":1},{"name":"B","szDecimals":2,"isDelisted":true},{"name":"C","szDecimals":3}]}"#;
    let t = parse_meta(json, Network::Testnet).unwrap();
    assert!(t.get("B").unwrap().delisted);
    assert_eq!(t.get("C").unwrap().index, 2);
    assert_eq!(t.network, Network::Testnet);
}

#[test]
fn a_meta_without_a_universe_is_a_shape_error() {
    assert!(matches!(
        parse_meta(r#"{"x":[]}"#, Network::Testnet),
        Err(HlError::Shape(_))
    ));
}

#[test]
fn mids_parse_and_a_bad_value_is_left_out() {
    let m = parse_mids(MIDS).unwrap();
    assert_eq!(m["BTC"], 46070.5);
    assert_eq!(m["ETH"], 1406.35);
    let m = parse_mids(r#"{"X":"abc","Y":"2","Z":"NaN","W":"inf"}"#).unwrap();
    assert!(!m.contains_key("X") && !m.contains_key("Z") && !m.contains_key("W"));
    assert_eq!(m["Y"], 2.0);
}

#[test]
fn roles_map_to_their_kind() {
    let hlp = Address::parse(HLP).unwrap();
    assert_eq!(parse_role(AGENT).unwrap(), Role::Agent { user: hlp });
    assert_eq!(parse_role(MISSING).unwrap(), Role::Missing);
    assert_eq!(parse_role(USER).unwrap(), Role::User);
    assert_eq!(parse_role(r#"{"role":"vault"}"#).unwrap(), Role::Vault);
    assert_eq!(
        parse_role(r#"{"role":"subAccount","data":{"master":"0x0000000000000000000000000000000000000000"}}"#).unwrap(),
        Role::SubAccount
    );
    assert_eq!(
        parse_role(r#"{"role":"weird"}"#).unwrap(),
        Role::Other("weird".into())
    );
}

#[test]
fn an_agent_with_a_bad_account_address_is_a_shape_error() {
    let e = parse_role(r#"{"role":"agent","data":{"user":"0x12"}}"#).unwrap_err();
    assert_eq!(e, HlError::Shape("the account address in userRole".into()));
    assert!(matches!(
        parse_role(r#"{"role":"agent"}"#),
        Err(HlError::Shape(_))
    ));
}

#[test]
fn the_422_text_is_a_shape_error_everywhere() {
    assert!(matches!(parse_role(BAD_422), Err(HlError::Shape(_))));
    assert!(matches!(
        parse_meta(BAD_422, Network::Testnet),
        Err(HlError::Shape(_))
    ));
    assert!(matches!(parse_mids(BAD_422), Err(HlError::Shape(_))));
}

#[test]
fn num_refuses_what_is_not_a_finite_number() {
    assert_eq!(num("1.5"), Some(1.5));
    assert_eq!(num("abc"), None);
    assert_eq!(num("NaN"), None);
    assert_eq!(num("inf"), None);
    assert_eq!(num(""), None);
}
