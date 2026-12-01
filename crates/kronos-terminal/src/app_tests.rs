// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use super::*;

#[test]
fn a_new_name_is_the_base_or_the_first_free_number() {
    let none: [&str; 0] = [];
    assert_eq!(free_name("New strategy", none.into_iter()), "New strategy");
    assert_eq!(
        free_name("New strategy", ["Other"].into_iter()),
        "New strategy"
    );
    assert_eq!(
        free_name("New strategy", ["New strategy"].into_iter()),
        "New strategy (2)"
    );
    let taken = ["New strategy", "New strategy (2)", "New strategy (4)"];
    assert_eq!(
        free_name("New strategy", taken.into_iter()),
        "New strategy (3)"
    );
}

#[test]
fn preset_with_loadable_odd_interval_switches() {
    assert_eq!(
        plan_market("ETH", "30m", "BTC", "1h"),
        MarketPlan::Switch {
            coin: "ETH".into(),
            interval: "30m".into()
        }
    );
    assert_eq!(plan_market("BTC", "2h", "BTC", "2h"), MarketPlan::Stay);
}

#[test]
fn preset_with_unknown_interval_stays_and_says_so() {
    assert_eq!(
        plan_market("ETH", "7m", "BTC", "1h"),
        MarketPlan::UnknownInterval
    );
}

#[test]
fn preset_coin_is_used_as_written() {
    assert_eq!(
        plan_market(" kPEPE ", "1h", "BTC", "1h"),
        MarketPlan::Switch {
            coin: "kPEPE".into(),
            interval: "1h".into()
        }
    );
    assert_eq!(plan_market("  ", "1h", "BTC", "4h"), MarketPlan::Stay);
}

/// A strategy saved to presets/ under a built-in's name is the user's edited
/// copy: it takes the built-in's place, it does not appear twice.
#[test]
fn a_saved_copy_replaces_the_strategy_of_the_same_name() {
    let named = |name: &str, coin: &str| {
        let mut p = Preset::example_band_reclaim(coin);
        p.name = name.to_string();
        p
    };
    let base = vec![named("A", "BTC"), named("B", "BTC")];
    let replaced = with_saved(base.clone(), named("B", "ETH"));
    assert_eq!(replaced.len(), 2);
    assert_eq!(replaced[1].coin, "ETH");
    assert_eq!(replaced[0], base[0]);
    let added = with_saved(base, named("C", "SOL"));
    assert_eq!(added.len(), 3);
    assert_eq!(added[2].name, "C");
}
