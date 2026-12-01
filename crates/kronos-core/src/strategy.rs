// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::{Bar, Compiled, CoreError, Graph, Outputs, PRESET_FORMAT_TAG, RiskPolicy, indicators};

/// Most nodes a preset may hold.
const MAX_NODES: usize = 2_000;
/// Longest time exit, in bars.
const MAX_EXIT_BARS: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Long,
    Short,
}

impl Side {
    pub fn sign(self) -> f64 {
        match self {
            Side::Long => 1.0,
            Side::Short => -1.0,
        }
    }
}

/// Stops and targets in ATR multiples, measured from the fill price.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExitPolicy {
    pub atr_len: usize,
    pub stop_atr: f64,
    pub target_atr: f64,
    /// Close at the bar's close after this many bars in the trade.
    pub max_bars: usize,
}

impl Default for ExitPolicy {
    fn default() -> Self {
        Self {
            atr_len: 14,
            stop_atr: 1.5,
            target_atr: 2.5,
            max_bars: 60,
        }
    }
}

/// A complete, shareable strategy: graph + which nodes must all be true + exits + risk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub format_tag: u64,
    pub name: String,
    pub coin: String,
    pub interval: String,
    pub side: Side,
    /// Node ids. The entry fires on a closed bar when every one is true.
    pub conditions: Vec<String>,
    #[serde(default)]
    pub exit: ExitPolicy,
    #[serde(default)]
    pub risk: RiskPolicy,
    pub graph: Graph,
}

/// Per-bar result of running a preset.
#[derive(Clone, Debug)]
pub struct Evaluation {
    pub outputs: Outputs,
    /// How many conditions were true on each bar.
    pub met: Vec<u8>,
    pub signal: Vec<bool>,
    pub atr: Vec<f64>,
}

impl Evaluation {
    pub fn total(&self, preset: &Preset) -> usize {
        preset.conditions.len()
    }
}

impl Preset {
    pub fn from_json(s: &str) -> Result<(Self, Compiled), CoreError> {
        let p: Preset = serde_json::from_str(s).map_err(|e| CoreError::BadPreset(e.to_string()))?;
        let c = p.check()?;
        Ok((p, c))
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("preset is always serializable")
    }

    /// Validates everything and returns the compiled graph.
    pub fn check(&self) -> Result<Compiled, CoreError> {
        if self.format_tag != PRESET_FORMAT_TAG {
            return Err(CoreError::BadPreset("unknown format_tag".into()));
        }
        if self.conditions.is_empty() {
            return Err(CoreError::BadPreset("needs at least one condition".into()));
        }
        if self.conditions.len() > u8::MAX as usize {
            return Err(CoreError::BadPreset("too many conditions".into()));
        }
        if self.graph.nodes.len() > MAX_NODES {
            return Err(CoreError::BadPreset(format!("at most {MAX_NODES} nodes")));
        }
        let e = &self.exit;
        if e.max_bars > MAX_EXIT_BARS || e.atr_len > crate::graph::MAX_LEN {
            return Err(CoreError::BadPreset(format!(
                "exit: max_bars must be at most {MAX_EXIT_BARS} and atr_len at most {}",
                crate::graph::MAX_LEN
            )));
        }
        let positive = |x: f64| x.is_finite() && x > 0.0;
        if e.atr_len == 0 || !positive(e.stop_atr) || !positive(e.target_atr) || e.max_bars == 0 {
            return Err(CoreError::BadPreset(
                "exit: atr_len, stop_atr, target_atr, max_bars must be positive".into(),
            ));
        }
        self.risk
            .validate()
            .map_err(|r| CoreError::BadPreset(format!("risk: {r}")))?;
        let compiled = self.graph.compile()?;
        if let Some(c) = self.conditions.iter().find(|c| !compiled.contains(c)) {
            return Err(CoreError::BadPreset(format!(
                "condition `{c}` is not a node"
            )));
        }
        Ok(compiled)
    }

    pub fn evaluate(&self, compiled: &Compiled, bars: &[Bar]) -> Evaluation {
        let outputs = compiled.run(bars);
        let met: Vec<u8> = (0..bars.len())
            .map(|i| {
                self.conditions
                    .iter()
                    .filter(|c| outputs.is_true(c, i))
                    .count() as u8
            })
            .collect();
        let need = self.conditions.len() as u8;
        let signal = met.iter().map(|m| *m == need).collect();
        let atr = indicators::atr(bars, self.exit.atr_len);
        Evaluation {
            outputs,
            met,
            signal,
            atr,
        }
    }

    /// An empty strategy to build on: one price card and no condition yet.
    /// It does not pass `check` until a condition is wired.
    pub fn blank(name: &str, coin: &str, interval: &str) -> Self {
        use crate::graph::{Field, Node, Op};
        let close = Node {
            id: "close".into(),
            op: Op::Field {
                field: Field::Close,
            },
            inputs: Vec::new(),
            label: "Close".into(),
            pos: [40.0, 60.0],
        };
        Self {
            format_tag: PRESET_FORMAT_TAG,
            name: name.into(),
            coin: coin.into(),
            interval: interval.into(),
            side: Side::Long,
            conditions: Vec::new(),
            exit: ExitPolicy::default(),
            risk: RiskPolicy::default(),
            graph: Graph { nodes: vec![close] },
        }
    }

    /// Built-in example: buy a 1m pullback into the lower band while momentum is washed out
    /// and the market is not in a volatility spike. A teaching preset, not an edge.
    pub fn example_band_reclaim(coin: &str) -> Self {
        use crate::graph::{Field, Node, Op};
        let n = |id: &str, label: &str, op: Op, inputs: &[&str], pos: [f32; 2]| Node {
            id: id.into(),
            op,
            inputs: inputs.iter().map(|s| s.to_string()).collect(),
            label: label.into(),
            pos,
        };
        let graph = Graph {
            nodes: vec![
                n(
                    "close",
                    "Close",
                    Op::Field {
                        field: Field::Close,
                    },
                    &[],
                    [40.0, 60.0],
                ),
                n(
                    "rsi",
                    "RSI 14",
                    Op::Rsi { len: 14 },
                    &["close"],
                    [290.0, 20.0],
                ),
                n(
                    "rsi_floor",
                    "45",
                    Op::Const { value: 45.0 },
                    &[],
                    [290.0, 120.0],
                ),
                n(
                    "rsi_low",
                    "RSI < 45",
                    Op::Lt,
                    &["rsi", "rsi_floor"],
                    [540.0, 40.0],
                ),
                n(
                    "bb_lo",
                    "BB 20, 2 sd lower",
                    Op::BollLower { len: 20, k: 2.0 },
                    &["close"],
                    [290.0, 220.0],
                ),
                n(
                    "near_band",
                    "Within 0.1% of band",
                    Op::Within { pct: 0.001 },
                    &["close", "bb_lo"],
                    [540.0, 200.0],
                ),
                n(
                    "vr",
                    "Vol ratio 10/120",
                    Op::VolRatio {
                        fast: 10,
                        slow: 120,
                    },
                    &["close"],
                    [290.0, 330.0],
                ),
                n(
                    "vr_cap",
                    "2.0",
                    Op::Const { value: 2.0 },
                    &[],
                    [290.0, 420.0],
                ),
                n(
                    "calm",
                    "No vol spike",
                    Op::Lt,
                    &["vr", "vr_cap"],
                    [540.0, 350.0],
                ),
                n(
                    "fib618",
                    "Swing 0.618",
                    Op::SwingFib {
                        lookback: 30,
                        level: 0.618,
                    },
                    &[],
                    [40.0, 470.0],
                ),
            ],
        };
        Self {
            format_tag: PRESET_FORMAT_TAG,
            name: "Band reclaim (example)".into(),
            coin: coin.into(),
            interval: "1m".into(),
            side: Side::Long,
            conditions: vec!["rsi_low".into(), "near_band".into(), "calm".into()],
            exit: ExitPolicy::default(),
            risk: RiskPolicy::default(),
            graph,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_strategy_has_one_price_card_and_no_condition() {
        let p = Preset::blank("New strategy", "SOL", "4h");
        assert_eq!(p.format_tag, PRESET_FORMAT_TAG);
        assert_eq!(
            (p.name.as_str(), p.coin.as_str(), p.interval.as_str()),
            ("New strategy", "SOL", "4h")
        );
        assert_eq!(p.side, Side::Long);
        assert!(p.conditions.is_empty());
        assert_eq!(p.graph.nodes.len(), 1);
        assert_eq!(p.graph.nodes[0].id, "close");
        assert!(p.graph.nodes[0].inputs.is_empty());
    }

    #[test]
    fn a_blank_strategy_runs_only_once_a_condition_is_wired() {
        use crate::graph::{Node, Op};
        let mut p = Preset::blank("New strategy", "BTC", "1h");
        let err = p.check().err().map(|e| e.to_string()).unwrap_or_default();
        assert!(err.contains("needs at least one condition"), "{err}");
        // Close above its EMA 20: one more number card and one comparison.
        p.graph.nodes.push(Node {
            id: "ema".into(),
            op: Op::Ema { len: 20 },
            inputs: vec!["close".into()],
            label: "EMA 20".into(),
            pos: [290.0, 60.0],
        });
        p.graph.nodes.push(Node {
            id: "above".into(),
            op: Op::Gt,
            inputs: vec!["close".into(), "ema".into()],
            label: "Close above EMA 20".into(),
            pos: [540.0, 60.0],
        });
        p.conditions.push("above".into());
        assert!(p.check().is_ok());
        let (again, _) = Preset::from_json(&p.to_json()).expect("a wired strategy round-trips");
        assert_eq!(again.conditions, vec!["above".to_string()]);
    }

    #[test]
    fn absurd_numbers_are_refused_quickly() {
        let mut p = Preset::example_band_reclaim("BTC");
        p.graph.nodes.push(crate::graph::Node {
            id: "huge".into(),
            op: crate::graph::Op::Ema {
                len: 1_000_000_000_000,
            },
            inputs: vec!["close".into()],
            label: String::new(),
            pos: [0.0, 0.0],
        });
        assert!(Preset::from_json(&p.to_json()).is_err());
        let mut p = Preset::example_band_reclaim("BTC");
        p.risk.cooldown_bars = usize::MAX;
        assert!(Preset::from_json(&p.to_json()).is_err());
        let mut p = Preset::example_band_reclaim("BTC");
        p.exit.max_bars = 100_001;
        assert!(p.check().is_err());
        let mut p = Preset::example_band_reclaim("BTC");
        p.exit.atr_len = 10_001;
        assert!(p.check().is_err());
        let mut p = Preset::example_band_reclaim("BTC");
        let n = p.graph.nodes[0].clone();
        p.graph.nodes = (0..2_001)
            .map(|i| crate::graph::Node {
                id: format!("n{i}"),
                ..n.clone()
            })
            .collect();
        assert!(p.check().is_err());
    }

    #[test]
    fn example_preset_round_trips_and_validates() {
        let p = Preset::example_band_reclaim("BTC");
        let (back, _) = Preset::from_json(&p.to_json()).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn foreign_format_tag_is_refused() {
        let mut p = Preset::example_band_reclaim("BTC");
        p.format_tag = 1;
        assert!(matches!(p.check(), Err(CoreError::BadPreset(_))));
    }

    #[test]
    fn unknown_condition_is_refused() {
        let mut p = Preset::example_band_reclaim("BTC");
        p.conditions.push("ghost".into());
        assert!(p.check().is_err());
    }
    #[test]
    fn readme_example_loads() {
        let json = r#"{
  "format_tag": 14739506,
  "name": "My preset",
  "coin": "ETH",
  "interval": "5m",
  "side": "long",
  "conditions": ["rsi_low", "near_band"],
  "graph": { "nodes": [
    { "id": "close", "op": "field", "field": "close" },
    { "id": "rsi", "op": "rsi", "len": 14, "inputs": ["close"] },
    { "id": "lvl", "op": "const", "value": 40 },
    { "id": "rsi_low", "op": "lt", "inputs": ["rsi", "lvl"] },
    { "id": "bb_lo", "op": "boll_lower", "len": 20, "k": 2.0, "inputs": ["close"] },
    { "id": "near_band", "op": "within", "pct": 0.002, "inputs": ["close", "bb_lo"] }
  ]}
}"#;
        let (p, _) = Preset::from_json(json).unwrap();
        assert_eq!(p.conditions.len(), 2);
        assert_eq!(p.exit, ExitPolicy::default());
    }
}
