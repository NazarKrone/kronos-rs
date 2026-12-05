// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Network choice and the one POST helper, against the local mock only.

use super::*;
use crate::mock_server::{Canned, MockServer};

fn mock(server: &MockServer) -> Endpoint {
    Endpoint::mock(server.base(), Network::Testnet)
}

#[test]
fn testnet_is_the_default_network() {
    assert_eq!(Network::default(), Network::Testnet);
}

#[test]
fn each_network_has_its_name_word_and_signing_source() {
    assert_eq!(Network::Testnet.name(), "testnet");
    assert_eq!(Network::Mainnet.name(), "mainnet");
    assert_eq!(Network::Testnet.label(), "Testnet");
    assert_eq!(Network::Mainnet.label(), "Mainnet");
    assert_eq!(Network::Testnet.arm_word(), "TESTNET");
    assert_eq!(Network::Mainnet.arm_word(), "MAINNET");
    assert_eq!(Network::Testnet.source(), "b");
    assert_eq!(Network::Mainnet.source(), "a");
}

#[test]
fn the_mainnet_url_belongs_only_to_the_mainnet_choice() {
    // String compare only: no request is made.
    let t = Endpoint::new(Network::Testnet);
    let m = Endpoint::new(Network::Mainnet);
    assert_eq!(t.base, "https://api.hyperliquid-testnet.xyz");
    assert_eq!(m.base, "https://api.hyperliquid.xyz");
    assert!(t.https_only && m.https_only);
    assert_eq!(t.network(), Network::Testnet);
    assert_eq!(m.network(), Network::Mainnet);
}

#[test]
fn a_200_body_comes_back_and_the_request_is_json() {
    let s = MockServer::start(vec![Canned::ok(r#"{"a":1}"#)]);
    let got = post_json(&mock(&s), "/info", r#"{"type":"meta"}"#).unwrap();
    assert_eq!(got, r#"{"a":1}"#);
    let seen = s.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, "/info");
    assert_eq!(seen[0].body, r#"{"type":"meta"}"#);
    assert_eq!(seen[0].content_type.as_deref(), Some("application/json"));
}

#[test]
fn a_429_is_rate_limited() {
    let s = MockServer::start(vec![Canned::status(429, "slow down")]);
    let e = post_json(&mock(&s), "/info", "{}").unwrap_err();
    assert_eq!(e, HlError::RateLimited);
}

#[test]
fn a_500_quotes_the_answer_never_the_request() {
    let s = MockServer::start(vec![Canned::status(500, "server fell over")]);
    let e = post_json(&mock(&s), "/info", r#"{"secret":"request body"}"#).unwrap_err();
    assert_eq!(
        e,
        HlError::Http {
            status: 500,
            snippet: "server fell over".into()
        }
    );
    assert!(!e.to_string().contains("request body"));
}

#[test]
fn a_long_error_answer_is_cut_to_200_characters() {
    let s = MockServer::start(vec![Canned::status(503, &"x".repeat(1_000))]);
    match post_json(&mock(&s), "/info", "{}").unwrap_err() {
        HlError::Http { status, snippet } => {
            assert_eq!(status, 503);
            assert_eq!(snippet.len(), 200);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_redirect_is_never_followed() {
    let second = MockServer::start(vec![Canned::ok("{}")]);
    let first = MockServer::start(vec![Canned::Reply {
        status: 307,
        headers: vec![("Location".into(), format!("{}/exchange", second.base()))],
        body: String::new(),
    }]);
    let e = post_json(&mock(&first), "/exchange", "{}").unwrap_err();
    assert!(matches!(e, HlError::Http { status: 307, .. }), "{e:?}");
    assert!(second.requests().is_empty());
}

#[test]
fn a_socket_closed_after_the_body_counts_as_may_have_arrived() {
    let s = MockServer::start(vec![Canned::CloseAfterBody]);
    let e = post_json(&mock(&s), "/exchange", "{}").unwrap_err();
    assert!(matches!(e, HlError::Network(_)), "{e:?}");
}

#[test]
fn a_port_with_no_listener_is_not_reached() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let ep = Endpoint::mock(format!("http://127.0.0.1:{port}"), Network::Testnet);
    let e = post_json(&ep, "/exchange", "{}").unwrap_err();
    assert!(matches!(e, HlError::NotReached(_)), "{e:?}");
}

#[test]
#[should_panic(expected = "tests may only reach the local mock")]
fn tests_cannot_post_to_any_other_host() {
    let ep = Endpoint::mock("https://example.invalid".into(), Network::Testnet);
    let _ = post_json(&ep, "/info", "{}");
}
