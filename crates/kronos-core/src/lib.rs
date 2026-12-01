// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! KRONOS core: bars, the node graph, presets, sizing and exchange rounding.
//!
//! Nothing in this crate touches the network or the clock. Everything is a pure
//! function of its inputs, so the same bars always give the same signals.

pub mod bar;
pub mod error;
pub mod exchange;
pub mod graph;
pub mod indicators;
pub mod logic;
pub mod sizing;
pub mod strategy;

pub use bar::{Bar, validate_series};
pub use error::CoreError;
pub use exchange::{FeeModel, Fill, OrderIntent, PaperExecutor, Tif};
pub use graph::{Compiled, Field, Graph, Node, Op, Outputs};
pub use sizing::{RiskPolicy, size_position};
pub use strategy::{Evaluation, ExitPolicy, Preset, Side};

/// Format tag written into every preset file. A preset with any other tag is
/// refused, so an old or foreign file can never load with silently wrong fields.
pub const PRESET_FORMAT_TAG: u64 = 14_739_506;
