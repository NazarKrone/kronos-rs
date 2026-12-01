// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Offline tests of the fetch helpers. Nothing here touches the network.

use kronos_flowhist::error::FlowError;
use kronos_flowhist::fetch::{MAX_PAGES, PAGE_LIMIT, agent_config, klines_url, status_error};
use kronos_flowhist::fetch_history;

#[test]
fn urls() {
    assert_eq!(
        klines_url("BTCUSDT", "4h", None, 1_500).unwrap(),
        "https://fapi.binance.com/fapi/v1/klines?symbol=BTCUSDT&interval=4h&limit=1500"
    );
    assert_eq!(
        klines_url("1000PEPEUSDT", "1d", Some(1_796_054_399_999), 10).unwrap(),
        "https://fapi.binance.com/fapi/v1/klines?symbol=1000PEPEUSDT&interval=1d&limit=10&endTime=1796054399999"
    );
    assert_eq!(PAGE_LIMIT, 1_500);
    assert_eq!(MAX_PAGES, 400);
}

#[test]
fn url_arguments_are_checked() {
    for bad in ["btcusdt", "BTC&x=1", "", "BTC USDT", "BTC/USDT"] {
        assert!(
            matches!(klines_url(bad, "4h", None, 10), Err(FlowError::BadCoin(_))),
            "{bad:?}"
        );
    }
    for bad in ["1w", "2h", "", "4h&x=1"] {
        assert!(
            matches!(
                klines_url("BTCUSDT", bad, None, 10),
                Err(FlowError::BadArgument(_))
            ),
            "{bad:?}"
        );
    }
    for limit in [0, 1_501] {
        assert!(klines_url("BTCUSDT", "4h", None, limit).is_err());
    }
    assert!(klines_url("BTCUSDT", "4h", Some(-1), 10).is_err());
    assert!(klines_url("BTCUSDT", "4h", Some(0), 10).is_ok());
}

#[test]
fn statuses() {
    assert_eq!(
        status_error(429, Some("12"), ""),
        FlowError::RateLimited {
            retry_after_s: Some(12),
            banned: false
        }
    );
    assert_eq!(
        status_error(418, Some(" 120 "), "{}"),
        FlowError::RateLimited {
            retry_after_s: Some(120),
            banned: true
        }
    );
    assert_eq!(
        status_error(429, Some("soon"), ""),
        FlowError::RateLimited {
            retry_after_s: None,
            banned: false
        }
    );
    assert_eq!(
        status_error(400, None, r#"{"code":-1121,"msg":"Invalid symbol."}"#),
        FlowError::NotListed("Invalid symbol.".into())
    );
    assert_eq!(
        status_error(400, None, r#"{"code":-1120,"msg":"Invalid interval."}"#),
        FlowError::Exchange {
            code: -1120,
            message: "Invalid interval.".into()
        }
    );
    let long = "x".repeat(10_000);
    match status_error(502, None, &long) {
        FlowError::Http(m) => assert!(m.starts_with("status 502: x") && m.len() < 400),
        other => panic!("{other:?}"),
    }
    assert!(matches!(status_error(400, None, "{}"), FlowError::Http(_)));
}

#[test]
fn bad_arguments_fail_before_any_request() {
    assert!(matches!(
        fetch_history("BTC-USD", "4h", 0, 1, 1, &[]),
        Err(FlowError::BadCoin(_))
    ));
    assert!(matches!(
        fetch_history("BTC", "2h", 0, 1, 1, &[]),
        Err(FlowError::BadArgument(_))
    ));
    // Zero pages: no request at all, an empty partial history.
    let h = fetch_history("BTC", "4h", 0, 1, 0, &[]).unwrap();
    assert!(h.candles.is_empty() && h.partial);
}

#[test]
fn agent_builds() {
    let _agent: ureq::Agent = agent_config().into();
}
