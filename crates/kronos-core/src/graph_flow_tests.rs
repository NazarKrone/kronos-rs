// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Tests for the order-flow and volume-profile source nodes.

use super::*;
use crate::Preset;

fn node(id: &str, op: Op, inputs: &[&str]) -> Node {
    Node {
        id: id.into(),
        op,
        inputs: inputs.iter().map(|s| s.to_string()).collect(),
        label: String::new(),
        pos: [0.0, 0.0],
    }
}

fn candles(n: usize, with_flow: bool) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let x = i as f64;
            let c = 100.0 + (x * 0.4).sin() * 6.0 + x * 0.02;
            let mut b = Bar::ohlcv(
                1_764_000_000_000 + i as i64 * 60_000,
                c - 0.3,
                c + 1.2,
                c - 1.1,
                c,
                10.0 + (x * 1.7).cos().abs(),
            );
            if with_flow {
                b.buy_volume = Some(4.0 + (x * 0.9).sin().abs() * 3.0);
                b.sell_volume = Some(b.volume - b.buy_volume.unwrap_or(0.0));
            }
            b
        })
        .collect()
}

fn flow_graph() -> Graph {
    Graph {
        nodes: vec![
            node("br", Op::BuyRatio { len: 5 }, &[]),
            node("poc", Op::VpPoc { lookback: 20 }, &[]),
            node("vah", Op::VpVah { lookback: 20 }, &[]),
            node("val", Op::VpVal { lookback: 20 }, &[]),
        ],
    }
}

#[test]
fn flow_nodes_round_trip_and_use_the_documented_names() {
    let g = flow_graph();
    let s = serde_json::to_string(&g).unwrap();
    for name in [
        "\"op\":\"buy_ratio\",\"len\":5",
        "\"op\":\"vp_poc\",\"lookback\":20",
        "\"op\":\"vp_vah\",\"lookback\":20",
        "\"op\":\"vp_val\",\"lookback\":20",
    ] {
        assert!(s.contains(name), "{name} missing in {s}");
    }
    assert_eq!(serde_json::from_str::<Graph>(&s).unwrap(), g);
    for n in &g.nodes {
        assert_eq!(n.op.arity(), (0, 0));
    }
}

#[test]
fn flow_nodes_run_and_match_the_indicators() {
    let b = candles(60, true);
    let out = flow_graph().compile().unwrap().run(&b);
    let direct = ind::buy_ratio(&b, 5);
    for (a, d) in out.series["br"].iter().zip(&direct) {
        assert!((a.is_nan() && d.is_nan()) || a == d);
    }
    assert!(direct[3].is_nan() && direct[4].is_finite());
    assert_eq!(out.series["poc"].len(), 60);
    assert!(out.series["poc"][18].is_nan());
    assert!(out.series["poc"][19].is_finite());
    assert!(out.series["val"][40] <= out.series["poc"][40]);
    assert!(out.series["poc"][40] <= out.series["vah"][40]);
}

#[test]
fn buy_ratio_node_is_empty_on_plain_candles_but_profile_still_works() {
    let b = candles(60, false);
    let out = flow_graph().compile().unwrap().run(&b);
    assert!(out.series["br"].iter().all(|v| v.is_nan()));
    assert!(out.series["poc"][59].is_finite());
}

#[test]
fn flow_nodes_never_look_ahead() {
    let g = flow_graph().compile().unwrap();
    let all = candles(150, true);
    let full = g.run(&all);
    for cut in [10, 25, 99] {
        let part = g.run(&all[..cut]);
        for (id, s) in &part.series {
            for (a, b) in s.iter().zip(&full.series[id][..cut]) {
                assert!((a.is_nan() && b.is_nan()) || a == b, "{id} changed");
            }
        }
    }
}

#[test]
fn flow_params_are_checked() {
    assert!(Op::BuyRatio { len: 0 }.check_params().is_err());
    assert!(Op::BuyRatio { len: 10_000 }.check_params().is_ok());
    assert_eq!(
        Op::BuyRatio { len: 10_001 }.check_params().unwrap_err(),
        "len must be at most 10000"
    );
    for make in [
        |n| Op::VpPoc { lookback: n },
        |n| Op::VpVah { lookback: n },
        |n| Op::VpVal { lookback: n },
    ] {
        assert!(make(2).check_params().is_ok());
        assert!(make(2_000).check_params().is_ok());
        for bad in [0, 1, 2_001] {
            assert_eq!(
                make(bad).check_params().unwrap_err(),
                "lookback must be between 2 and 2000"
            );
        }
    }
    let g = Graph {
        nodes: vec![node("p", Op::VpPoc { lookback: 1 }, &[])],
    };
    assert!(matches!(g.compile(), Err(CoreError::BadParam { .. })));
}

#[test]
fn preset_with_vp_poc_parses() {
    let json = format!(
        r#"{{
  "format_tag": {tag},
  "name": "Above the point of control",
  "coin": "BTC",
  "interval": "1h",
  "side": "long",
  "conditions": ["above"],
  "graph": {{ "nodes": [
    {{ "id": "close", "op": "field", "field": "close" }},
    {{ "id": "poc", "op": "vp_poc", "lookback": 100 }},
    {{ "id": "above", "op": "gt", "inputs": ["close", "poc"] }}
  ]}}
}}"#,
        tag = crate::PRESET_FORMAT_TAG
    );
    let (p, compiled) = Preset::from_json(&json).unwrap();
    assert_eq!(p.graph.nodes[1].op, Op::VpPoc { lookback: 100 });
    let out = compiled.run(&candles(150, false));
    assert!(out.series["above"][98] == 0.0, "no value yet, so false");
    assert!(out.series["poc"][99].is_finite());
}

fn avwap_bars(n: usize) -> Vec<Bar> {
    let t0 = 1_735_689_600_000 + 7 * 3_600_000;
    (0..n)
        .map(|i| {
            let c = 50.0 + (i as f64 * 0.21).sin() * 3.0;
            Bar::ohlcv(
                t0 + i as i64 * 3_600_000,
                c,
                c + 1.0,
                c - 1.0,
                c,
                4.0 + (i % 5) as f64,
            )
        })
        .collect()
}

#[test]
fn avwap_serialises_round_trips_and_matches_the_indicator() {
    let g = Graph {
        nodes: vec![node(
            "a",
            Op::Avwap {
                anchor: Anchor::Day,
            },
            &[],
        )],
    };
    let s = serde_json::to_string(&g).unwrap();
    assert!(s.contains("\"op\":\"avwap\",\"anchor\":\"day\""), "{s}");
    let back: Graph = serde_json::from_str(&s).unwrap();
    assert_eq!(back, g);
    let bars = avwap_bars(100);
    let out = g.compile().unwrap().run(&bars);
    let want = ind::anchored_vwap(&bars, Anchor::Day);
    let got = out.get("a").unwrap();
    assert_eq!(got.len(), want.len());
    assert!(
        got.iter()
            .zip(&want)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert!(got.iter().any(|v| v.is_finite()));
    assert_eq!(
        Op::Avwap {
            anchor: Anchor::Week
        }
        .arity(),
        (0, 0)
    );
}

#[test]
fn avwap_prefix_gives_the_same_values() {
    let g = Graph {
        nodes: vec![node(
            "a",
            Op::Avwap {
                anchor: Anchor::Week,
            },
            &[],
        )],
    };
    let c = g.compile().unwrap();
    let bars = avwap_bars(300);
    let full = c.run(&bars);
    let part = c.run(&bars[..150]);
    let (f, p) = (full.get("a").unwrap(), part.get("a").unwrap());
    assert!(p.iter().zip(f).all(|(a, b)| a.to_bits() == b.to_bits()));
}

#[test]
fn preset_json_with_avwap_parses() {
    let json = r#"{
  "format_tag": FORMAT,
  "name": "Above day VWAP",
  "coin": "ETH",
  "interval": "5m",
  "side": "long",
  "conditions": ["above"],
  "graph": { "nodes": [
    { "id": "close", "op": "field", "field": "close" },
    { "id": "av", "op": "avwap", "anchor": "month" },
    { "id": "above", "op": "gt", "inputs": ["close", "av"] }
  ]}
}"#
    .replace("FORMAT", &crate::PRESET_FORMAT_TAG.to_string());
    let (p, _) = Preset::from_json(&json).unwrap();
    assert_eq!(
        p.graph.nodes[1].op,
        Op::Avwap {
            anchor: Anchor::Month
        }
    );
}
