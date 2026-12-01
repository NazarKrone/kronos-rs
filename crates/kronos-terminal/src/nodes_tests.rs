// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Tests for the node catalog.

use super::*;
use crate::flow_history::FlowFrom;

#[test]
fn params_round_trip() {
    for entry in palette() {
        let Some(make) = entry.make else { continue };
        let op = make();
        let vals: Vec<f64> = params(&op).iter().map(|p| p.value).collect();
        let mut back = op.clone();
        apply(&mut back, &vals);
        assert_eq!(back, op, "{}", entry.name);
    }
}

fn help_of(op: Op) -> &'static str {
    help(&op)
}

#[test]
fn extreme_help_mentions_current_candle_and_delay() {
    for h in [
        help_of(Op::Highest { len: 20 }),
        help_of(Op::Lowest { len: 20 }),
    ] {
        assert!(h.contains("this one included"), "{h}");
        assert!(h.contains("Delay 1"), "{h}");
        assert!(!h.contains("Breakout levels"), "{h}");
    }
}

#[test]
fn data_node_help_matches_the_indicators() {
    let cvd = help_of(Op::Cvd { len: 30 });
    assert!(cvd.contains("buy volume minus taker sell volume"), "{cvd}");
    let liq = help_of(Op::LiqImbalance { len: 30 });
    assert!(liq.contains("divided by their total"), "{liq}");
    assert!(liq.contains("-1 to 1"), "{liq}");
    assert!(liq.contains("Needs a liquidation stream"), "{liq}");
}

#[test]
fn profile_node_help_names_the_even_spread_and_the_bins() {
    for op in [
        Op::VpPoc { lookback: 100 },
        Op::VpVah { lookback: 100 },
        Op::VpVal { lookback: 100 },
    ] {
        let h = help_of(op);
        assert!(h.contains("spread evenly"), "{h}");
        assert!(h.contains("48"), "{h}");
    }
    assert!(help_of(Op::VpPoc { lookback: 100 }).contains("middle of the price bin"));
}

#[test]
fn between_text_allows_either_order() {
    let rows = info_rows(&Op::Between, FlowFrom::Binance);
    assert_eq!(rows[0].1, "between B and C");
    assert!(help_of(Op::Between).contains("either order"));
}

#[test]
fn palette_ops_have_valid_defaults() {
    for entry in palette() {
        if let Some(make) = entry.make {
            assert!(make().check_params().is_ok(), "{}", entry.name);
        }
    }
}

#[test]
fn anchored_vwap_cards_describe_themselves() {
    for (anchor, word) in [
        (Anchor::Day, "day"),
        (Anchor::Week, "week"),
        (Anchor::Month, "month"),
    ] {
        let op = Op::Avwap { anchor };
        assert_eq!(auto_title(&op), format!("VWAP {word}"));
        assert_eq!(
            info_rows(&op, FlowFrom::Binance),
            vec![("Anchor", word.to_string())]
        );
        assert!(params(&op).is_empty());
        assert!(!is_bool(&op));
        assert_eq!(category(&op), Category::Signal);
        let h = help(&op);
        assert!(h.contains(&format!("UTC {word}")), "{h}");
        assert!(h.contains("first full"), "{h}");
    }
}

#[test]
fn palette_has_the_three_anchored_vwaps() {
    let made: Vec<Op> = palette()
        .iter()
        .filter(|e| e.name.starts_with("Anchored VWAP, "))
        .filter_map(|e| e.make.map(|m| m()))
        .collect();
    assert_eq!(
        made,
        [Anchor::Day, Anchor::Week, Anchor::Month].map(|anchor| Op::Avwap { anchor })
    );
}
