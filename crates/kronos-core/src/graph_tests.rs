// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use super::*;

fn node(id: &str, op: Op, inputs: &[&str]) -> Node {
    Node {
        id: id.into(),
        op,
        inputs: inputs.iter().map(|s| s.to_string()).collect(),
        label: String::new(),
        pos: [0.0, 0.0],
    }
}

fn bars(n: usize) -> Vec<Bar> {
    let t0 = 1_764_000_000_000;
    (0..n)
        .map(|i| {
            let x = i as f64;
            let c = 100.0 + (x * 0.7).sin() * 5.0 + x * 0.05;
            Bar::ohlcv(
                t0 + i as i64 * 60_000,
                c - 0.3,
                c + 1.0,
                c - 1.0,
                c,
                10.0 + (x * 1.3).cos().abs(),
            )
        })
        .collect()
}

fn sample() -> Graph {
    Graph {
        nodes: vec![
            node(
                "close",
                Op::Field {
                    field: Field::Close,
                },
                &[],
            ),
            node("rsi", Op::Rsi { len: 14 }, &["close"]),
            node("lvl", Op::Const { value: 45.0 }, &[]),
            node("rsi_low", Op::Lt, &["rsi", "lvl"]),
            node("bb_lo", Op::BollLower { len: 20, k: 2.0 }, &["close"]),
            node("near_bb", Op::Within { pct: 0.01 }, &["close", "bb_lo"]),
            node("entry", Op::And, &["rsi_low", "near_bb"]),
        ],
    }
}

#[test]
fn compiles_and_runs() {
    let out = sample().compile().unwrap().run(&bars(200));
    assert_eq!(out.get("entry").unwrap().len(), 200);
    assert!(out.get("rsi").unwrap()[13].is_nan());
    assert!(out.get("rsi").unwrap()[14].is_finite());
}

#[test]
fn no_lookahead() {
    let g = sample().compile().unwrap();
    let full = g.run(&bars(300));
    for cut in [40, 120, 299] {
        let part = g.run(&bars(cut));
        for (id, s) in &part.series {
            let f = &full.series[id][..cut];
            for (a, b) in s.iter().zip(f) {
                assert!(
                    (a.is_nan() && b.is_nan()) || a == b,
                    "node {id} changed after more bars arrived"
                );
            }
        }
    }
}

#[test]
fn rejects_cycle() {
    let g = Graph {
        nodes: vec![node("a", Op::Not, &["b"]), node("b", Op::Not, &["a"])],
    };
    assert!(matches!(g.compile(), Err(CoreError::Cycle(_))));
}

#[test]
fn rejects_bad_arity_and_missing_input() {
    let g = Graph {
        nodes: vec![node("a", Op::Gt, &["x"])],
    };
    assert!(matches!(g.compile(), Err(CoreError::Arity { .. })));
    let g = Graph {
        nodes: vec![node("a", Op::Not, &["ghost"])],
    };
    assert!(matches!(g.compile(), Err(CoreError::MissingInput { .. })));
}

#[test]
fn rejects_bad_params() {
    let g = Graph {
        nodes: vec![
            node(
                "c",
                Op::Field {
                    field: Field::Close,
                },
                &[],
            ),
            node("v", Op::VolRatio { fast: 30, slow: 10 }, &["c"]),
        ],
    };
    assert!(matches!(g.compile(), Err(CoreError::BadParam { .. })));
}

fn close_and(op_node: Node) -> Graph {
    Graph {
        nodes: vec![
            node(
                "c",
                Op::Field {
                    field: Field::Close,
                },
                &[],
            ),
            node("o", Op::Field { field: Field::Open }, &[]),
            node("p", Op::Gt, &["c", "o"]),
            node("q", Op::Lt, &["c", "o"]),
            node("r", Op::Not, &["p"]),
            op_node,
        ],
    }
}

#[test]
fn at_least_k_above_inputs_is_rejected() {
    let g = close_and(node("n", Op::AtLeast { k: 5 }, &["p", "q", "r"]));
    match g.compile() {
        Err(CoreError::BadParam { node, reason }) => {
            assert_eq!(node, "n");
            assert_eq!(reason, "k (5) is more than its 3 inputs");
        }
        other => panic!("expected BadParam, got {other:?}"),
    }
    assert!(
        close_and(node("n", Op::AtLeast { k: 3 }, &["p", "q", "r"]))
            .compile()
            .is_ok()
    );
}

#[test]
fn absurd_lengths_are_rejected() {
    for op in [
        Op::Ema {
            len: 1_000_000_000_000,
        },
        Op::Delay { bars: 10_001 },
        Op::Streak { bars: 10_001 },
        Op::VolRatio {
            fast: 5,
            slow: 10_001,
        },
        Op::AtLeast { k: 65 },
    ] {
        assert!(op.check_params().is_err(), "{op:?}");
    }
    assert_eq!(
        Op::Sma { len: 10_001 }.check_params().unwrap_err(),
        "len must be at most 10000"
    );
    assert!(Op::Ema { len: 5_000 }.check_params().is_ok());
    assert!(Op::Sma { len: 10_000 }.check_params().is_ok());
}

#[test]
fn infinity_is_not_true_in_and_or_or_is_true() {
    let g = Graph {
        nodes: vec![
            node(
                "v",
                Op::Field {
                    field: Field::Volume,
                },
                &[],
            ),
            node("one", Op::Const { value: 1.0 }, &[]),
            node("and", Op::And, &["v", "one"]),
            node("or", Op::Or, &["v", "one"]),
        ],
    };
    let mut b = bars(2);
    b[0].volume = f64::INFINITY;
    b[1].volume = 1.0;
    let out = g.compile().unwrap().run(&b);
    assert_eq!(out.get("and").unwrap(), &[0.0, 1.0]);
    assert_eq!(out.get("or").unwrap(), &[1.0, 1.0]);
    let mut o = Outputs::default();
    o.series.insert("inf".into(), vec![f64::INFINITY, 1.0]);
    assert!(!o.is_true("inf", 0));
    assert!(o.is_true("inf", 1));
}

#[test]
fn cross_detects_single_bar() {
    let a = [1.0, 1.0, 3.0, 3.0];
    let b = [2.0, 2.0, 2.0, 2.0];
    assert_eq!(cross(&a, &b, true), vec![0.0, 0.0, 1.0, 0.0]);
}

#[test]
fn json_round_trip() {
    let g = sample();
    let s = serde_json::to_string(&g).unwrap();
    assert!(s.contains("\"op\":\"rsi\""));
    assert_eq!(serde_json::from_str::<Graph>(&s).unwrap(), g);
}

#[test]
fn gates_and_math_run_and_round_trip() {
    let g = Graph {
        nodes: vec![
            node(
                "close",
                Op::Field {
                    field: Field::Close,
                },
                &[],
            ),
            node("open", Op::Field { field: Field::Open }, &[]),
            node("up", Op::Gt, &["close", "open"]),
            node("down", Op::Lt, &["close", "open"]),
            node("one", Op::Xor, &["up", "down"]),
            node("none", Op::Nor, &["up", "down"]),
            node("two", Op::AtLeast { k: 2 }, &["up", "down", "one"]),
            node("run", Op::Streak { bars: 1 }, &["up"]),
            node("hi", Op::Highest { len: 3 }, &["close"]),
            node("lo", Op::Lowest { len: 3 }, &["close"]),
            node("mid", Op::Between, &["close", "lo", "hi"]),
            node("range", Op::Sub, &["hi", "lo"]),
            node("chg", Op::Change { bars: 1 }, &["close"]),
        ],
    };
    let s = serde_json::to_string(&g).unwrap();
    assert!(s.contains("\"op\":\"xor\""));
    assert!(s.contains("\"op\":\"at_least\",\"k\":2"));
    assert_eq!(serde_json::from_str::<Graph>(&s).unwrap(), g);
    let b = bars(30);
    let out = g.compile().unwrap().run(&b);
    let col = |id: &str| out.series[id].clone();
    let (one, up, down) = (col("one"), col("up"), col("down"));
    for i in 0..b.len() {
        assert_eq!(
            one[i],
            if (up[i] > 0.5) != (down[i] > 0.5) {
                1.0
            } else {
                0.0
            }
        );
    }
    // up and down never agree, so "at least 2 of up, down, one" equals "one".
    assert_eq!(col("two"), one);
    assert!(
        col("mid")[2..].iter().all(|v| *v == 1.0),
        "close always inside its own range"
    );
    assert!(col("range")[2..].iter().all(|v| *v >= 0.0));
}
