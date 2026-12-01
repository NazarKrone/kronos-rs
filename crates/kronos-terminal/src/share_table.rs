// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The node table and the format section of the AI prompt: one row per `Op`
//! variant, so the reader knows every node a strategy can use.

use std::fmt::Write as _;

/// (op name, parameters, inputs, meaning). One row per `Op` variant.
pub(super) const NODE_TABLE: &[(&str, &str, &str, &str)] = &[
    (
        "field",
        "field: open, high, low, close or volume",
        "0",
        "A raw candle value.",
    ),
    ("const", "value", "0", "A fixed number."),
    (
        "atr",
        "len",
        "0",
        "Average true range over len candles, in price units.",
    ),
    (
        "vwap",
        "len",
        "0",
        "Volume weighted average price over len candles.",
    ),
    (
        "avwap",
        "anchor: day, week or month",
        "0",
        "Volume weighted average price since the start of the UTC day, week (Monday) or month. Empty until the first full period in the loaded candles begins.",
    ),
    (
        "cvd",
        "len",
        "0",
        "Sum over len candles of taker buy volume minus taker sell volume. By default from Binance futures, with full history; with Recorded here, only candles recorded while the app was open.",
    ),
    (
        "liq_imbalance",
        "len",
        "0",
        "Over len candles: (short liquidations - long liquidations) / their total, -1 to 1. Positive means shorts are being forced out. No data feed, never has a value.",
    ),
    (
        "buy_ratio",
        "len",
        "0",
        "Taker buy volume / (buy + sell volume) over len candles, 0 to 1. 0.5 is balanced. By default from Binance futures, with full history; with Recorded here, only candles recorded while the app was open.",
    ),
    (
        "vp_poc",
        "lookback (2 to 2000)",
        "0",
        "Point of control: the middle of the fullest of 48 price bins over the last lookback candles. Each candle's volume is spread evenly over its low to high range, so it is not an exact traded price.",
    ),
    (
        "vp_vah",
        "lookback (2 to 2000)",
        "0",
        "Value area high: top edge of the price bins holding 70% of the volume over the last lookback candles (48 bins, volume spread evenly over each candle's range).",
    ),
    (
        "vp_val",
        "lookback (2 to 2000)",
        "0",
        "Value area low: bottom edge of the price bins holding 70% of the volume over the last lookback candles (48 bins, volume spread evenly over each candle's range).",
    ),
    (
        "swing_fib",
        "lookback, level",
        "0",
        "Fibonacci price inside the swing range of the last lookback candles. Level 0 is the swing high, 1 the swing low.",
    ),
    ("sma", "len", "1", "Simple moving average of the input."),
    (
        "ema",
        "len",
        "1",
        "Exponential moving average of the input.",
    ),
    (
        "rsi",
        "len",
        "1",
        "Relative strength index of the input, 0 to 100.",
    ),
    (
        "boll_upper",
        "len, k",
        "1",
        "Moving average plus k standard deviations.",
    ),
    (
        "boll_lower",
        "len, k",
        "1",
        "Moving average minus k standard deviations.",
    ),
    (
        "vol_ratio",
        "fast, slow",
        "1",
        "Volatility over fast candles divided by volatility over slow candles. Above 1 means more movement than usual. slow must exceed fast.",
    ),
    (
        "delay",
        "bars",
        "1",
        "The input as it was bars candles ago.",
    ),
    ("not", "none", "1", "True when the input is false."),
    ("gt", "none", "2 (a, b)", "True when a is above b."),
    ("lt", "none", "2 (a, b)", "True when a is below b."),
    (
        "within",
        "pct (0.03 means 3%)",
        "2 (a, b)",
        "True when a is within pct of b.",
    ),
    (
        "cross_above",
        "none",
        "2 (a, b)",
        "True on the candle a moves from at or below b to above b.",
    ),
    (
        "cross_below",
        "none",
        "2 (a, b)",
        "True on the candle a moves from at or above b to below b.",
    ),
    (
        "between",
        "none",
        "3 (a, b, c)",
        "True when a sits between b and c.",
    ),
    ("and", "none", "2 or more", "True when every input is true."),
    (
        "or",
        "none",
        "2 or more",
        "True when at least one input is true.",
    ),
    (
        "xor",
        "none",
        "2 or more",
        "True when exactly one input is true.",
    ),
    (
        "nand",
        "none",
        "2 or more",
        "True unless every input is true.",
    ),
    ("nor", "none", "2 or more", "True when no input is true."),
    (
        "at_least",
        "k",
        "2 or more",
        "True when at least k inputs are true.",
    ),
    (
        "streak",
        "bars",
        "1",
        "True when the input has been true for bars candles in a row.",
    ),
    (
        "recent",
        "bars",
        "1",
        "True when the input was true at least once in the last bars candles.",
    ),
    (
        "rises",
        "none",
        "1",
        "True only on the candle the input turns true.",
    ),
    (
        "highest",
        "len",
        "1",
        "Highest value of the input over the last len candles, current candle included.",
    ),
    (
        "lowest",
        "len",
        "1",
        "Lowest value of the input over the last len candles, current candle included.",
    ),
    (
        "change",
        "bars",
        "1",
        "Percent change against bars candles ago (1.5 means +1.5%).",
    ),
    ("add", "none", "2 (a, b)", "a + b."),
    ("sub", "none", "2 (a, b)", "a - b."),
    ("mul", "none", "2 (a, b)", "a x b."),
    (
        "div",
        "none",
        "2 (a, b)",
        "a / b. No value where b is zero.",
    ),
];

pub(super) fn section_format(s: &mut String) {
    s.push_str(
        "## How KRONOS strategies are written\n\n\
A strategy is one JSON object. Keys: `format_tag` (a fixed number, never change it), `name`, `coin`, \
`interval`, `side` (\"long\" or \"short\"), `conditions` (node ids that must all be true on the same candle), \
`exit` (`atr_len`, `stop_atr`, `target_atr`, `max_bars`), `risk` (`risk_per_trade` and `daily_loss_stop` as \
fractions of equity, `max_leverage`, `max_notional_usd`, `cooldown_bars`) and `graph`.\n\n\
`graph.nodes` is a list. Each node has a unique `id`, an `op` with its parameters next to it, an `inputs` list of \
other node ids, an optional `label`, and `pos` (canvas position, any numbers). The graph must have no cycles. \
Before it has enough history a node has no value, and a comparison on no value counts as false.\n\n\
| op | parameters | inputs | meaning |\n|---|---|---|---|\n",
    );
    for (op, params, inputs, meaning) in NODE_TABLE.iter() {
        let _ = writeln!(s, "| {op} | {params} | {inputs} | {meaning} |");
    }
    s.push_str(
        "\nTraps:\n\
- Signals read closed candles only. A signal on one candle fills at the next candle's open.\n\
- `highest` and `lowest` include the current candle, so a breakout needs a `delay` of 1 after them. \
Without it, \"close above the highest high\" can never be true.\n\
- `liq_imbalance` has no data feed in the terminal, so it never has a value and any condition built on it never fires. `cvd` and `buy_ratio` read taker buy and sell volume from Binance futures by default, a bigger exchange than Hyperliquid, with full history. With the Recorded here setting they only have values for candles recorded while the app was open. A candle with no split has no value, and a condition on no value counts as false.\n\
- One side per strategy: long or short, never both.\n\
- Keep `format_tag` unchanged or the import refuses the file.\n\n",
    );
}
