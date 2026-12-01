// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Tests for the order-flow and volume-profile palette entries.

use super::*;

fn help_of(op: Op) -> &'static str {
    help(&op)
}

#[test]
fn flow_and_profile_nodes_are_described() {
    let nodes = [
        (Op::BuyRatio { len: 30 }, "Buy ratio 30", Category::Data),
        (Op::VpPoc { lookback: 100 }, "POC 100", Category::Signal),
        (
            Op::VpVah { lookback: 100 },
            "Value area high 100",
            Category::Signal,
        ),
        (
            Op::VpVal { lookback: 100 },
            "Value area low 100",
            Category::Signal,
        ),
    ];
    for (op, title, cat) in nodes {
        assert_eq!(auto_title(&op), title);
        assert_eq!(category(&op), cat, "{title}");
        assert!(!is_bool(&op), "{title}");
        assert!(!help_of(op.clone()).is_empty(), "{title}");
        assert_eq!(params(&op).len(), 1, "{title}");
    }
    for op in [Op::BuyRatio { len: 30 }, Op::Cvd { len: 30 }] {
        let h = help_of(op);
        assert!(h.contains("default source is Binance futures"), "{h}");
        assert!(h.contains("Bot settings can switch"), "{h}");
        assert!(!h.contains("while the app"), "{h}");
    }
    assert!(help_of(Op::VpVah { lookback: 100 }).contains("70%"));
}

#[test]
fn flow_badges_and_ranges_match_the_engine() {
    let badge = |name: &str| {
        palette()
            .into_iter()
            .find(|e| e.name == name)
            .map(|e| e.badge)
    };
    assert!(matches!(badge("Buy ratio"), Some(Some(Badge::Live))));
    assert!(matches!(badge("Taker delta"), Some(Some(Badge::Live))));
    assert!(matches!(badge("Liquidations"), Some(Some(Badge::NoFeed))));
    // The slider ends must be accepted by the engine and nothing just outside them.
    let mut op = Op::VpPoc { lookback: 100 };
    let pr = &params(&op)[0];
    for v in [pr.min, pr.max] {
        apply(&mut op, &[v]);
        assert!(op.check_params().is_ok(), "{v}");
    }
    apply(&mut op, &[0.0]);
    assert!(
        op.check_params().is_ok(),
        "apply clamps to the engine minimum"
    );
    let mut br = Op::BuyRatio { len: 30 };
    apply(&mut br, &[0.0]);
    assert_eq!(br, Op::BuyRatio { len: 1 });
}
