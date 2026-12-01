// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Taker buy and taker sell volume of past candles, read from the public
//! Binance USDT-margined futures candle endpoint (`/fapi/v1/klines`) and
//! matched to the app's own candles by open time.
//!
//! Units. Volumes are in coins of the symbol's base unit; for 1000PEPEUSDT
//! one unit is 1,000 PEPE, the same as the app's kPEPE. Times are ms since
//! the Unix epoch, UTC. Taker sell volume is volume minus taker buy volume.
//!
//! Binance volume is several times the volume of the exchange the app's
//! candles come from (median ratio 4.6 on BTC 4h). Use these numbers as a
//! split of their own; never add them to the app's volume.
//!
//! Rows with a missing, unparsable, non-finite or impossible field are
//! skipped and counted, never repaired. The candle still forming is never
//! returned. Weekly candles are built from seven daily candles, because
//! Binance's week opens on Monday and the app's on Thursday.
//!
//! `HistoryLink` keeps the flow history of the candles a charting app shows
//! loaded and current when the app calls it once per UI frame. It never
//! blocks the frame: fetches run on a background runner, and requests stop
//! once every app candle that can have a flow candle has one.

pub mod error;
pub mod fetch;
pub mod link;
mod link_job;
pub mod link_schedule;
pub mod link_source;
mod link_view;
mod link_wait;
pub mod matching;
pub mod pages;
pub mod parse;
pub mod symbol;
pub mod types;
pub mod weekly;

pub use error::{FlowError, Result};
pub use fetch::{fetch_history, get, klines_url};
pub use link::{HistoryLink, Status};
pub use link_source::{Job, LiveSource, Runner, Source, ThreadRunner};
pub use matching::splits;
pub use pages::collect_pages;
pub use parse::{parse_klines, parse_page};
pub use symbol::{interval_ms, source_interval, symbol};
pub use types::{FlowCandle, History, Page};
pub use weekly::weekly_from_daily;
