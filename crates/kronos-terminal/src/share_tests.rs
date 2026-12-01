// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Tests for `share.rs` (kept apart to keep that file readable).

use super::*;
use kronos_backtest::montecarlo::{McConfig, simulate, trade_returns};
use kronos_backtest::robustness::{DEFAULT_IN_SAMPLE, cost_stress, split};
use kronos_core::graph::{Field, Graph};
use kronos_core::indicators::Anchor;
use kronos_core::{Bar, ExitPolicy, PRESET_FORMAT_TAG, RiskPolicy};

fn node(id: &str, op: Op, inputs: &[&str]) -> Node {
    Node {
        id: id.into(),
        op,
        inputs: inputs.iter().map(|s| s.to_string()).collect(),
        label: String::new(),
        pos: [0.0, 0.0],
    }
}

fn preset(nodes: Vec<Node>, conditions: &[&str]) -> Preset {
    Preset {
        format_tag: PRESET_FORMAT_TAG,
        name: "Test".into(),
        coin: "BTC".into(),
        interval: "1h".into(),
        side: Side::Long,
        conditions: conditions.iter().map(|s| s.to_string()).collect(),
        exit: ExitPolicy::default(),
        risk: RiskPolicy::default(),
        graph: Graph { nodes },
    }
}

fn field(id: &str, f: Field) -> Node {
    node(id, Op::Field { field: f }, &[])
}

fn lines(nodes: Vec<Node>, cond: &str) -> Vec<String> {
    describe(&preset(nodes, &[cond]))
}

// ---- export / import

#[test]
fn strategy_text_round_trips() {
    let p = Preset::example_band_reclaim("ETH");
    assert_eq!(extract_preset(&strategy_text(&p)).unwrap(), p);
}

#[test]
fn extracts_from_code_fence() {
    let p = Preset::example_band_reclaim("BTC");
    let text = format!("```json\n{}\n```", strategy_text(&p));
    assert_eq!(extract_preset(&text).unwrap(), p);
}

#[test]
fn stray_quote_after_an_unclosed_brace_does_not_hide_the_strategy() {
    let p = Preset::example_band_reclaim("BTC");
    let text = format!(
        "I changed the stop, see {{ \"stop_atr ... and here it is:\n{}\nDone.",
        strategy_text(&p)
    );
    assert_eq!(extract_preset(&text).unwrap(), p);
}

#[test]
fn extracts_from_prose_before_and_after() {
    let p = Preset::example_band_reclaim("BTC");
    let text = format!(
        "Sure, here is the updated version {{with a tweak}}:\n\n{}\n\nLet me know if you want more.",
        strategy_text(&p)
    );
    assert_eq!(extract_preset(&text).unwrap(), p);
}

#[test]
fn skips_a_broken_first_object() {
    let p = Preset::example_band_reclaim("BTC");
    let text = format!("first try {{\"name\": }} then {}", strategy_text(&p));
    assert_eq!(extract_preset(&text).unwrap(), p);
}

#[test]
fn braces_inside_strings_do_not_break_the_scan() {
    let mut p = Preset::example_band_reclaim("BTC");
    p.name = "Odd } name { with \"quotes\" and \\ slashes".into();
    let text = format!("pasted: {} thanks", strategy_text(&p));
    assert_eq!(extract_preset(&text).unwrap(), p);
}

#[test]
fn finds_a_preset_wrapped_in_another_object() {
    let p = Preset::example_band_reclaim("BTC");
    let text = format!("{{\"strategy\": {}}}", strategy_text(&p));
    assert_eq!(extract_preset(&text).unwrap(), p);
}

#[test]
fn empty_input_message() {
    assert_eq!(extract_preset("  \n ").unwrap_err(), "Nothing pasted yet");
}

#[test]
fn no_json_message() {
    assert_eq!(
        extract_preset("just some words").unwrap_err(),
        "No strategy found in the pasted text"
    );
    assert_eq!(
        extract_preset("{\"unrelated\": 1}").unwrap_err(),
        "No strategy found in the pasted text"
    );
}

#[test]
fn invalid_preset_returns_the_engine_reason() {
    let mut p = Preset::example_band_reclaim("BTC");
    p.format_tag += 1;
    let err = extract_preset(&strategy_text(&p)).unwrap_err();
    assert!(err.contains("unknown format_tag"), "{err}");
    let mut q = Preset::example_band_reclaim("BTC");
    q.conditions = vec!["nope".into()];
    let err = extract_preset(&strategy_text(&q)).unwrap_err();
    assert!(err.contains("`nope` is not a node"), "{err}");
}

#[test]
fn cut_off_paste_is_reported() {
    let p = Preset::example_band_reclaim("BTC");
    let text = strategy_text(&p);
    let cut = &text[..text.len() / 2];
    assert!(extract_preset(cut).unwrap_err().contains("cut off"));
}

#[test]
fn huge_unclosed_brace_paste_is_rejected_fast() {
    let t = std::time::Instant::now();
    let big = "{".repeat(900_000);
    let err = extract_preset(&big).unwrap_err();
    assert!(err.contains("cut off"), "{err}");
    assert!(t.elapsed().as_secs_f64() < 1.0, "{:?}", t.elapsed());
    let too_big = "{".repeat(1_000_001);
    assert_eq!(
        extract_preset(&too_big).unwrap_err(),
        "That paste is too large to be a strategy"
    );
}

#[test]
fn many_blocks_still_find_the_preset() {
    let junk = "{} ".repeat(5_000);
    let text = format!(
        "{junk}\n{}",
        strategy_text(&Preset::example_band_reclaim("BTC"))
    );
    assert!(extract_preset(&text).is_ok());
    assert_eq!(brace_blocks("a {x} {\"}\": {y}}").len(), 3);
}

// ---- describe

#[test]
fn describe_gt_and_lt() {
    let nodes = vec![
        field("close", Field::Close),
        node("ema", Op::Ema { len: 200 }, &["close"]),
        node("up", Op::Gt, &["close", "ema"]),
        node("rsi", Op::Rsi { len: 14 }, &["close"]),
        node("c40", Op::Const { value: 40.0 }, &[]),
        node("low", Op::Lt, &["rsi", "c40"]),
    ];
    assert_eq!(
        lines(nodes.clone(), "up"),
        ["Close is above EMA 200 of close"]
    );
    assert_eq!(lines(nodes, "low"), ["RSI 14 of close is below 40"]);
}

#[test]
fn describe_breakout_with_delay() {
    let nodes = vec![
        field("close", Field::Close),
        field("high", Field::High),
        node("hh", Op::Highest { len: 20 }, &["high"]),
        node("prev", Op::Delay { bars: 1 }, &["hh"]),
        node("brk", Op::CrossAbove, &["close", "prev"]),
    ];
    assert_eq!(
        lines(nodes, "brk"),
        ["Close crosses above the highest high of the last 20 candles, 1 candle ago"]
    );
}

#[test]
fn describe_between() {
    let nodes = vec![
        field("close", Field::Close),
        field("low", Field::Low),
        field("high", Field::High),
        node("lo", Op::Lowest { len: 20 }, &["low"]),
        node("hi", Op::Highest { len: 20 }, &["high"]),
        node("inside", Op::Between, &["close", "lo", "hi"]),
    ];
    assert_eq!(
        lines(nodes, "inside"),
        [
            "Close is between the lowest low of the last 20 candles and the highest high of the last 20 candles"
        ]
    );
}

#[test]
fn describe_at_least_and_recent() {
    let nodes = vec![
        field("close", Field::Close),
        node("ema", Op::Ema { len: 200 }, &["close"]),
        node("up", Op::Gt, &["close", "ema"]),
        node("rsi", Op::Rsi { len: 14 }, &["close"]),
        node("c40", Op::Const { value: 40.0 }, &[]),
        node("low", Op::Lt, &["rsi", "c40"]),
        node("two", Op::AtLeast { k: 2 }, &["up", "low", "up"]),
        node("was", Op::Recent { bars: 5 }, &["low"]),
    ];
    assert_eq!(
        lines(nodes.clone(), "two"),
        [
            "At least 2 of: (close is above EMA 200 of close), (RSI 14 of close is below 40), (close is above EMA 200 of close)"
        ]
    );
    assert_eq!(
        lines(nodes, "was"),
        ["(RSI 14 of close is below 40) was true within the last 5 candles"]
    );
}

#[test]
fn describe_rises_streak_within_and_math() {
    let nodes = vec![
        field("close", Field::Close),
        field("open", Field::Open),
        node("gt", Op::Gt, &["close", "open"]),
        node("r", Op::Rises, &["gt"]),
        node("s", Op::Streak { bars: 3 }, &["gt"]),
        node("w", Op::Within { pct: 0.005 }, &["close", "open"]),
        node("atr", Op::Atr { len: 14 }, &[]),
        node("sum", Op::Add, &["open", "atr"]),
        node("beat", Op::Gt, &["close", "sum"]),
        node("chg", Op::Change { bars: 10 }, &["close"]),
        node("zero", Op::Const { value: 2.5 }, &[]),
        node("hot", Op::Gt, &["chg", "zero"]),
    ];
    assert_eq!(
        lines(nodes.clone(), "r"),
        ["(close is above open) just turned true"]
    );
    assert_eq!(
        lines(nodes.clone(), "s"),
        ["(close is above open) was true for 3 candles in a row"]
    );
    assert_eq!(lines(nodes.clone(), "w"), ["Close is within 0.5% of open"]);
    assert_eq!(
        lines(nodes.clone(), "beat"),
        ["Close is above (open + ATR 14)"]
    );
    assert_eq!(
        lines(nodes, "hot"),
        ["The percent change of close over 10 candles is above 2.5"]
    );
}

fn every_op() -> Vec<Op> {
    vec![
        Op::Field {
            field: Field::Close,
        },
        Op::Const { value: 1.0 },
        Op::Atr { len: 14 },
        Op::Vwap { len: 20 },
        Op::Avwap {
            anchor: Anchor::Day,
        },
        Op::Cvd { len: 10 },
        Op::LiqImbalance { len: 10 },
        Op::BuyRatio { len: 30 },
        Op::VpPoc { lookback: 100 },
        Op::VpVah { lookback: 100 },
        Op::VpVal { lookback: 100 },
        Op::SwingFib {
            lookback: 30,
            level: 0.618,
        },
        Op::Sma { len: 50 },
        Op::Ema { len: 21 },
        Op::Rsi { len: 14 },
        Op::BollUpper { len: 20, k: 2.0 },
        Op::BollLower { len: 20, k: 2.0 },
        Op::VolRatio {
            fast: 10,
            slow: 120,
        },
        Op::Delay { bars: 2 },
        Op::Not,
        Op::Gt,
        Op::Lt,
        Op::Within { pct: 0.01 },
        Op::CrossAbove,
        Op::CrossBelow,
        Op::Between,
        Op::And,
        Op::Or,
        Op::Xor,
        Op::Nand,
        Op::Nor,
        Op::AtLeast { k: 2 },
        Op::Streak { bars: 3 },
        Op::Recent { bars: 3 },
        Op::Rises,
        Op::Highest { len: 20 },
        Op::Lowest { len: 20 },
        Op::Change { bars: 5 },
        Op::Add,
        Op::Sub,
        Op::Mul,
        Op::Div,
    ]
}

/// Wires every op to plain inputs so each one appears as a condition.
fn all_ops_preset() -> Preset {
    let mut nodes = vec![
        field("a", Field::Close),
        field("b", Field::Open),
        field("c", Field::High),
    ];
    let mut conds = Vec::new();
    for (k, op) in every_op().into_iter().enumerate() {
        let (lo, hi) = op.arity();
        let take = lo.max(1).min(hi).min(3);
        let inputs: Vec<&str> = ["a", "b", "c"][..take].to_vec();
        let id = format!("n{k}");
        nodes.push(node(&id, op, if lo == 0 { &[] } else { &inputs }));
        conds.push(id);
    }
    let refs: Vec<&str> = conds.iter().map(String::as_str).collect();
    preset(nodes, &refs)
}

#[test]
fn describe_covers_every_op_with_non_empty_text() {
    let p = all_ops_preset();
    p.check().expect("the all-ops preset is valid");
    let out = describe(&p);
    assert_eq!(out.len(), every_op().len());
    assert!(out.iter().all(|l| !l.trim().is_empty()), "{out:?}");
    assert!(out.iter().all(|l| !l.contains("missing")), "{out:?}");
}

#[test]
fn describe_survives_missing_input_and_missing_node() {
    let nodes = vec![node("g", Op::Gt, &["only_one"]), node("x", Op::And, &[])];
    let out = describe(&preset(nodes.clone(), &["g"]));
    assert!(out[0].contains("(missing node only_one)"), "{out:?}");
    let out = describe(&preset(nodes.clone(), &["x"]));
    assert!(out[0].contains("missing input"), "{out:?}");
    let out = describe(&preset(nodes, &["ghost"]));
    assert!(out[0].contains("missing node ghost"), "{out:?}");
}

#[test]
fn describe_stops_on_deep_nesting_and_cycles() {
    let mut nodes = vec![field("f", Field::Close)];
    let mut prev = "f".to_string();
    for k in 0..40 {
        let id = format!("d{k}");
        nodes.push(node(&id, Op::Delay { bars: 1 }, &[&prev]));
        prev = id;
    }
    let out = describe(&preset(nodes, &[&prev]));
    assert!(!out[0].is_empty());
    // A cycle that compile would reject must still end.
    let cyc = vec![node("a", Op::Not, &["b"]), node("b", Op::Not, &["a"])];
    assert!(!describe(&preset(cyc, &["a"]))[0].is_empty());
}

#[test]
fn describe_wide_deep_fan_out_stays_small_and_fast() {
    let mut nodes = vec![field("f", Field::Close)];
    nodes.push(node("a0", Op::Gt, &["f", "f"]));
    let mut prev = "a0".to_string();
    for k in 1..=12 {
        let id = format!("a{k}");
        let ins: Vec<&str> = (0..20).map(|_| prev.as_str()).collect();
        nodes.push(node(&id, Op::And, &ins));
        prev = id;
    }
    let t = std::time::Instant::now();
    let out = describe(&preset(nodes, &[&prev]));
    assert!(t.elapsed().as_secs_f64() < 1.0, "{:?}", t.elapsed());
    assert_eq!(out.len(), 1);
    assert!(out[0].len() < 1_000, "{}", out[0].len());
}

// ---- prompt

const T0: i64 = 1_764_000_000_000;

fn bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|k| {
            let p = 100.0 + (k as f64 * 0.37).sin() * 8.0 + k as f64 * 0.02;
            Bar::ohlcv(
                T0 + k as i64 * 3_600_000,
                p,
                p + 1.5,
                p - 1.5,
                p + 0.4,
                10.0,
            )
        })
        .collect()
}

struct Fixture {
    preset: Preset,
    cfg: Config,
    report: Report,
    stats: Stats,
    split: Split,
    stress: Vec<Stress>,
    mc: Option<McResult>,
    n: usize,
}

fn fixture() -> Fixture {
    let nodes = vec![
        field("close", Field::Close),
        node("sma", Op::Sma { len: 5 }, &["close"]),
        node("up", Op::Gt, &["close", "sma"]),
    ];
    let mut preset = preset(nodes, &["up"]);
    preset.exit.stop_atr = 1.0;
    preset.exit.target_atr = 1.5;
    preset.exit.max_bars = 6;
    let compiled = preset.check().unwrap();
    let data = bars(600);
    let cfg = Config::default();
    let ev = preset.evaluate(&compiled, &data);
    let report = kronos_backtest::run_with(&preset, &ev, &data, &cfg);
    assert!(report.metrics.trades > 20, "fixture needs trades");
    let stats = kronos_backtest::stats::compute(&report, &data, cfg.start_equity, 3_600_000);
    let sp = split(&report, data.len(), DEFAULT_IN_SAMPLE, cfg.start_equity);
    let stress = cost_stress(&preset, &ev, &data, &cfg, &[1.0, 2.0, 3.0]);
    let mc = simulate(
        &trade_returns(&report, cfg.start_equity),
        &McConfig::default(),
    );
    Fixture {
        preset,
        cfg,
        report,
        stats,
        split: sp,
        stress,
        mc,
        n: data.len(),
    }
}

fn full_input(f: &Fixture) -> PromptInput<'_> {
    PromptInput {
        preset: &f.preset,
        coin: "BTC",
        interval: "1h",
        candles: f.n,
        first_ms: Some(T0),
        last_ms: Some(T0 + (f.n as i64 - 1) * 3_600_000),
        cfg: &f.cfg,
        report: Some(&f.report),
        stats: Some(&f.stats),
        split: Some(&f.split),
        stress: &f.stress,
        mc: f.mc.as_ref(),
    }
}

fn bare_input<'a>(f: &'a Fixture) -> PromptInput<'a> {
    PromptInput {
        report: None,
        stats: None,
        split: None,
        stress: &[],
        mc: None,
        ..full_input(f)
    }
}

/// The prompt goes through clipboards, chats and terminals, so it must be plain
/// ASCII: no typographic dashes or quotes that some of them mangle.
fn assert_clean(text: &str) {
    assert!(text.is_ascii(), "non-ascii character in prompt");
}

#[test]
fn prompt_has_sections_in_order() {
    let f = fixture();
    let t = ai_prompt(&full_input(&f));
    let heads = [
        "KRONOS is a desktop terminal",
        "## The strategy\n",
        "## Backtest on the loaded candles",
        "## How KRONOS strategies are written",
        "## The strategy as JSON",
        "## What I want from you",
    ];
    let mut at = 0;
    for h in heads {
        let k = t[at..]
            .find(h)
            .unwrap_or_else(|| panic!("missing or out of order: {h}"));
        at += k + h.len();
    }
}

#[test]
fn prompt_json_fence_reads_back_to_the_same_preset() {
    let f = fixture();
    let t = ai_prompt(&full_input(&f));
    let start = t.find("```json\n").unwrap() + 8;
    let end = start + t[start..].find("\n```").unwrap();
    assert_eq!(extract_preset(&t[start..end]).unwrap(), f.preset);
    assert_eq!(
        extract_preset(&t).unwrap(),
        f.preset,
        "whole prompt reads back too"
    );
}

#[test]
fn prompt_numbers_carry_units() {
    let f = fixture();
    let t = ai_prompt(&full_input(&f));
    for needle in [
        "taker fee 0.045% per side",
        "slippage 2 bps per side",
        "funding 0.00125% per hour",
        "on $10,000 start equity",
        "win rate ",
        "max drawdown ",
        "% of equity",
        " R per trade",
        "1 x ATR(14)",
        "1.5 x ATR(14)",
        "6 candles in the trade",
        "0.5% of equity lost if the stop is hit",
        "max leverage 3x",
        "5,000 USD",
        "Fees and slippage at 2x",
        "Fees and slippage at 3x",
        "first 70% of candles",
        "last 30% of candles",
        "Monte Carlo:",
        "Chance of ending below start equity",
        "95th percentile max drawdown",
        "from 2025-11-24 to 2025-12-19 (UTC dates)",
        "fills at the next candle's open",
    ] {
        assert!(t.contains(needle), "missing `{needle}` in:\n{t}");
    }
    assert!(t.contains("1. Close is above SMA 5 of close"), "{t}");
    assert!(!t.contains("Fees and slippage at 1x"));
}

#[test]
fn prompt_without_backtest_says_so_once() {
    let f = fixture();
    let t = ai_prompt(&bare_input(&f));
    let line = "No backtest has run on these candles yet, so there are no results to report.";
    assert_eq!(t.matches(line).count(), 1);
    assert!(!t.contains("Net P&L"));
    assert!(!t.contains("win rate"));
    assert!(t.contains("## The strategy as JSON"));
}

#[test]
fn prompt_with_zero_trades_prints_no_zero_table() {
    let f = fixture();
    let mut empty = f.report.clone();
    empty.trades.clear();
    empty.metrics = kronos_backtest::Metrics::default();
    let input = PromptInput {
        report: Some(&empty),
        ..bare_input(&f)
    };
    let t = ai_prompt(&input);
    assert!(t.contains("made 0 trades"));
    assert!(!t.contains("Profit factor"));
}

#[test]
fn prompt_is_plain_ascii() {
    let f = fixture();
    assert_clean(&ai_prompt(&full_input(&f)));
    assert_clean(&ai_prompt(&bare_input(&f)));
    let all = all_ops_preset();
    let input = PromptInput {
        preset: &all,
        ..bare_input(&f)
    };
    assert_clean(&ai_prompt(&input));
    assert_clean(&ai_prompt(&PromptInput {
        preset: &Preset::example_band_reclaim("BTC"),
        ..full_input(&f)
    }));
}

#[test]
fn node_table_describes_data_nodes_truthfully() {
    let row = |name: &str| NODE_TABLE.iter().find(|r| r.0 == name).unwrap().3;
    assert!(row("cvd").contains("Sum over len candles"));
    assert!(row("liq_imbalance").contains("/ their total"));
    assert!(row("liq_imbalance").contains("No data feed"));
    assert!(row("cvd").contains("By default from Binance futures"));
    assert!(!row("cvd").contains("never has a value"));
    assert!(row("buy_ratio").contains("only candles recorded while the app was open"));
    assert!(row("vp_vah").contains("70%"));
    for name in ["vp_poc", "vp_vah", "vp_val"] {
        assert!(row(name).contains("spread evenly"), "{name}");
        assert!(row(name).contains("48"), "{name}");
    }
    assert!(row("vp_poc").contains("middle of the fullest"));
}

#[test]
fn monte_carlo_line_names_the_block_method_and_its_length() {
    let f = fixture();
    let cfg = McConfig {
        method: Method::Blocks,
        block_len: Some(5),
        ..McConfig::default()
    };
    let blocks = simulate(&trade_returns(&f.report, f.cfg.start_equity), &cfg).unwrap();
    let mut input = full_input(&f);
    input.mc = Some(&blocks);
    let text = ai_prompt(&input);
    assert!(
        text.contains("runs of 5 consecutive trades drawn at random with replacement"),
        "{text}"
    );
    assert_clean(&text);
}

#[test]
fn monte_carlo_line_prints_the_block_length_really_used() {
    let f = fixture();
    let rets = trade_returns(&f.report, f.cfg.start_equity);
    let run = |block_len, horizon| {
        let cfg = McConfig {
            method: Method::Blocks,
            block_len,
            horizon,
            ..McConfig::default()
        };
        let mc = simulate(&rets, &cfg).unwrap();
        let mut input = full_input(&f);
        input.mc = Some(&mc);
        ai_prompt(&input)
    };
    // Asked for far more than there are trades: the capped length is printed.
    let capped = run(Some(100_000), None);
    assert!(
        capped.contains(&format!("runs of {} consecutive trades", rets.len())),
        "{capped}"
    );
    // A path shorter than the block is one run of that many trades.
    let short = run(Some(50), Some(7));
    assert!(short.contains("runs of 7 consecutive trades"), "{short}");
    // One trade per block is plain resampling, and reads that way.
    let single = run(Some(1), None);
    assert!(
        single.contains("single trades drawn at random with replacement"),
        "{single}"
    );
    assert!(!single.contains("1 consecutive trades"), "{single}");
}

#[test]
fn monte_carlo_line_flags_a_trade_count_mismatch() {
    let f = fixture();
    let n = f.report.trades.len();
    let mut other = f.mc.clone().unwrap();
    other.method = Method::Shuffle;
    other.trades_per_path = n + 7;
    let mut input = full_input(&f);
    input.mc = Some(&other);
    let text = ai_prompt(&input);
    assert!(
        text.contains(&format!(
            "paths of {} trades each, the backtest had {n}",
            n + 7
        )),
        "{text}"
    );
    assert!(!text.contains("the same trades in random order"));
    let mut equal = other.clone();
    equal.trades_per_path = n;
    input.mc = Some(&equal);
    assert!(ai_prompt(&input).contains("the same trades in random order"));
}

#[test]
fn node_table_lists_every_op() {
    for op in every_op() {
        let v = serde_json::to_value(&op).unwrap();
        let name = v["op"].as_str().unwrap();
        assert!(
            NODE_TABLE.iter().any(|r| r.0 == name),
            "node table misses `{name}`"
        );
    }
    assert_eq!(NODE_TABLE.len(), every_op().len());
}

#[test]
fn money_and_dates_format() {
    assert_eq!(money(1_234_567.4), "$1,234,567");
    assert_eq!(money(-999.6), "-$1,000");
    assert_eq!(money(12.5), "$12.50");
    assert_eq!(ymd(0), "1970-01-01");
    assert_eq!(ymd(T0), "2025-11-24");
    assert_eq!(num(0.0), "0");
    assert_eq!(num(-0.0000001), "0");
    assert_eq!(num(2.50), "2.5");
}

#[test]
fn describe_order_flow_and_profile_nodes() {
    let nodes = vec![
        field("close", Field::Close),
        node("poc", Op::VpPoc { lookback: 100 }, &[]),
        node("vah", Op::VpVah { lookback: 50 }, &[]),
        node("val", Op::VpVal { lookback: 50 }, &[]),
        node("br", Op::BuyRatio { len: 30 }, &[]),
        node("half", Op::Const { value: 0.5 }, &[]),
        node("above", Op::Gt, &["close", "poc"]),
        node("buying", Op::Gt, &["br", "half"]),
        node("inside", Op::Between, &["close", "val", "vah"]),
    ];
    assert_eq!(
        lines(nodes.clone(), "above"),
        ["Close is above the volume point of control of the last 100 candles"]
    );
    assert_eq!(
        lines(nodes.clone(), "buying"),
        ["The taker buy ratio of the last 30 candles is above 0.5"]
    );
    let inside = lines(nodes, "inside").join(" ");
    assert!(
        inside.contains("the value area low of the last 50 candles"),
        "{inside}"
    );
    assert!(
        inside.contains("the value area high of the last 50 candles"),
        "{inside}"
    );
}

#[test]
fn describe_anchored_vwap_names_the_utc_period() {
    let nodes = vec![
        field("close", Field::Close),
        node(
            "av",
            Op::Avwap {
                anchor: Anchor::Week,
            },
            &[],
        ),
        node("above", Op::Gt, &["close", "av"]),
    ];
    assert_eq!(
        lines(nodes, "above"),
        ["Close is above the VWAP anchored at the start of the UTC week"]
    );
}
