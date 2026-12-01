// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Graph engine: nodes in, signals out.
//!
//! Every node sees bars up to and including its own index, never later.
//! A node is a pure function of its inputs plus the raw bars; there is no hidden state.
//! Data flows one way. Cycles are rejected at compile time with the offending node ids.
//! Each output is a `Vec<f64>` the same length as the bars; booleans are `1.0` / `0.0`.
//! Before a node has enough history it emits `NaN`; comparisons treat `NaN` as false.
//! Nodes are evaluated in topological order, once per run, so cost is linear in bars x nodes.
//! Presets are plain JSON, so they diff cleanly and can be reviewed like code.
//! Arity, parameters and references are all checked by [`Graph::compile`];
//! a preset that fails to compile never reaches the executor.
//! Re-running on a longer series never changes earlier outputs (see the `no_lookahead` test).

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::{Bar, CoreError, indicators as ind, indicators::Anchor};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Open,
    High,
    Low,
    Close,
    Volume,
}

/// One operation. Serialized with an `op` tag, e.g. `{"op":"rsi","len":14}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    // Sources: read bars, take no inputs.
    Field {
        field: Field,
    },
    Const {
        value: f64,
    },
    Atr {
        len: usize,
    },
    Vwap {
        len: usize,
    },
    /// VWAP since the start of the UTC day, week or month. Empty until the first full period in the loaded candles begins.
    Avwap {
        anchor: Anchor,
    },
    Cvd {
        len: usize,
    },
    LiqImbalance {
        len: usize,
    },
    /// Taker buy share over `len` candles, 0 to 1. Empty where candles carry no side data.
    BuyRatio {
        len: usize,
    },
    /// Middle of the fullest of 48 price bins over the last `lookback` candles. Each candle's
    /// volume is spread evenly over its low to high range, so this is a bin middle, not an exact price.
    VpPoc {
        lookback: usize,
    },
    /// Top edge of the price bins holding 70% of the volume over the last `lookback` candles
    /// (48 bins, volume spread evenly over each candle's range).
    VpVah {
        lookback: usize,
    },
    /// Bottom edge of the price bins holding 70% of the volume over the last `lookback` candles
    /// (48 bins, volume spread evenly over each candle's range).
    VpVal {
        lookback: usize,
    },
    SwingFib {
        lookback: usize,
        level: f64,
    },
    // Transforms: one input.
    Sma {
        len: usize,
    },
    Ema {
        len: usize,
    },
    Rsi {
        len: usize,
    },
    BollUpper {
        len: usize,
        k: f64,
    },
    BollLower {
        len: usize,
        k: f64,
    },
    VolRatio {
        fast: usize,
        slow: usize,
    },
    Delay {
        bars: usize,
    },
    Not,
    // Comparisons: two inputs (a, b).
    Gt,
    Lt,
    /// True when |a - b| / |b| <= pct (pct as a fraction, 0.03 = 3%).
    Within {
        pct: f64,
    },
    CrossAbove,
    CrossBelow,
    /// True when a sits between b and c (inclusive, either order).
    Between,
    // Logic: two or more inputs.
    And,
    Or,
    /// True when exactly one input is true.
    Xor,
    /// True unless every input is true.
    Nand,
    /// True when no input is true.
    Nor,
    /// True when at least `k` inputs are true.
    AtLeast {
        k: usize,
    },
    // Logic over time: one input.
    /// True when the input has been true for `bars` bars in a row.
    Streak {
        bars: usize,
    },
    /// True when the input was true at least once in the last `bars` bars.
    Recent {
        bars: usize,
    },
    /// True only on the bar the input turns true.
    Rises,
    // Math.
    /// Highest value of the input over `len` bars.
    Highest {
        len: usize,
    },
    /// Lowest value of the input over `len` bars.
    Lowest {
        len: usize,
    },
    /// Percent change against `bars` bars ago (1.5 = +1.5%). A negative base is measured
    /// against its absolute value; a zero base gives no value.
    Change {
        bars: usize,
    },
    Add,
    Sub,
    Mul,
    /// a / b; division by zero gives no value.
    Div,
}

/// Largest accepted length-like parameter (len, bars, lookback, fast, slow).
pub const MAX_LEN: usize = 10_000;
/// Largest accepted `lookback` of a volume profile node.
pub const MAX_PROFILE_LOOKBACK: usize = 2_000;
/// Largest accepted `k` for an `at_least` node.
pub const MAX_AT_LEAST: usize = 64;

impl Op {
    /// (min, max) number of inputs.
    pub fn arity(&self) -> (usize, usize) {
        use Op::*;
        match self {
            Field { .. }
            | Const { .. }
            | Atr { .. }
            | Vwap { .. }
            | Avwap { .. }
            | Cvd { .. }
            | LiqImbalance { .. }
            | BuyRatio { .. }
            | VpPoc { .. }
            | VpVah { .. }
            | VpVal { .. }
            | SwingFib { .. } => (0, 0),
            Sma { .. }
            | Ema { .. }
            | Rsi { .. }
            | BollUpper { .. }
            | BollLower { .. }
            | VolRatio { .. }
            | Delay { .. }
            | Not
            | Streak { .. }
            | Recent { .. }
            | Rises
            | Highest { .. }
            | Lowest { .. }
            | Change { .. } => (1, 1),
            Gt | Lt | Within { .. } | CrossAbove | CrossBelow | Add | Sub | Mul | Div => (2, 2),
            Between => (3, 3),
            And | Or | Xor | Nand | Nor | AtLeast { .. } => (2, usize::MAX),
        }
    }

    pub fn check_params(&self) -> Result<(), String> {
        use Op::*;
        let pos = |n: usize, name: &str| {
            if n == 0 {
                Err(format!("{name} must be at least 1"))
            } else if n > MAX_LEN {
                Err(format!("{name} must be at most {MAX_LEN}"))
            } else {
                Ok(())
            }
        };
        match self {
            Atr { len }
            | Vwap { len }
            | Cvd { len }
            | LiqImbalance { len }
            | BuyRatio { len }
            | Sma { len }
            | Ema { len }
            | Rsi { len }
            | Highest { len }
            | Lowest { len } => pos(*len, "len"),
            VpPoc { lookback } | VpVah { lookback } | VpVal { lookback } => {
                if (2..=MAX_PROFILE_LOOKBACK).contains(lookback) {
                    Ok(())
                } else {
                    Err(format!(
                        "lookback must be between 2 and {MAX_PROFILE_LOOKBACK}"
                    ))
                }
            }
            Streak { bars } | Recent { bars } | Change { bars } => pos(*bars, "bars"),
            Delay { bars } if *bars > MAX_LEN => Err(format!("bars must be at most {MAX_LEN}")),
            AtLeast { k } if *k > MAX_AT_LEAST => Err(format!("k must be at most {MAX_AT_LEAST}")),
            AtLeast { k } => pos(*k, "k"),
            BollUpper { len, k } | BollLower { len, k } => {
                pos(*len, "len")?;
                if k.is_finite() && *k > 0.0 {
                    Ok(())
                } else {
                    Err("k must be a positive number".into())
                }
            }
            SwingFib { lookback, level } => {
                pos(*lookback, "lookback")?;
                if level.is_finite() {
                    Ok(())
                } else {
                    Err("level must be finite".into())
                }
            }
            VolRatio { fast, slow } => {
                pos(*fast, "fast")?;
                pos(*slow, "slow")?;
                if slow > fast {
                    Ok(())
                } else {
                    Err("slow must be longer than fast".into())
                }
            }
            Within { pct } => {
                if pct.is_finite() && *pct >= 0.0 {
                    Ok(())
                } else {
                    Err("pct must be >= 0".into())
                }
            }
            Const { value } => {
                if value.is_finite() {
                    Ok(())
                } else {
                    Err("value must be finite".into())
                }
            }
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    #[serde(flatten)]
    pub op: Op,
    #[serde(default)]
    pub inputs: Vec<String>,
    /// Human label shown in the terminal. Optional.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Canvas position for the graph view. Optional.
    #[serde(default)]
    pub pos: [f32; 2],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
}

/// A validated graph with a fixed evaluation order.
#[derive(Clone, Debug)]
pub struct Compiled {
    nodes: Vec<Node>,
    order: Vec<usize>,
    index: HashMap<String, usize>,
}

/// Every node's output series, keyed by node id.
#[derive(Clone, Debug, Default)]
pub struct Outputs {
    pub series: BTreeMap<String, Vec<f64>>,
}

impl Outputs {
    pub fn get(&self, id: &str) -> Option<&[f64]> {
        self.series.get(id).map(Vec::as_slice)
    }

    /// Boolean view of a node at one bar. NaN and missing read as false.
    pub fn is_true(&self, id: &str, i: usize) -> bool {
        self.get(id)
            .and_then(|s| s.get(i))
            .is_some_and(|v| crate::logic::on(*v))
    }
}

impl Graph {
    pub fn compile(&self) -> Result<Compiled, CoreError> {
        let mut index = HashMap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if index.insert(n.id.clone(), i).is_some() {
                return Err(CoreError::DuplicateNode(n.id.clone()));
            }
        }
        for n in &self.nodes {
            let (lo, hi) = n.op.arity();
            if n.inputs.len() < lo || n.inputs.len() > hi {
                let expected = if hi == usize::MAX {
                    format!("{lo}+")
                } else if lo == hi {
                    lo.to_string()
                } else {
                    format!("{lo}-{hi}")
                };
                return Err(CoreError::Arity {
                    node: n.id.clone(),
                    expected,
                    got: n.inputs.len(),
                });
            }
            n.op.check_params().map_err(|reason| CoreError::BadParam {
                node: n.id.clone(),
                reason,
            })?;
            if let Op::AtLeast { k } = n.op
                && k > n.inputs.len()
            {
                return Err(CoreError::BadParam {
                    node: n.id.clone(),
                    reason: format!("k ({k}) is more than its {} inputs", n.inputs.len()),
                });
            }
            if let Some(missing) = n.inputs.iter().find(|x| !index.contains_key(*x)) {
                return Err(CoreError::MissingInput {
                    node: n.id.clone(),
                    missing: missing.clone(),
                });
            }
        }
        let order = topo_order(&self.nodes, &index)?;
        Ok(Compiled {
            nodes: self.nodes.clone(),
            order,
            index,
        })
    }
}

/// Kahn's algorithm. Ties resolve in file order so evaluation is deterministic.
fn topo_order(nodes: &[Node], index: &HashMap<String, usize>) -> Result<Vec<usize>, CoreError> {
    let mut indeg = vec![0usize; nodes.len()];
    let mut users: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for inp in &n.inputs {
            let j = index[inp];
            users[j].push(i);
            indeg[i] += 1;
        }
    }
    let mut queue: VecDeque<usize> = (0..nodes.len()).filter(|i| indeg[*i] == 0).collect();
    let mut order = Vec::with_capacity(nodes.len());
    while let Some(j) = queue.pop_front() {
        order.push(j);
        for &u in &users[j] {
            indeg[u] -= 1;
            if indeg[u] == 0 {
                queue.push_back(u);
            }
        }
    }
    if order.len() != nodes.len() {
        let stuck: Vec<&str> = (0..nodes.len())
            .filter(|i| indeg[*i] > 0)
            .map(|i| nodes[i].id.as_str())
            .collect();
        return Err(CoreError::Cycle(stuck.join(", ")));
    }
    Ok(order)
}

fn truth(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

fn zip2(a: &[f64], b: &[f64], f: impl Fn(f64, f64) -> bool) -> Vec<f64> {
    a.iter()
        .zip(b)
        .map(|(x, y)| truth(x.is_finite() && y.is_finite() && f(*x, *y)))
        .collect()
}

fn cross(a: &[f64], b: &[f64], above: bool) -> Vec<f64> {
    (0..a.len())
        .map(|i| {
            if i == 0 {
                return 0.0;
            }
            let (pa, pb, ca, cb) = (a[i - 1], b[i - 1], a[i], b[i]);
            if ![pa, pb, ca, cb].iter().all(|v| v.is_finite()) {
                return 0.0;
            }
            truth(if above {
                pa <= pb && ca > cb
            } else {
                pa >= pb && ca < cb
            })
        })
        .collect()
}

/// One of the three profile series (0 poc, 1 vah, 2 val) of `lookback`, computed once.
fn profile_part(
    cache: &mut HashMap<usize, [Vec<f64>; 3]>,
    bars: &[Bar],
    lookback: usize,
    part: usize,
) -> Vec<f64> {
    cache
        .entry(lookback)
        .or_insert_with(|| ind::vp_all(bars, lookback))[part]
        .clone()
}

impl Compiled {
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn contains(&self, id: &str) -> bool {
        self.index.contains_key(id)
    }

    pub fn run(&self, bars: &[Bar]) -> Outputs {
        let mut out: Vec<Vec<f64>> = vec![Vec::new(); self.nodes.len()];
        // The three profile nodes of one lookback share one pass over the candles.
        let mut profiles: HashMap<usize, [Vec<f64>; 3]> = HashMap::new();
        for &i in &self.order {
            let node = &self.nodes[i];
            let inp = |k: usize| out[self.index[&node.inputs[k]]].as_slice();
            let col = |f: fn(&Bar) -> f64| -> Vec<f64> { bars.iter().map(f).collect() };
            let series = match &node.op {
                Op::Field { field } => match field {
                    Field::Open => col(|b| b.open),
                    Field::High => col(|b| b.high),
                    Field::Low => col(|b| b.low),
                    Field::Close => col(|b| b.close),
                    Field::Volume => col(|b| b.volume),
                },
                Op::Const { value } => vec![*value; bars.len()],
                Op::Atr { len } => ind::atr(bars, *len),
                Op::Vwap { len } => ind::vwap(bars, *len),
                Op::Avwap { anchor } => ind::anchored_vwap(bars, *anchor),
                Op::Cvd { len } => ind::cvd(bars, *len),
                Op::LiqImbalance { len } => ind::liq_imbalance(bars, *len),
                Op::BuyRatio { len } => ind::buy_ratio(bars, *len),
                Op::VpPoc { lookback } => profile_part(&mut profiles, bars, *lookback, 0),
                Op::VpVah { lookback } => profile_part(&mut profiles, bars, *lookback, 1),
                Op::VpVal { lookback } => profile_part(&mut profiles, bars, *lookback, 2),
                Op::SwingFib { lookback, level } => ind::swing_fib(bars, *lookback, *level),
                Op::Sma { len } => ind::sma(inp(0), *len),
                Op::Ema { len } => ind::ema(inp(0), *len),
                Op::Rsi { len } => ind::rsi(inp(0), *len),
                Op::BollUpper { len, k } => ind::bollinger(inp(0), *len, *k).1,
                Op::BollLower { len, k } => ind::bollinger(inp(0), *len, *k).2,
                Op::VolRatio { fast, slow } => ind::vol_ratio(inp(0), *fast, *slow),
                Op::Delay { bars: d } => {
                    let a = inp(0);
                    (0..a.len())
                        .map(|i| if i >= *d { a[i - d] } else { f64::NAN })
                        .collect()
                }
                Op::Not => inp(0)
                    .iter()
                    .map(|v| truth(v.is_finite() && *v <= 0.5))
                    .collect(),
                Op::Gt => zip2(inp(0), inp(1), |x, y| x > y),
                Op::Lt => zip2(inp(0), inp(1), |x, y| x < y),
                Op::Within { pct } => zip2(inp(0), inp(1), |x, y| {
                    y != 0.0 && ((x - y) / y).abs() <= *pct
                }),
                Op::CrossAbove => cross(inp(0), inp(1), true),
                Op::CrossBelow => cross(inp(0), inp(1), false),
                Op::Between => crate::logic::between(inp(0), inp(1), inp(2)),
                Op::Xor | Op::Nand | Op::Nor | Op::AtLeast { .. } => {
                    let cols: Vec<&[f64]> = (0..node.inputs.len()).map(inp).collect();
                    let rule: Box<dyn Fn(usize, usize) -> bool> = match node.op {
                        Op::Xor => Box::new(|c, _| c == 1),
                        Op::Nand => Box::new(|c, n| c < n),
                        Op::Nor => Box::new(|c, _| c == 0),
                        Op::AtLeast { k } => Box::new(move |c, _| c >= k),
                        _ => unreachable!(),
                    };
                    crate::logic::gate(&cols, bars.len(), rule)
                }
                Op::Streak { bars: n } => crate::logic::streak(inp(0), *n),
                Op::Recent { bars: n } => crate::logic::recent(inp(0), *n),
                Op::Rises => crate::logic::rises(inp(0)),
                Op::Highest { len } => crate::logic::extreme(inp(0), *len, true),
                Op::Lowest { len } => crate::logic::extreme(inp(0), *len, false),
                Op::Change { bars: n } => crate::logic::change_pct(inp(0), *n),
                Op::Add => crate::logic::arith(inp(0), inp(1), |x, y| x + y),
                Op::Sub => crate::logic::arith(inp(0), inp(1), |x, y| x - y),
                Op::Mul => crate::logic::arith(inp(0), inp(1), |x, y| x * y),
                Op::Div => crate::logic::arith(inp(0), inp(1), |x, y| x / y),
                Op::And | Op::Or => {
                    let all = matches!(node.op, Op::And);
                    (0..bars.len())
                        .map(|i| {
                            let mut vals =
                                (0..node.inputs.len()).map(|k| crate::logic::on(inp(k)[i]));
                            truth(if all {
                                vals.all(|v| v)
                            } else {
                                vals.any(|v| v)
                            })
                        })
                        .collect()
                }
            };
            out[i] = series;
        }
        let series = self.nodes.iter().map(|n| n.id.clone()).zip(out).collect();
        Outputs { series }
    }
}

#[cfg(test)]
#[path = "graph_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "graph_flow_tests.rs"]
mod flow_tests;
