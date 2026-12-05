// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The three info reads send exactly the documented bodies to /info.

use super::*;
use crate::mock_server::{Canned, MockServer};

const META: &str = include_str!("../fixtures/meta.trimmed.json");
const MIDS: &str = include_str!("../fixtures/allMids.trimmed.json");
const AGENT: &str = include_str!("../fixtures/userRole.agent.json");
const TEST_KEY_ADDRESS: &str = "0x14791697260e4c9a71f18484c9f997b308e59325";

fn info(s: &MockServer, network: Network) -> Info {
    Info::with_endpoint(Endpoint::mock(s.base(), network))
}

#[test]
fn role_sends_only_the_agent_address() {
    let s = MockServer::start(vec![Canned::ok(AGENT)]);
    let agent = Address::parse(TEST_KEY_ADDRESS).unwrap();
    let role = info(&s, Network::Testnet).role(&agent).unwrap();
    assert!(matches!(role, Role::Agent { .. }));
    assert_eq!(
        s.requests(),
        vec![(
            "/info".to_string(),
            r#"{"type":"userRole","user":"0x14791697260e4c9a71f18484c9f997b308e59325"}"#
                .to_string()
        )]
    );
}

#[test]
fn meta_sends_its_type_and_keeps_the_network() {
    let s = MockServer::start(vec![Canned::ok(META)]);
    let t = info(&s, Network::Mainnet).meta().unwrap();
    assert_eq!(t.network, Network::Mainnet);
    assert_eq!(t.len(), 7);
    assert_eq!(
        s.requests(),
        vec![("/info".to_string(), r#"{"type":"meta"}"#.to_string())]
    );
}

#[test]
fn mids_sends_its_type() {
    let s = MockServer::start(vec![Canned::ok(MIDS)]);
    let m = info(&s, Network::Testnet).mids().unwrap();
    assert_eq!(m["BTC"], 46070.5);
    assert_eq!(
        s.requests(),
        vec![("/info".to_string(), r#"{"type":"allMids"}"#.to_string())]
    );
}

#[test]
fn an_http_error_passes_through() {
    let s = MockServer::start(vec![Canned::status(422, "Failed to deserialize")]);
    assert!(matches!(
        info(&s, Network::Testnet).meta(),
        Err(HlError::Http { status: 422, .. })
    ));
}
