// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Node catalog for the builder: categories and their colors, the palette entries,
//! card titles and the parameter rows each card shows.

use eframe::egui::Color32;
use kronos_core::graph::{Field, Op};
use kronos_core::indicators::Anchor;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Signal,
    Data,
    Filter,
    Logic,
    Risk,
    Action,
}

impl Category {
    pub const PALETTE: [Category; 5] = [
        Category::Signal,
        Category::Data,
        Category::Filter,
        Category::Logic,
        Category::Risk,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Category::Signal => "SIGNAL",
            Category::Data => "DATA",
            Category::Filter => "FILTER",
            Category::Logic => "LOGIC",
            Category::Risk => "RISK",
            Category::Action => "ACTION",
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Category::Signal => Color32::from_rgb(0x4C, 0xAE, 0x74),
            Category::Data => Color32::from_rgb(0x3B, 0xA3, 0xA3),
            Category::Filter => Color32::from_rgb(0xDE, 0x8A, 0x32),
            Category::Logic => Color32::from_rgb(0x8A, 0x94, 0xA3),
            Category::Risk => Color32::from_rgb(0x8B, 0x74, 0xD3),
            Category::Action => Color32::from_rgb(0x6C, 0xBE, 0x5C),
        }
    }

    /// Card header fill: the category color laid thinly over the card.
    pub fn tint(self) -> Color32 {
        let c = self.color();
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 22)
    }

    pub fn edge(self) -> Color32 {
        let c = self.color();
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 90)
    }
}

pub fn category(op: &Op) -> Category {
    use Op::*;
    match op {
        Field { .. } | Const { .. } | Cvd { .. } | BuyRatio { .. } | LiqImbalance { .. } => {
            Category::Data
        }
        Atr { .. }
        | Vwap { .. }
        | Avwap { .. }
        | VpPoc { .. }
        | VpVah { .. }
        | VpVal { .. }
        | SwingFib { .. }
        | Sma { .. }
        | Ema { .. }
        | Rsi { .. }
        | BollUpper { .. }
        | BollLower { .. }
        | VolRatio { .. }
        | Highest { .. }
        | Lowest { .. }
        | Change { .. }
        | Add
        | Sub
        | Mul
        | Div => Category::Signal,
        Gt | Lt | Within { .. } | CrossAbove | CrossBelow | Between | Delay { .. } => {
            Category::Filter
        }
        Not
        | And
        | Or
        | Xor
        | Nand
        | Nor
        | AtLeast { .. }
        | Streak { .. }
        | Recent { .. }
        | Rises => Category::Logic,
    }
}

/// True when the node outputs true / false instead of a number.
pub fn is_bool(op: &Op) -> bool {
    matches!(
        op,
        Op::Not
            | Op::Gt
            | Op::Lt
            | Op::Within { .. }
            | Op::CrossAbove
            | Op::CrossBelow
            | Op::Between
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Nand
            | Op::Nor
            | Op::AtLeast { .. }
            | Op::Streak { .. }
            | Op::Recent { .. }
            | Op::Rises
    )
}

pub(crate) fn anchor_name(a: Anchor) -> &'static str {
    match a {
        Anchor::Day => "day",
        Anchor::Week => "week",
        Anchor::Month => "month",
    }
}

fn field_name(f: Field) -> &'static str {
    match f {
        Field::Open => "Open",
        Field::High => "High",
        Field::Low => "Low",
        Field::Close => "Close",
        Field::Volume => "Volume",
    }
}

pub fn next_field(f: Field) -> Field {
    match f {
        Field::Open => Field::High,
        Field::High => Field::Low,
        Field::Low => Field::Close,
        Field::Close => Field::Volume,
        Field::Volume => Field::Open,
    }
}

/// Title used when a node has no label of its own. Follows the parameters.
pub fn auto_title(op: &Op) -> String {
    use Op::*;
    match op {
        Field { field } => format!("{} feed", field_name(*field)),
        Const { value } => format!("Number {value}"),
        Atr { len } => format!("ATR {len}"),
        Vwap { len } => format!("VWAP {len}"),
        Avwap { anchor } => format!("VWAP {}", anchor_name(*anchor)),
        Cvd { len } => format!("Taker delta {len}"),
        LiqImbalance { len } => format!("Liquidations {len}"),
        BuyRatio { len } => format!("Buy ratio {len}"),
        VpPoc { lookback } => format!("POC {lookback}"),
        VpVah { lookback } => format!("Value area high {lookback}"),
        VpVal { lookback } => format!("Value area low {lookback}"),
        SwingFib { level, .. } => format!("Swing {level}"),
        Sma { len } => format!("SMA {len}"),
        Ema { len } => format!("EMA {len}"),
        Rsi { len } => format!("RSI {len}"),
        BollUpper { len, k } => format!("BB {len}, {k} upper"),
        BollLower { len, k } => format!("BB {len}, {k} lower"),
        VolRatio { fast, slow } => format!("Volatility {fast}/{slow}"),
        Delay { bars } => format!("Delay {bars}"),
        Not => "Not".into(),
        Gt => "Above".into(),
        Lt => "Below".into(),
        Within { .. } => "Near".into(),
        CrossAbove => "Crosses above".into(),
        CrossBelow => "Crosses below".into(),
        And => "And".into(),
        Or => "Or".into(),
        Xor => "Xor".into(),
        Nand => "Nand".into(),
        Nor => "Nor".into(),
        AtLeast { k } => format!("At least {k}"),
        Streak { bars } => format!("{bars} in a row"),
        Recent { bars } => format!("Within last {bars}"),
        Rises => "Turns true".into(),
        Between => "Between".into(),
        Highest { len } => format!("Highest {len}"),
        Lowest { len } => format!("Lowest {len}"),
        Change { bars } => format!("Change {bars}"),
        Add => "A + B".into(),
        Sub => "A - B".into(),
        Mul => "A x B".into(),
        Div => "A / B".into(),
    }
}

/// An editable number on a card. `get` and `set` work in display units.
pub struct Param {
    pub label: &'static str,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub speed: f64,
    pub decimals: usize,
}

const fn p(
    label: &'static str,
    value: f64,
    min: f64,
    max: f64,
    speed: f64,
    decimals: usize,
) -> Param {
    Param {
        label,
        value,
        min,
        max,
        speed,
        decimals,
    }
}

/// Editable parameters, in display units (percent shown as percent).
pub fn params(op: &Op) -> Vec<Param> {
    use Op::*;
    let len = |l: usize| p("Length", l as f64, 1.0, 2_000.0, 0.2, 0);
    match op {
        Const { value } => vec![p("Value", *value, -1e9, 1e9, 0.1, 2)],
        Atr { len: l }
        | Vwap { len: l }
        | Cvd { len: l }
        | LiqImbalance { len: l }
        | BuyRatio { len: l }
        | Sma { len: l }
        | Ema { len: l }
        | Rsi { len: l }
        | Highest { len: l }
        | Lowest { len: l } => vec![len(*l)],
        Streak { bars } | Recent { bars } | Change { bars } => {
            vec![p("Bars", *bars as f64, 1.0, 1_000.0, 0.1, 0)]
        }
        AtLeast { k } => vec![p("At least", *k as f64, 1.0, 20.0, 0.05, 0)],
        VpPoc { lookback } | VpVah { lookback } | VpVal { lookback } => {
            vec![p("Lookback", *lookback as f64, 2.0, 2_000.0, 0.2, 0)]
        }
        SwingFib { lookback, level } => vec![
            p("Lookback", *lookback as f64, 2.0, 2_000.0, 0.2, 0),
            p("Level", *level, -1.0, 3.0, 0.005, 3),
        ],
        BollUpper { len: l, k } | BollLower { len: l, k } => {
            vec![len(*l), p("Std dev", *k, 0.1, 6.0, 0.05, 2)]
        }
        VolRatio { fast, slow } => vec![
            p("Fast", *fast as f64, 1.0, 1_000.0, 0.2, 0),
            p("Slow", *slow as f64, 2.0, 5_000.0, 0.5, 0),
        ],
        Delay { bars } => vec![p("Bars", *bars as f64, 0.0, 1_000.0, 0.1, 0)],
        Within { pct } => vec![p("Tolerance %", pct * 100.0, 0.0, 50.0, 0.01, 2)],
        Field { .. }
        | Avwap { .. }
        | Not
        | Gt
        | Lt
        | CrossAbove
        | CrossBelow
        | And
        | Or
        | Xor
        | Nand
        | Nor
        | Rises
        | Between
        | Add
        | Sub
        | Mul
        | Div => Vec::new(),
    }
}

/// Writes display-unit values back into the op, in the order `params` returned them.
pub fn apply(op: &mut Op, values: &[f64]) {
    use Op::*;
    let u = |k: usize| values.get(k).map_or(1, |v| v.round().max(0.0) as usize);
    let f = |k: usize| values.get(k).copied().unwrap_or(0.0);
    match op {
        Const { value } => *value = f(0),
        Atr { len }
        | Vwap { len }
        | Cvd { len }
        | LiqImbalance { len }
        | BuyRatio { len }
        | Sma { len }
        | Ema { len }
        | Rsi { len }
        | Highest { len }
        | Lowest { len } => *len = u(0).max(1),
        Streak { bars } | Recent { bars } | Change { bars } => *bars = u(0).max(1),
        AtLeast { k } => *k = u(0).max(1),
        VpPoc { lookback } | VpVah { lookback } | VpVal { lookback } => *lookback = u(0).max(2),
        SwingFib { lookback, level } => {
            *lookback = u(0);
            *level = f(1);
        }
        BollUpper { len, k } | BollLower { len, k } => {
            *len = u(0);
            *k = f(1);
        }
        VolRatio { fast, slow } => {
            *fast = u(0);
            *slow = u(1);
        }
        Delay { bars } => *bars = u(0),
        Within { pct } => *pct = f(0) / 100.0,
        _ => {}
    }
}

/// Fixed text rows (label, value) shown above the editable ones. `flow` is
/// where the order flow cards read their split from.
pub fn info_rows(op: &Op, flow: crate::flow_history::FlowFrom) -> Vec<(&'static str, String)> {
    use Op::*;
    match op {
        Field { field } => vec![("Source", field_name(*field).to_string())],
        Gt => vec![("Operator", ">".into())],
        Lt => vec![("Operator", "<".into())],
        CrossAbove => vec![("Operator", "crosses up".into())],
        CrossBelow => vec![("Operator", "crosses down".into())],
        Within { .. } => vec![("Operator", "|a - b| / b".into())],
        Not => vec![("Operator", "flip".into())],
        And => vec![("Needs", "all inputs".into())],
        Or => vec![("Needs", "any input".into())],
        Xor => vec![("Needs", "exactly one input".into())],
        Nand => vec![("Needs", "not all inputs".into())],
        Nor => vec![("Needs", "no input".into())],
        Rises => vec![("Fires", "on the turn".into())],
        Between => vec![("Operator", "between B and C".into())],
        Add => vec![("Operator", "+".into())],
        Sub => vec![("Operator", "-".into())],
        Mul => vec![("Operator", "x".into())],
        Div => vec![("Operator", "/".into())],
        Change { .. } => vec![("Unit", "percent".into())],
        Avwap { anchor } => vec![("Anchor", anchor_name(*anchor).into())],
        Cvd { .. } | BuyRatio { .. } => vec![("Feed", flow.feed().into())],
        LiqImbalance { .. } => vec![("Feed", "not wired".into())],
        VpPoc { .. } | VpVah { .. } | VpVal { .. } => vec![("Unit", "price".into())],
        _ => Vec::new(),
    }
}

pub enum Badge {
    Live,
    NoFeed,
}

pub struct Entry {
    pub name: &'static str,
    pub help: &'static str,
    pub category: Category,
    pub badge: Option<Badge>,
    /// None for the fixed chain cards that every strategy already has.
    pub make: Option<fn() -> Op>,
}

const fn e(
    name: &'static str,
    help: &'static str,
    category: Category,
    badge: Option<Badge>,
    make: Option<fn() -> Op>,
) -> Entry {
    Entry {
        name,
        help,
        category,
        badge,
        make,
    }
}

pub fn palette() -> Vec<Entry> {
    use Category::*;
    vec![
        e(
            "RSI",
            "Relative strength, 0 to 100. Wilder smoothing.",
            Signal,
            None,
            Some(|| Op::Rsi { len: 14 }),
        ),
        e(
            "EMA",
            "Exponential moving average of its input.",
            Signal,
            None,
            Some(|| Op::Ema { len: 21 }),
        ),
        e(
            "SMA",
            "Simple moving average of its input.",
            Signal,
            None,
            Some(|| Op::Sma { len: 50 }),
        ),
        e(
            "Highest",
            "Highest value of its input over the last N candles, this one included. Add Delay 1 to test a breakout.",
            Signal,
            None,
            Some(|| Op::Highest { len: 20 }),
        ),
        e(
            "Lowest",
            "Lowest value of its input over the last N candles, this one included. Add Delay 1 to test a breakdown.",
            Signal,
            None,
            Some(|| Op::Lowest { len: 20 }),
        ),
        e(
            "Change %",
            "Percent change against N candles ago. 1.5 means +1.5%.",
            Signal,
            None,
            Some(|| Op::Change { bars: 10 }),
        ),
        e("A + B", "Adds two inputs.", Signal, None, Some(|| Op::Add)),
        e(
            "A - B",
            "Subtracts B from A, e.g. a spread or a range.",
            Signal,
            None,
            Some(|| Op::Sub),
        ),
        e(
            "A x B",
            "Multiplies two inputs.",
            Signal,
            None,
            Some(|| Op::Mul),
        ),
        e(
            "A / B",
            "Divides A by B. No value where B is zero.",
            Signal,
            None,
            Some(|| Op::Div),
        ),
        e(
            "Bollinger upper",
            "Moving average plus k standard deviations.",
            Signal,
            None,
            Some(|| Op::BollUpper { len: 20, k: 2.0 }),
        ),
        e(
            "Bollinger lower",
            "Moving average minus k standard deviations.",
            Signal,
            None,
            Some(|| Op::BollLower { len: 20, k: 2.0 }),
        ),
        e(
            "VWAP",
            "Rolling volume-weighted price over N bars.",
            Signal,
            None,
            Some(|| Op::Vwap { len: 60 }),
        ),
        e(
            "Anchored VWAP, day",
            "Volume-weighted average price since the start of the UTC day. Empty until the first full day in the loaded candles begins.",
            Signal,
            None,
            Some(|| Op::Avwap {
                anchor: Anchor::Day,
            }),
        ),
        e(
            "Anchored VWAP, week",
            "Volume-weighted average price since the start of the UTC week (Monday). Empty until the first full week in the loaded candles begins.",
            Signal,
            None,
            Some(|| Op::Avwap {
                anchor: Anchor::Week,
            }),
        ),
        e(
            "Anchored VWAP, month",
            "Volume-weighted average price since the start of the UTC month. Empty until the first full month in the loaded candles begins.",
            Signal,
            None,
            Some(|| Op::Avwap {
                anchor: Anchor::Month,
            }),
        ),
        e(
            "ATR",
            "Average true range, Wilder smoothing.",
            Signal,
            None,
            Some(|| Op::Atr { len: 14 }),
        ),
        e(
            "Volatility ratio",
            "How much its input moves over the fast window against the slow one. Above 1 = moving more than usual.",
            Signal,
            None,
            Some(|| Op::VolRatio {
                fast: 10,
                slow: 120,
            }),
        ),
        e(
            "Volume POC",
            "The middle of the price bin with the most volume over the last N candles. Each candle's volume is spread evenly over its low to high range, in 48 price bins.",
            Signal,
            None,
            Some(|| Op::VpPoc { lookback: 100 }),
        ),
        e(
            "Value area high",
            "Top edge of the price bins holding 70% of the volume over the last N candles. Volume is spread evenly over each candle's range, in 48 bins.",
            Signal,
            None,
            Some(|| Op::VpVah { lookback: 100 }),
        ),
        e(
            "Value area low",
            "Bottom edge of the price bins holding 70% of the volume over the last N candles. Volume is spread evenly over each candle's range, in 48 bins.",
            Signal,
            None,
            Some(|| Op::VpVal { lookback: 100 }),
        ),
        e(
            "Swing fib",
            "Fib level of the last N bars' high-low range.",
            Signal,
            None,
            Some(|| Op::SwingFib {
                lookback: 30,
                level: 0.618,
            }),
        ),
        e(
            "Price feed",
            "Closed-candle close from Hyperliquid.",
            Data,
            Some(Badge::Live),
            Some(|| Op::Field {
                field: Field::Close,
            }),
        ),
        e(
            "Volume feed",
            "Closed-candle volume from Hyperliquid.",
            Data,
            Some(Badge::Live),
            Some(|| Op::Field {
                field: Field::Volume,
            }),
        ),
        e(
            "Number",
            "A fixed value to compare against.",
            Data,
            None,
            Some(|| Op::Const { value: 50.0 }),
        ),
        e(
            "Taker delta",
            "Sum over N candles of taker buy volume minus taker sell volume. The default source is Binance futures, with full history. Bot settings can switch to this app's own recording.",
            Data,
            Some(Badge::Live),
            Some(|| Op::Cvd { len: 30 }),
        ),
        e(
            "Buy ratio",
            "Share of taker volume that was buying over N candles. 0.5 is balanced. The default source is Binance futures, with full history. Bot settings can switch to this app's own recording.",
            Data,
            Some(Badge::Live),
            Some(|| Op::BuyRatio { len: 30 }),
        ),
        e(
            "Liquidations",
            "Over N candles: short liquidations minus long liquidations, divided by their total, from -1 to 1. Positive means shorts are being forced out. Needs a liquidation stream.",
            Data,
            Some(Badge::NoFeed),
            Some(|| Op::LiqImbalance { len: 30 }),
        ),
        e(
            "Above",
            "True when A is above B.",
            Filter,
            None,
            Some(|| Op::Gt),
        ),
        e(
            "Below",
            "True when A is below B.",
            Filter,
            None,
            Some(|| Op::Lt),
        ),
        e(
            "Near",
            "True when A is within a percent of B.",
            Filter,
            None,
            Some(|| Op::Within { pct: 0.002 }),
        ),
        e(
            "Crosses above",
            "True on the bar A moves from below B to above it.",
            Filter,
            None,
            Some(|| Op::CrossAbove),
        ),
        e(
            "Crosses below",
            "True on the bar A moves from above B to below it.",
            Filter,
            None,
            Some(|| Op::CrossBelow),
        ),
        e(
            "Between",
            "True when A sits between B and C, edges included. B and C can be in either order.",
            Filter,
            None,
            Some(|| Op::Between),
        ),
        e(
            "Delay",
            "Its input, N bars ago.",
            Filter,
            None,
            Some(|| Op::Delay { bars: 1 }),
        ),
        e(
            "AND",
            "True when every input is true.",
            Logic,
            None,
            Some(|| Op::And),
        ),
        e(
            "OR",
            "True when any input is true.",
            Logic,
            None,
            Some(|| Op::Or),
        ),
        e(
            "NOT",
            "Flips true and false.",
            Logic,
            None,
            Some(|| Op::Not),
        ),
        e(
            "XOR",
            "True when exactly one input is true.",
            Logic,
            None,
            Some(|| Op::Xor),
        ),
        e(
            "NAND",
            "True unless every input is true.",
            Logic,
            None,
            Some(|| Op::Nand),
        ),
        e(
            "NOR",
            "True when no input is true.",
            Logic,
            None,
            Some(|| Op::Nor),
        ),
        e(
            "At least K",
            "True when at least K of its inputs are true, e.g. 2 of 3 conditions.",
            Logic,
            None,
            Some(|| Op::AtLeast { k: 2 }),
        ),
        e(
            "N in a row",
            "True once its input has been true for N candles in a row.",
            Logic,
            None,
            Some(|| Op::Streak { bars: 3 }),
        ),
        e(
            "Within last N",
            "True if its input was true on any of the last N candles.",
            Logic,
            None,
            Some(|| Op::Recent { bars: 5 }),
        ),
        e(
            "Turns true",
            "True only on the candle its input flips from false to true.",
            Logic,
            None,
            Some(|| Op::Rises),
        ),
        e(
            "Position size",
            "Risk per trade, leverage and notional caps. One per strategy, already on the canvas.",
            Risk,
            None,
            None,
        ),
        e(
            "Daily loss stop",
            "Stops new entries after this loss in a UTC day. Set on the Risk card.",
            Risk,
            None,
            None,
        ),
        e(
            "Cooldown",
            "Bars to wait after an exit. Set on the Risk card.",
            Risk,
            None,
            None,
        ),
    ]
}

/// The palette's help line for whatever kind of node `op` is.
pub fn help(op: &Op) -> &'static str {
    let kind = std::mem::discriminant(op);
    let entries = palette();
    let exact = entries.iter().find(|e| e.make.is_some_and(|m| m() == *op));
    let same_kind = || {
        entries
            .iter()
            .find(|e| e.make.is_some_and(|m| std::mem::discriminant(&m()) == kind))
    };
    exact.or_else(same_kind).map_or("", |e| e.help)
}

#[cfg(test)]
#[path = "nodes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "nodes_flow_tests.rs"]
mod flow_tests;
