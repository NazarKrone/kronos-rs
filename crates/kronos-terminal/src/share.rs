// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Sharing a strategy as text and building an AI prompt about it.
//!
//! Pure functions, no egui. `strategy_text` and `extract_preset` are the two halves of
//! the share round trip, `describe` turns a graph into plain sentences, and `ai_prompt`
//! assembles the text a user hands to an AI agent.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write as _;

use kronos_backtest::montecarlo::{McResult, Method};
use kronos_backtest::robustness::{Split, Stress};
use kronos_backtest::stats::Stats;
use kronos_backtest::{Config, Report};
use kronos_core::graph::{Node, Op};
use kronos_core::{Preset, Side};

// ---------------------------------------------------------------- export and import

/// The preset as pretty JSON, ready to paste anywhere.
pub fn strategy_text(p: &Preset) -> String {
    p.to_json()
}

/// Key names that make a JSON object look like a preset. Used to pick which error to show.
const PRESET_KEYS: [&str; 9] = [
    "format_tag",
    "name",
    "coin",
    "interval",
    "side",
    "conditions",
    "exit",
    "risk",
    "graph",
];

/// Largest paste `extract_preset` will look at.
const MAX_PASTE_BYTES: usize = 1_000_000;
/// Most `{ ... }` blocks tried per paste, so parsing work stays bounded.
const MAX_BLOCKS: usize = 200;

/// Finds a strategy in pasted text: bare JSON, JSON in a code fence, or JSON inside prose.
/// Every `{ ... }` block is tried in order of its start, so a wrapper object or a broken
/// first block does not hide a valid preset later in the text.
pub fn extract_preset(text: &str) -> Result<Preset, String> {
    if text.trim().is_empty() {
        return Err("Nothing pasted yet".into());
    }
    if text.len() > MAX_PASTE_BYTES {
        return Err("That paste is too large to be a strategy".into());
    }
    let mut best: Option<(usize, String)> = None;
    let all = brace_blocks(text);
    let total_blocks = all.len();
    let blocks = candidate_blocks(all);
    for &(start, end) in &blocks {
        let block = &text[start..end];
        match Preset::from_json(block) {
            Ok((p, _)) => return Ok(p),
            Err(e) => {
                let score = PRESET_KEYS
                    .iter()
                    .filter(|k| block.contains(&format!("\"{k}\"")))
                    .count();
                if score > 0 && best.as_ref().is_none_or(|(s, _)| score > *s) {
                    best = Some((score, e.to_string()));
                }
            }
        }
    }
    if let Some(p) = retry_from_tag(text) {
        return Ok(p);
    }
    if let Some((_, msg)) = best {
        return Err(msg);
    }
    if total_blocks < text.matches('{').count() {
        return Err("The strategy text looks cut off: a brace is never closed".into());
    }
    Err("No strategy found in the pasted text".into())
}

/// Second chance when prose before the JSON confused the scanner (an unclosed
/// brace followed by a quote): start again at the brace that opens the object
/// holding `"format_tag"`.
fn retry_from_tag(text: &str) -> Option<Preset> {
    let tag = text.find("\"format_tag\"")?;
    let start = text[..tag].rfind('{')?;
    let tail = &text[start..];
    brace_blocks(tail)
        .into_iter()
        .take(MAX_BLOCKS)
        .find_map(|(s, e)| Preset::from_json(&tail[s..e]).ok().map(|(p, _)| p))
}

/// Byte ranges of every balanced `{ ... }` block, in order of start. Braces inside JSON
/// strings are ignored. Nested blocks are listed too, after the block that holds them.
/// One linear pass: string state is tracked only while a brace is open, so a stray quote
/// in prose before the JSON does not hide it.
fn brace_blocks(text: &str) -> Vec<(usize, usize)> {
    let mut open: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    let (mut in_str, mut esc) = (false, false);
    for (i, &b) in text.as_bytes().iter().enumerate() {
        if open.is_empty() {
            // Outside every brace only a `{` matters.
            if b == b'{' {
                open.push(i);
            }
            continue;
        }
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => open.push(i),
            b'}' => {
                if let Some(start) = open.pop() {
                    out.push((start, i + 1));
                }
            }
            _ => {}
        }
    }
    out.sort_unstable();
    out
}

/// The blocks worth trying: all of them, or the `MAX_BLOCKS` largest in order of start.
fn candidate_blocks(mut blocks: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if blocks.len() > MAX_BLOCKS {
        blocks.sort_by_key(|&(s, e)| std::cmp::Reverse(e - s));
        blocks.truncate(MAX_BLOCKS);
        blocks.sort_unstable();
    }
    blocks
}

// ---------------------------------------------------------------- plain-English walk

const MAX_DEPTH: usize = 12;
/// Rough size, in characters, one condition's sentence may reach before deeper
/// references are written as the node's label.
const TEXT_BUDGET: usize = 600;
/// Longest label written in place of an expanded node.
const MAX_LABEL: usize = 40;

/// One plain-English line per entry condition.
pub fn describe(p: &Preset) -> Vec<String> {
    let nodes: HashMap<&str, &Node> = p.graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    p.conditions
        .iter()
        .map(|id| {
            let w = Walk {
                nodes: &nodes,
                spent: Cell::new(0),
                kids: Cell::new(0),
            };
            cap(&w.cond(id, 0))
        })
        .collect()
}

/// Walks one condition. `spent` counts the characters this walk has written so far, and
/// `kids` the length of the child texts the node being built has already received.
struct Walk<'a> {
    nodes: &'a HashMap<&'a str, &'a Node>,
    spent: Cell<usize>,
    kids: Cell<usize>,
}

/// The node's label, or its id, cut to a short length.
fn short_label(n: &Node) -> String {
    let label = if n.label.is_empty() { &n.id } else { &n.label };
    label.chars().take(MAX_LABEL).collect()
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// A number without trailing zeros: 45, 0.5, 2.25.
fn num(v: f64) -> String {
    if !v.is_finite() {
        return "?".into();
    }
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

fn candles(n: usize) -> String {
    if n == 1 {
        "1 candle".into()
    } else {
        format!("{n} candles")
    }
}

fn last_candles(n: usize) -> String {
    if n == 1 {
        "the last candle".into()
    } else {
        format!("the last {n} candles")
    }
}

impl Walk<'_> {
    /// Text for a node read as a yes/no condition.
    fn cond(&self, id: &str, depth: usize) -> String {
        let (text, is_bool) = self.raw(id, depth);
        if is_bool {
            text
        } else {
            format!("{text} is above 0.5")
        }
    }

    /// Text for a node read as a number.
    fn value(&self, id: &str, depth: usize) -> String {
        let (text, is_bool) = self.raw(id, depth);
        if is_bool { format!("({text})") } else { text }
    }

    fn input(&self, n: &Node, k: usize, depth: usize, as_cond: bool) -> String {
        match n.inputs.get(k) {
            None => "(missing input)".into(),
            Some(id) if as_cond => self.cond(id, depth + 1),
            Some(id) => self.value(id, depth + 1),
        }
    }

    /// The conditions an `and`-style node reads, each in parentheses, joined by `sep`.
    fn group(&self, n: &Node, depth: usize, sep: &str) -> String {
        if n.inputs.is_empty() {
            return "(missing input)".into();
        }
        let mut parts = Vec::new();
        for k in 0..n.inputs.len() {
            if k > 0 && self.spent.get() > TEXT_BUDGET {
                parts.push("...".to_string());
                break;
            }
            parts.push(format!("({})", self.input(n, k, depth, true)));
        }
        parts.join(sep)
    }

    /// The node's natural text and whether it is a yes/no node. Counts what it writes
    /// against the text budget; once the budget is spent a node is written as its label.
    fn raw(&self, id: &str, depth: usize) -> (String, bool) {
        let outer_kids = self.kids.replace(0);
        let out = match self.nodes.get(id) {
            Some(n) if depth > MAX_DEPTH || self.spent.get() > TEXT_BUDGET => {
                (short_label(n), false)
            }
            Some(n) => self.expand(n, depth),
            None => (format!("(missing node {id})"), false),
        };
        let own = out.0.len().saturating_sub(self.kids.get());
        self.spent.set(self.spent.get() + own);
        self.kids.set(outer_kids + out.0.len());
        out
    }

    fn expand(&self, n: &Node, depth: usize) -> (String, bool) {
        let v = |k: usize| self.input(n, k, depth, false);
        let c = |k: usize| self.input(n, k, depth, true);
        let field_of_input = |k: usize| -> Option<String> {
            let inp = self.nodes.get(n.inputs.get(k)?.as_str())?;
            match &inp.op {
                Op::Field { field } => Some(field_name(*field).to_string()),
                _ => None,
            }
        };
        let extreme = |word: &str, len: usize| match field_of_input(0) {
            Some(f) => format!("the {word} {f} of {}", last_candles(len)),
            None => format!("the {word} value of {} over {}", v(0), last_candles(len)),
        };
        let cmp = |verb: &str| (format!("{} {verb} {}", v(0), v(1)), true);
        let of = |name: &str| (format!("{name} of {}", v(0)), false);
        match &n.op {
            Op::Field { field } => (field_name(*field).into(), false),
            Op::Const { value } => (num(*value), false),
            Op::Atr { len } => (format!("ATR {len}"), false),
            Op::Vwap { len } => (format!("VWAP {len}"), false),
            Op::Avwap { anchor } => (
                format!(
                    "the VWAP anchored at the start of the UTC {}",
                    crate::nodes::anchor_name(*anchor)
                ),
                false,
            ),
            Op::Cvd { len } => (
                format!("taker volume delta of {}", last_candles(*len)),
                false,
            ),
            Op::LiqImbalance { len } => (
                format!("liquidation imbalance of {}", last_candles(*len)),
                false,
            ),
            Op::BuyRatio { len } => (
                format!("the taker buy ratio of {}", last_candles(*len)),
                false,
            ),
            Op::VpPoc { lookback } => (
                format!("the volume point of control of {}", last_candles(*lookback)),
                false,
            ),
            Op::VpVah { lookback } => (
                format!("the value area high of {}", last_candles(*lookback)),
                false,
            ),
            Op::VpVal { lookback } => (
                format!("the value area low of {}", last_candles(*lookback)),
                false,
            ),
            Op::SwingFib { lookback, level } => (
                format!(
                    "the {} Fibonacci level of the swing over {}",
                    num(*level),
                    last_candles(*lookback)
                ),
                false,
            ),
            Op::Sma { len } => of(&format!("SMA {len}")),
            Op::Ema { len } => of(&format!("EMA {len}")),
            Op::Rsi { len } => of(&format!("RSI {len}")),
            Op::BollUpper { len, k } => of(&format!(
                "upper Bollinger band ({len} candles, {} standard deviations)",
                num(*k)
            )),
            Op::BollLower { len, k } => of(&format!(
                "lower Bollinger band ({len} candles, {} standard deviations)",
                num(*k)
            )),
            Op::VolRatio { fast, slow } => of(&format!("volatility ratio {fast}/{slow}")),
            Op::Delay { bars } => {
                let Some(first) = n.inputs.first() else {
                    return ("(missing input)".into(), false);
                };
                let (inner, is_bool) = self.raw(first, depth + 1);
                match (*bars, is_bool) {
                    (0, _) => (inner, is_bool),
                    (b, true) => (format!("({inner}) was true {} ago", candles(b)), true),
                    (b, false) => (format!("{inner}, {} ago", candles(b)), false),
                }
            }
            Op::Not => (format!("it is false that {}", c(0)), true),
            Op::Gt => cmp("is above"),
            Op::Lt => cmp("is below"),
            Op::Within { pct } => (
                format!("{} is within {}% of {}", v(0), num(pct * 100.0), v(1)),
                true,
            ),
            Op::CrossAbove => cmp("crosses above"),
            Op::CrossBelow => cmp("crosses below"),
            Op::Between => (format!("{} is between {} and {}", v(0), v(1), v(2)), true),
            Op::And => (self.group(n, depth, " and "), true),
            Op::Or => (self.group(n, depth, " or "), true),
            Op::Xor => (
                format!("exactly one of: {}", self.group(n, depth, ", ")),
                true,
            ),
            Op::Nand => (format!("not all of: {}", self.group(n, depth, ", ")), true),
            Op::Nor => (format!("none of: {}", self.group(n, depth, ", ")), true),
            Op::AtLeast { k } => (
                format!("at least {k} of: {}", self.group(n, depth, ", ")),
                true,
            ),
            Op::Streak { bars } => (
                format!("({}) was true for {} in a row", c(0), candles(*bars)),
                true,
            ),
            Op::Recent { bars } => (
                format!("({}) was true within {}", c(0), last_candles(*bars)),
                true,
            ),
            Op::Rises => (format!("({}) just turned true", c(0)), true),
            Op::Highest { len } => (extreme("highest", *len), false),
            Op::Lowest { len } => (extreme("lowest", *len), false),
            Op::Change { bars } => (
                format!("the percent change of {} over {}", v(0), candles(*bars)),
                false,
            ),
            Op::Add => (format!("({} + {})", v(0), v(1)), false),
            Op::Sub => (format!("({} - {})", v(0), v(1)), false),
            Op::Mul => (format!("({} x {})", v(0), v(1)), false),
            Op::Div => (format!("({} / {})", v(0), v(1)), false),
        }
    }
}

fn field_name(f: kronos_core::Field) -> &'static str {
    use kronos_core::Field::*;
    match f {
        Open => "open",
        High => "high",
        Low => "low",
        Close => "close",
        Volume => "volume",
    }
}

// ---------------------------------------------------------------- the AI prompt

/// Everything the prompt reads. Optional parts are left out when absent.
pub struct PromptInput<'a> {
    pub preset: &'a Preset,
    pub coin: &'a str,
    pub interval: &'a str,
    pub candles: usize,
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
    pub cfg: &'a Config,
    pub report: Option<&'a Report>,
    pub stats: Option<&'a Stats>,
    pub split: Option<&'a Split>,
    pub stress: &'a [Stress],
    pub mc: Option<&'a McResult>,
}

/// (year, month, day) from days since 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn ymd(t_ms: i64) -> String {
    let (y, m, d) = civil(t_ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}-{d:02}")
}

fn money(v: f64) -> String {
    if !v.is_finite() {
        return "n/a".into();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let a = v.abs();
    if a < 100.0 {
        return format!("{sign}${a:.2}");
    }
    let digits = format!("{a:.0}");
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{sign}${out}")
}

fn pc(frac: f64) -> String {
    if frac.is_finite() {
        format!("{:.1}%", frac * 100.0)
    } else {
        "n/a".into()
    }
}

fn spc(frac: f64) -> String {
    if frac.is_finite() {
        format!("{:+.1}%", frac * 100.0)
    } else {
        "n/a".into()
    }
}

fn pf(v: Option<f64>) -> String {
    v.map_or("none (no losing trades)".into(), |x| format!("{x:.2}"))
}

fn side_word(s: Side) -> &'static str {
    match s {
        Side::Long => "Long",
        Side::Short => "Short",
    }
}

/// The full prompt: strategy, backtest, how strategies are written, JSON, the ask.
pub fn ai_prompt(i: &PromptInput) -> String {
    let mut s = String::new();
    s.push_str(
        "KRONOS is a desktop terminal where a trading strategy is a graph of nodes that is \
         backtested on exchange candles. I am asking you to help me with the one strategy below.\n\n",
    );
    section_strategy(&mut s, i);
    section_backtest(&mut s, i);
    section_format(&mut s);
    let _ = write!(
        s,
        "## The strategy as JSON\n\n```json\n{}\n```\n\n",
        strategy_text(i.preset)
    );
    s.push_str(ASK);
    s
}

fn section_strategy(s: &mut String, i: &PromptInput) {
    let p = i.preset;
    let _ = writeln!(s, "## The strategy\n");
    let _ = writeln!(s, "- Name: {}", p.name);
    let _ = writeln!(s, "- Market: {} on the {} candle", p.coin, p.interval);
    let _ = writeln!(s, "- Side: {} only", side_word(p.side));
    let lines = describe(p);
    let _ = writeln!(s, "- Entry conditions ({}):", lines.len());
    for (k, l) in lines.iter().enumerate() {
        let _ = writeln!(s, "  {}. {l}", k + 1);
    }
    let _ = writeln!(
        s,
        "- Entries fire on a closed candle when {} true, and the order fills at the next candle's open.",
        if lines.len() == 1 {
            "the condition is"
        } else {
            "all conditions are"
        }
    );
    let e = &p.exit;
    let _ = writeln!(
        s,
        "- Exit: stop at {} x ATR({}) from the fill price, target at {} x ATR({}), and close at the candle close after {} in the trade.",
        num(e.stop_atr),
        e.atr_len,
        num(e.target_atr),
        e.atr_len,
        candles(e.max_bars)
    );
    let r = &p.risk;
    let _ = writeln!(
        s,
        "- Risk: {}% of equity lost if the stop is hit, max leverage {}x, position value capped at {} USD, \
         no new entries for the rest of the UTC day after a {}% daily loss, {} wait after a trade closes.\n",
        num(r.risk_per_trade * 100.0),
        num(r.max_leverage),
        money(r.max_notional_usd).trim_start_matches('$'),
        num(r.daily_loss_stop * 100.0),
        candles(r.cooldown_bars)
    );
}

fn section_backtest(s: &mut String, i: &PromptInput) {
    let _ = writeln!(s, "## Backtest on the loaded candles\n");
    let Some(rep) = i.report else {
        s.push_str(
            "No backtest has run on these candles yet, so there are no results to report.\n\n",
        );
        return;
    };
    let range = match (i.first_ms, i.last_ms) {
        (Some(a), Some(b)) => format!(", from {} to {} (UTC dates)", ymd(a), ymd(b)),
        _ => String::new(),
    };
    let _ = writeln!(
        s,
        "- Data: {} candles of {} {}{range}",
        i.candles, i.coin, i.interval
    );
    let c = i.cfg;
    let _ = writeln!(
        s,
        "- Cost model: taker fee {}% per side, slippage {} bps per side, funding {}% per hour \
         while a position is open. If the stop and the target sit inside one candle, the stop counts first.",
        num(c.fees.taker * 100.0),
        num(c.slippage_bps),
        num(c.funding_per_hour * 100.0)
    );
    let m = &rep.metrics;
    if m.trades == 0 {
        s.push_str("- Result: the strategy made 0 trades on these candles.\n\n");
        return;
    }
    let _ = writeln!(
        s,
        "- Trades: {}, win rate {} (break-even win rate for this run: {})",
        m.trades,
        pc(m.win_rate),
        pc(m.breakeven_win_rate)
    );
    let _ = writeln!(
        s,
        "- Net P&L: {} on {} start equity ({})",
        money(m.net_pnl),
        money(c.start_equity),
        spc(m.net_pnl / c.start_equity)
    );
    let _ = writeln!(
        s,
        "- Profit factor: {}, average R per trade: {:+.2} R, max drawdown: {} of equity, average time in a trade: {:.1} candles",
        pf(m.profit_factor),
        m.expectancy_r,
        pc(m.max_drawdown),
        m.avg_bars_held
    );
    if let Some(st) = i.stats {
        let _ = writeln!(
            s,
            "- Longest run: {} wins in a row, {} losses in a row",
            st.max_win_streak, st.max_loss_streak
        );
    }
    if let Some(sp) = i.split {
        let cut = if i.candles > 0 {
            (sp.cut_idx as f64 / i.candles as f64 * 100.0).round() as u32
        } else {
            70
        };
        let _ = writeln!(
            s,
            "- Split by time, to check the edge holds on unseen candles:"
        );
        for (name, sl) in [
            (format!("first {cut}% of candles"), &sp.in_sample),
            (format!("last {}% of candles", 100 - cut), &sp.out_of_sample),
        ] {
            let _ = writeln!(
                s,
                "  - {name}: {} trades, win rate {}, net P&L {}, profit factor {}, average R {:+.2} R",
                sl.trades,
                pc(sl.win_rate),
                money(sl.net_pnl),
                pf(sl.profit_factor),
                sl.expectancy_r
            );
        }
    }
    for st in i.stress.iter().filter(|x| x.mult > 1.0) {
        let _ = writeln!(
            s,
            "- Fees and slippage at {}x: {} trades, net P&L {}, profit factor {}, max drawdown {}",
            num(st.mult),
            st.metrics.trades,
            money(st.metrics.net_pnl),
            pf(st.metrics.profit_factor),
            pc(st.metrics.max_drawdown)
        );
    }
    if let Some(mc) = i.mc {
        let bt_trades = i.report.map(|r| r.trades.len());
        let same = bt_trades == Some(mc.trades_per_path);
        let how = match mc.method {
            Method::Shuffle if same => "the same trades in random order".to_string(),
            Method::Shuffle => "the trades in random order".to_string(),
            Method::Bootstrap => "trades drawn at random with replacement".to_string(),
            // One trade per block is plain resampling.
            Method::Blocks if mc.block_len <= 1 => {
                "single trades drawn at random with replacement".to_string()
            }
            Method::Blocks => format!(
                "runs of {} consecutive trades drawn at random with replacement",
                mc.block_len
            ),
        };
        let size = match bt_trades {
            Some(m) if !same => format!("{} trades each, the backtest had {m}", mc.trades_per_path),
            _ => format!("{} trades each", mc.trades_per_path),
        };
        let _ = writeln!(
            s,
            "- Monte Carlo: {} paths of {size}, {how}. Final return: median {}, 5th percentile {}, \
             95th percentile {}. Chance of ending below start equity: {}. 95th percentile max drawdown: {}.",
            mc.sims,
            spc(mc.final_return.p50),
            spc(mc.final_return.p5),
            spc(mc.final_return.p95),
            pc(mc.prob_loss),
            pc(mc.max_drawdown.p95)
        );
    }
    s.push('\n');
}

const ASK: &str = "## What I want from you\n\n\
Review this strategy honestly. Tell me what it is betting on, where it could be curve-fit to these candles, \
and what its weak spot is. Suggest at most 3 specific changes.\n\n\
If you change anything, reply with the COMPLETE updated JSON in one json code block, so I can paste it back \
into KRONOS with Share, Import.\n\n\
A backtest is not a promise of future results. Do not invent performance numbers: only use the ones above, \
and say so when you cannot tell.\n";

// ---------------------------------------------------------------- tests

#[path = "share_table.rs"]
mod table;
#[cfg(test)]
use table::NODE_TABLE;
use table::section_format;

#[cfg(test)]
#[path = "share_tests.rs"]
mod tests;
