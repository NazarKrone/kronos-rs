// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Guards for the Guide page: plain writing, the order of the sections, a
//! Words list that covers the terms the texts use, and a worked example that
//! names only boxes and labels the app really has.

use kronos_core::{Op, Preset, Side};

use super::*;
use crate::help::tests::{assert_plain, code_only, has_word, on_screen, sentences};

/// Every string of the Guide page with a short name of where it sits.
fn guide_texts(with_words: bool) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    for s in sections()
        .iter()
        .filter(|s| with_words || s.title != "Words")
    {
        out.push((s.title, s.title));
        out.push((s.title, s.lead));
        for b in s.blocks {
            match b {
                Block::Para(p) => out.push((s.title, *p)),
                Block::Steps(steps) => out.extend(steps.iter().map(|t| (s.title, *t))),
                Block::Table { head, rows } => {
                    let cells = head.iter().chain(rows.iter().flat_map(|r| r.iter()));
                    out.extend(cells.map(|t| (s.title, *t)));
                }
            }
        }
    }
    out
}

/// The help texts, read through their public lookups.
fn help_texts() -> Vec<&'static str> {
    use crate::help::{Screen, card, control, switch, tab, tip};
    let names = [include_str!("help.rs"), include_str!("help_trade.rs")];
    let keys: Vec<_> = names
        .iter()
        .flat_map(|src| crate::help::tests::literals(&code_only(src)))
        .collect();
    let mut out: Vec<&'static str> = keys
        .iter()
        .filter_map(|(_, k)| switch(k).or(tab(k)).or(card(k)).or(control(k)))
        .collect();
    let screens = [
        Screen::Chart,
        Screen::Builder,
        Screen::Presets,
        Screen::Results,
        Screen::Options,
    ];
    out.extend(screens.map(tip));
    out
}

fn steps_of(title: &str) -> Vec<&'static str> {
    let s = sections().iter().find(|s| s.title == title);
    let s = s.unwrap_or_else(|| panic!("no section {title}"));
    s.blocks
        .iter()
        .flat_map(|b| match b {
            Block::Steps(steps) => steps.to_vec(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn every_guide_text_reads_plainly() {
    assert_plain(guide_texts(true));
    for s in sections() {
        assert_eq!(sentences(s.lead).len(), 1, "lead of {}", s.title);
        assert!(!s.blocks.is_empty(), "{} has no body", s.title);
    }
}

#[test]
fn the_sections_come_in_the_asked_order() {
    let titles: Vec<&str> = sections().iter().map(|s| s.title).collect();
    assert_eq!(
        titles,
        [
            "What this is",
            "Six words first",
            "Your first five minutes",
            "The five screens",
            "Reading the chart",
            "Building a rule",
            "Is the result any good",
            "Order flow in one minute",
            "Options, GEX and DEX in one minute",
            "Real orders on Hyperliquid",
            "What this app does not do",
            "Words",
        ]
    );
}

#[test]
fn what_this_is_takes_three_sentences() {
    let first = &sections()[0];
    let body: usize = first
        .blocks
        .iter()
        .map(|b| match b {
            Block::Para(p) => sentences(p).len(),
            _ => panic!("only paragraphs here"),
        })
        .sum();
    assert_eq!(1 + body, 3);
}

#[test]
fn every_table_row_is_as_wide_as_its_header() {
    for s in sections() {
        for b in s.blocks {
            if let Block::Table { head, rows } = b {
                assert!((2..=3).contains(&head.len()), "{}", s.title);
                for r in rows.iter() {
                    assert_eq!(r.len(), head.len(), "{}: {r:?}", s.title);
                }
            }
        }
    }
}

#[test]
fn the_words_list_is_alphabetical_and_has_the_must_have_terms() {
    let terms: Vec<String> = words().iter().map(|w| w[0].to_lowercase()).collect();
    let mut sorted = terms.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(terms, sorted, "the Words list is out of order or repeats");
    let must = [
        "candle",
        "long",
        "short",
        "perp",
        "stop",
        "target",
        "fee",
        "leverage",
        "funding",
        "drawdown",
        "profit factor",
        "taker",
        "delta",
        "cvd",
        "footprint",
        "vwap",
        "open interest",
        "gamma",
        "premium",
        "monte carlo",
    ];
    for m in must {
        assert!(terms.iter().any(|t| t == m), "{m} is missing from Words");
    }
}

#[test]
fn every_word_in_the_list_is_used_in_the_guide_or_the_help() {
    let mut texts: Vec<&str> = guide_texts(false).into_iter().map(|(_, t)| t).collect();
    texts.extend(help_texts());
    assert!(texts.len() > 200, "only {} texts were read", texts.len());
    let unused: Vec<&str> = words()
        .iter()
        .map(|w| w[0])
        .filter(|term| !texts.iter().any(|t| has_word(t, term)))
        .collect();
    assert!(unused.is_empty(), "defined but never used: {unused:?}");
}

#[test]
fn the_worked_example_names_only_boxes_from_the_node_list() {
    let palette = crate::nodes::palette();
    let steps = steps_of("Building a rule").join(" ");
    for name in EXAMPLE_NODES {
        assert!(
            palette.iter().any(|e| e.name == *name && e.make.is_some()),
            "{name} is not an addable box in the node list"
        );
        assert!(steps.contains(name), "the steps never use {name}");
    }
}

/// The op a palette entry adds, by its name in the list.
fn op_of(name: &str) -> Op {
    let palette = crate::nodes::palette();
    let entry = palette.iter().find(|e| e.name == name);
    let make = entry.and_then(|e| e.make);
    make.unwrap_or_else(|| panic!("{name} is not addable"))()
}

#[test]
fn the_worked_example_matches_the_boxes_it_uses() {
    // Above and Below have an A and a B row; SMA and RSI take one wire.
    for name in ["Above", "Below"] {
        assert_eq!(op_of(name).arity(), (2, 2), "{name}");
    }
    for name in ["SMA", "RSI"] {
        assert_eq!(op_of(name).arity(), (1, 1), "{name}");
    }
    assert_eq!(
        op_of("RSI"),
        Op::Rsi { len: 14 },
        "the steps leave Length at 14"
    );
    let label = |name: &str| crate::nodes::params(&op_of(name))[0].label;
    assert_eq!(label("SMA"), "Length");
    assert_eq!(label("Number"), "Value");
    // + New strategy starts with one card called Close, on the long side.
    let blank = Preset::blank(crate::app::NEW_STRATEGY_NAME, "BTC", "4h");
    let labels: Vec<&str> = blank.graph.nodes.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(labels, ["Close"]);
    assert_eq!(blank.side, Side::Long);
}

#[test]
fn the_first_five_minutes_match_the_app() {
    let pick = "Simple: Pullback in an uptrend";
    let p = crate::builtin::presets()
        .into_iter()
        .find(|p| p.name == pick);
    let p = p.unwrap_or_else(|| panic!("no built-in strategy named {pick}"));
    assert_eq!((p.coin.as_str(), p.interval.as_str()), ("ETH", "4h"));
    let mc = kronos_backtest::montecarlo::McConfig::default();
    assert_eq!(mc.sims, 10_000, "the steps say 10,000 runs");
    assert_eq!(mc.method, kronos_backtest::montecarlo::Method::Bootstrap);
    assert!(steps_of("Your first five minutes").join(" ").contains(pick));
}

#[test]
fn every_label_the_steps_click_is_on_screen() {
    let code = [
        include_str!("panels.rs"),
        include_str!("data.rs"),
        include_str!("results.rs"),
        include_str!("results_mc.rs"),
        include_str!("builder.rs"),
        include_str!("graph_view.rs"),
        include_str!("nodes.rs"),
    ]
    .map(code_only)
    .join("\n");
    let steps = [
        steps_of("Your first five minutes"),
        steps_of("Building a rule"),
    ]
    .concat()
    .join(" ");
    let clicked = [
        "Chart",
        "Results",
        "Stress test",
        "Monte Carlo",
        "TOTAL RETURN",
        "MAX DRAWDOWN",
        "PROFIT FACTOR",
        "TRADES",
        "CHANCE OF LOSS",
        "4h",
        "+ New strategy",
        "Length",
        "Value",
        "All met?",
        "Entry",
        "Side",
        "Long",
        "Short",
        "Backtest",
        "Save",
    ];
    for label in clicked {
        assert!(on_screen(&code, label), "{label} is not on screen");
        assert!(steps.contains(label), "the steps never use {label}");
    }
}

#[test]
fn every_label_the_real_steps_click_is_on_screen() {
    let code = [include_str!("panels.rs"), include_str!("trade_view.rs")]
        .map(code_only)
        .join("\n");
    let steps = steps_of("Real orders on Hyperliquid").join(" ");
    let clicked = [
        "Bot settings",
        "Real orders",
        "API wallet key",
        "Use key",
        "Network",
        "Testnet",
        "Max order",
        "Arm real orders",
        "Enter real trade",
        "Stop real orders",
    ];
    for label in clicked {
        assert!(on_screen(&code, label), "{label} is not on screen");
        assert!(steps.contains(label), "the steps never use {label}");
    }
}
