// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Plain data shared by the parser, the pager and the matching.
//!
//! Volumes are in coins of the symbol's base unit. For a symbol such as
//! 1000PEPEUSDT one unit is 1,000 PEPE, the same unit as the app's kPEPE.
//! Times are ms since the Unix epoch, UTC.

use crate::error::FlowError;

/// Taker volume of one closed candle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlowCandle {
    /// Open time in ms since the Unix epoch.
    pub open_ms: i64,
    /// Close time in ms since the Unix epoch: the last ms inside the candle.
    pub close_ms: i64,
    /// Total traded volume in coins.
    pub volume_coins: f64,
    /// Volume bought by takers (market buys) in coins.
    pub buy_coins: f64,
    /// Volume sold by takers in coins: volume minus taker buy, never negative.
    pub sell_coins: f64,
}

/// Closed candles of one symbol and interval over a time range.
#[derive(Clone, Debug, PartialEq)]
pub struct History {
    /// Candles in ascending open time, one per open time.
    pub candles: Vec<FlowCandle>,
    /// Rows left out because a field was missing, unparsable, non-finite or
    /// impossible, plus repeats of one open time inside a page.
    pub skipped: usize,
    /// True when older candles inside the asked range may be missing: the
    /// page cap was hit, a page brought nothing new before the start time
    /// was reached, or a later page failed (see `stop_error`).
    pub partial: bool,
    /// The error of the page that ended the walk early, when a page after
    /// the first one failed. The candles read before it are kept.
    pub stop_error: Option<FlowError>,
}

/// One parsed answer, as the pager needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Closed candles in ascending open time, one per open time.
    pub candles: Vec<FlowCandle>,
    /// Rows left out as bad, plus repeats of one open time.
    pub skipped: usize,
    /// Rows the answer held before anything was left out, the candles
    /// still forming included. Fewer than the asked limit means the
    /// exchange has no older history.
    pub rows: usize,
}
