// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Where the taker buy and sell split of the loaded candles comes from:
//! Binance futures (the default, with full history, through
//! `kronos_flowhist::HistoryLink`) or this app's own recording of
//! Hyperliquid trades (`flow::Recorder`). One loaded series never mixes the
//! two: Binance volume is several times Hyperliquid's.
//!
//! Pure helpers and the texts of the setting live here; the frame loop is in
//! `app_flow.rs`, next to the recorder's.

use kronos_core::Bar;
use kronos_flowhist::{HistoryLink, Status};

use crate::chart_flow::{DeltaText, EMPTY_TEXT, EMPTY_TEXT_SHORT};

/// Under the chips while Binance futures is chosen.
pub const BINANCE_ABOUT: &str = "The buy and sell volume of every past candle, from Binance futures for the same coin. A bigger market than the one the candles come from, with full history.";
/// Under the chips while Recorded here is chosen.
pub const RECORDED_ABOUT: &str =
    "Only what this app saw on Hyperliquid while it was open. No history before that.";
pub const BINANCE_LABEL: &str = "Delta, taker buy minus sell. Binance futures.";
pub const RECORDED_LABEL: &str = "Delta, taker buy minus sell. Recorded here.";
pub const LOADING_TEXT: &str = "Loading order flow from Binance.";
pub const LOADING_SHORT: &str = "Loading order flow.";
/// An error with no retry time known.
pub const FAILED_TEXT: &str = "Could not load order flow from Binance.";
pub const FAILED_SHORT: &str = "Could not load order flow.";
pub const WAITING_SHORT: &str = "Waiting for Binance.";
pub const NONE_TEXT: &str = "No Binance order flow for the candles in view.";
pub const NONE_SHORT: &str = "No order flow in view.";
pub const RECORDED_HOVER: &str = "Order flow: recorded here.";
/// The longest wait between two frames while the link loads or catches up.
pub const REPAINT_MS: u64 = 500;

/// Where the candles' taker buy and sell split comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowFrom {
    /// Binance futures candles of the same coin, with full history.
    #[default]
    Binance,
    /// This app's own recording of Hyperliquid trades while it is open.
    Recorded,
}

impl FlowFrom {
    /// The sentence under the chips that says what the chosen source is.
    pub fn about(self) -> &'static str {
        match self {
            FlowFrom::Binance => BINANCE_ABOUT,
            FlowFrom::Recorded => RECORDED_ABOUT,
        }
    }

    /// The "Feed" row of the Taker delta and Buy ratio cards.
    pub fn feed(self) -> &'static str {
        match self {
            FlowFrom::Binance => "Binance futures",
            FlowFrom::Recorded => "recorded here",
        }
    }

    /// The label of the delta strip, which names the source.
    pub fn delta_label(self) -> &'static str {
        match self {
            FlowFrom::Binance => BINANCE_LABEL,
            FlowFrom::Recorded => RECORDED_LABEL,
        }
    }
}

/// The chosen source and the Binance history link.
pub struct FlowHistory {
    pub from: FlowFrom,
    pub link: HistoryLink,
    /// `HistoryLink::version` the candles were last filled for.
    applied: u64,
}

impl FlowHistory {
    /// Binance futures chosen, with `link` as the history link.
    pub fn new(link: HistoryLink) -> Self {
        let applied = link.version();
        Self {
            from: FlowFrom::default(),
            link,
            applied,
        }
    }

    /// The app's history: the public Binance endpoint, one thread per fetch.
    pub fn live() -> Self {
        Self::new(HistoryLink::live())
    }

    /// `bars` with the Binance split of `coin` and `interval` and no other.
    pub fn apply(&self, coin: &str, interval: &str, bars: &[Bar]) -> Vec<Bar> {
        apply_splits(bars, &self.link.splits_for(coin, interval, &opens(bars)))
    }

    /// The link's candles changed since they were last put on the bars.
    pub fn changed(&self) -> bool {
        self.link.version() != self.applied
    }

    /// The bars now carry what the link holds.
    pub fn mark_applied(&mut self) {
        self.applied = self.link.version();
    }
}

/// Open times of `bars`, in their order.
pub fn opens(bars: &[Bar]) -> Vec<i64> {
    bars.iter().map(|b| b.t_ms).collect()
}

/// `bars` where candle `k` has `splits[k]` as its buy and sell volume when
/// that is `Some`, and no split at all otherwise, so nothing of another
/// source survives. Lists of different lengths do not line up: then no
/// candle gets a split.
pub fn apply_splits(bars: &[Bar], splits: &[Option<(f64, f64)>]) -> Vec<Bar> {
    let lined_up = bars.len() == splits.len();
    bars.iter()
        .enumerate()
        .map(|(k, b)| {
            let split = splits.get(k).copied().flatten().filter(|_| lined_up);
            Bar {
                buy_volume: split.map(|s| s.0),
                sell_volume: split.map(|s| s.1),
                ..*b
            }
        })
        .collect()
}

/// What the delta strip says for `from`: its label, and its empty-state
/// text in a long and a short form. `s` is the link's status, read for
/// `coin` and `interval` at `now_ms`.
pub fn delta_text(
    from: FlowFrom,
    coin: &str,
    interval: &str,
    s: &Status,
    now_ms: i64,
) -> DeltaText {
    let (empty, empty_short) = match from {
        FlowFrom::Recorded => (EMPTY_TEXT.to_string(), EMPTY_TEXT_SHORT.to_string()),
        FlowFrom::Binance => binance_empty(coin, interval, s, now_ms),
    };
    DeltaText {
        label: from.delta_label().to_string(),
        empty,
        empty_short,
    }
}

/// Can the link load Binance order flow for `coin` and `interval` at all?
/// Binance symbols are letters and digits only, and the link reads 1m, 5m,
/// 15m, 1h, 4h, 1d and 1w. A market that fails this is never asked.
pub fn served(coin: &str, interval: &str) -> bool {
    kronos_flowhist::symbol(coin).is_ok() && kronos_flowhist::interval_ms(interval).is_some()
}

/// The texts for a coin Binance has no futures market for.
fn not_listed_texts(coin: &str) -> (String, String) {
    (
        format!("Binance has no futures market for {coin}. Choose Recorded here in Bot settings."),
        format!("No Binance market for {coin}."),
    )
}

/// The texts for a market the link cannot serve (see `served`).
fn unserved_texts(coin: &str, interval: &str) -> Option<(String, String)> {
    if kronos_flowhist::symbol(coin).is_err() {
        return Some(not_listed_texts(coin));
    }
    kronos_flowhist::interval_ms(interval).is_none().then(|| {
        (
            format!("No Binance order flow for {interval} candles. Choose Recorded here in Bot settings."),
            format!("No Binance order flow for {interval}."),
        )
    })
}

/// Whole seconds from `now_ms` to the next try, when one is still ahead.
fn secs_until(next_try_ms: Option<i64>, now_ms: i64) -> Option<i64> {
    next_try_ms
        .filter(|&t| t > now_ms)
        .map(|t| (t - now_ms + 999) / 1_000)
}

/// The empty-state texts with Binance chosen. A status of another coin or
/// interval means the link has not caught up with the screen: loading.
/// With nothing held and no error, Binance has not answered yet.
fn binance_empty(coin: &str, interval: &str, s: &Status, now_ms: i64) -> (String, String) {
    if let Some(texts) = unserved_texts(coin, interval) {
        return texts;
    }
    let current = s.coin == coin && s.interval == interval;
    if current && s.not_listed {
        return not_listed_texts(coin);
    }
    let loading = || (LOADING_TEXT.to_string(), LOADING_SHORT.to_string());
    if !current || s.in_flight {
        return loading();
    }
    let wait = secs_until(s.next_try_ms, now_ms);
    if s.held == 0 && s.last_error.is_some() {
        let long = wait.map_or(FAILED_TEXT.into(), |secs| {
            format!("{FAILED_TEXT} Next try in {secs} s.")
        });
        return (long, FAILED_SHORT.into());
    }
    if s.held == 0 {
        return wait.map_or_else(loading, |secs| {
            let long = format!("Waiting to load order flow from Binance. Next try in {secs} s.");
            (long, WAITING_SHORT.into())
        });
    }
    (NONE_TEXT.into(), NONE_SHORT.into())
}

/// The order flow line of the feed status hover.
pub fn hover_line(from: FlowFrom, coin: &str, interval: &str, s: &Status) -> String {
    match from {
        FlowFrom::Recorded => RECORDED_HOVER.to_string(),
        FlowFrom::Binance if !served(coin, interval) => {
            format!("Order flow: Binance futures, none for {coin} {interval} candles.")
        }
        FlowFrom::Binance => format!(
            "Order flow: Binance futures, {} of {} candles.",
            s.covered, s.wanted
        ),
    }
}

/// True while the link still has a request to make for `coin` and
/// `interval`: a job runs, a retry waits, or candles it can get are missing
/// and no load stopped short. The screen then needs a frame within
/// `REPAINT_MS`, so answers show without the mouse moving. A market the
/// link cannot serve or Binance does not list needs none, and neither does
/// a partial history the link will not ask for again.
pub fn wants_repaint(coin: &str, interval: &str, s: &Status) -> bool {
    let missing = s.covered < s.wanted && !s.partial;
    served(coin, interval) && !s.not_listed && (s.in_flight || s.next_try_ms.is_some() || missing)
}

#[cfg(test)]
#[path = "flow_history_tests.rs"]
pub(crate) mod tests;
