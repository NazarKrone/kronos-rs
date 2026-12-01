// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Built-in strategies, embedded in the binary so the app has them without a
//! presets folder. Order: simple, medium, complex, then the full-graph one.

use kronos_core::Preset;

/// (file name, JSON).
const FILES: &[(&str, &str)] = &[
    (
        "1-simple-pullback-uptrend.json",
        include_str!("../presets/1-simple-pullback-uptrend.json"),
    ),
    (
        "1-simple-vwap-discount-short.json",
        include_str!("../presets/1-simple-vwap-discount-short.json"),
    ),
    (
        "1-simple-ema-cross-short.json",
        include_str!("../presets/1-simple-ema-cross-short.json"),
    ),
    (
        "2-medium-band-fade-downtrend.json",
        include_str!("../presets/2-medium-band-fade-downtrend.json"),
    ),
    (
        "2-medium-ema-trend-calm-volatility.json",
        include_str!("../presets/2-medium-ema-trend-calm-volatility.json"),
    ),
    (
        "2-medium-vwap-discount-thrust.json",
        include_str!("../presets/2-medium-vwap-discount-thrust.json"),
    ),
    (
        "3-complex-bearish-momentum-streak.json",
        include_str!("../presets/3-complex-bearish-momentum-streak.json"),
    ),
    (
        "3-complex-momentum-vote-downtrend.json",
        include_str!("../presets/3-complex-momentum-vote-downtrend.json"),
    ),
    (
        "3-complex-vwap-discount-fresh-weakness.json",
        include_str!("../presets/3-complex-vwap-discount-fresh-weakness.json"),
    ),
    (
        "4-flagship-vwap-stretch-trend-vote.json",
        include_str!("../presets/4-flagship-vwap-stretch-trend-vote.json"),
    ),
];

/// Every built-in strategy that parses and validates. A broken file is skipped,
/// and the tests below fail the build before that can ship.
pub fn presets() -> Vec<Preset> {
    FILES
        .iter()
        .filter_map(|(_, json)| Preset::from_json(json).ok().map(|(p, _)| p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kronos_core::graph::Op;
    use std::collections::HashSet;

    #[test]
    fn every_file_parses_and_validates() {
        for (file, json) in FILES {
            if let Err(e) = Preset::from_json(json) {
                panic!("{file}: {e}");
            }
        }
        assert_eq!(presets().len(), FILES.len());
    }

    #[test]
    fn three_per_tier_plus_one_flagship() {
        let count = |tier: &str| FILES.iter().filter(|(f, _)| f.contains(tier)).count();
        assert_eq!(
            (
                count("-simple-"),
                count("-medium-"),
                count("-complex-"),
                count("-flagship-")
            ),
            (3, 3, 3, 1)
        );
        let names: HashSet<String> = presets().into_iter().map(|p| p.name).collect();
        assert_eq!(names.len(), FILES.len(), "names must be unique");
    }

    #[test]
    fn markets_load_and_names_are_clean() {
        for p in presets() {
            assert!(
                crate::data::INTERVALS.contains(&p.interval.as_str()),
                "{}",
                p.name
            );
            assert!(
                !p.coin.is_empty() && p.coin == p.coin.to_uppercase(),
                "{}",
                p.name
            );
            assert!(!p.name.contains('\u{2014}'), "{}", p.name);
        }
    }

    /// The app runs a strategy through `runnable`, which drops half-wired cards.
    /// A built-in strategy must come through whole, or its results would differ
    /// from the published ones.
    #[test]
    fn every_strategy_runs_whole_in_the_app_path() {
        for p in presets() {
            let (run, cut) = crate::graph_edit::runnable(&p);
            assert!(cut.is_empty(), "{}: cut {:?}", p.name, cut);
            assert_eq!(run.graph, p.graph, "{}", p.name);
            assert_eq!(run.conditions, p.conditions, "{}", p.name);
            assert!(run.check().is_ok(), "{}", p.name);
        }
    }

    #[test]
    fn no_dead_nodes_and_no_unfed_feeds() {
        for p in presets() {
            let mut seen: HashSet<&str> = HashSet::new();
            let mut stack: Vec<&str> = p.conditions.iter().map(String::as_str).collect();
            while let Some(id) = stack.pop() {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(n) = p.graph.nodes.iter().find(|n| n.id == id) {
                    stack.extend(n.inputs.iter().map(String::as_str));
                }
            }
            for n in &p.graph.nodes {
                assert!(
                    seen.contains(n.id.as_str()),
                    "{}: node {} feeds nothing",
                    p.name,
                    n.id
                );
                assert!(
                    !matches!(n.op, Op::Cvd { .. } | Op::LiqImbalance { .. }),
                    "{}: {} needs a feed the app does not have",
                    p.name,
                    n.id
                );
                assert!(
                    !n.label.is_empty(),
                    "{}: node {} has no label",
                    p.name,
                    n.id
                );
            }
        }
    }
}
