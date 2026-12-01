// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Public option data from Bybit and Deribit turned into three displays:
//! gamma exposure (GEX), delta exposure (DEX) and net drift.
//!
//! Units. Sizes and open interest are in coins of the underlying. They are
//! read from fields the exchanges report in coins (Bybit `size` and
//! `openInterest`, Deribit `amount` and `open_interest`), never from a
//! contract count: the contract size varies (10 coins on Deribit SOL_USDC
//! and HYPE_USDC, 1 coin on Deribit BTC and ETH). Prices are in quote currency per
//! coin; USDT and USDC count as one US dollar. Implied volatility is a
//! decimal (0.65 = 65% a year). Times are ms since the Unix epoch, and
//! options expire at 08:00 UTC on the date in their name.
//!
//! The three definitions:
//! - DEX in USD = delta * open interest in coins * spot, with Black-76 delta
//!   on each expiry's forward. Calls are positive, puts negative. It counts
//!   every open option as if held long; who holds which side is not known.
//! - GEX in USD per 1% move = sign * gamma * forward * 0.01 * open
//!   interest * spot. A 1% move shifts the forward by 0.01 * F, which changes the delta
//!   of each coin of open interest by gamma * 0.01 * F coins, worth that
//!   times spot in dollars. The sign is +1 for calls and -1 for puts: the
//!   usual convention that dealers are long calls and short puts. That sign
//!   is an assumption, not a measurement.
//! - Net drift in USD = taker buy premium minus taker sell premium, summed
//!   from a start time, calls and puts apart.
//!
//! Rows or trades with a missing, unparsable, non-finite or out of range
//! field are skipped and counted, never repaired. One exception: a JSON
//! number beyond the f64 range (such as 1e999) makes the whole response a
//! `BadEnvelope` error, because the JSON reader refuses it before rows exist.

pub mod black76;
pub mod bybit;
pub mod deribit;
pub mod drift;
pub mod error;
pub mod exposure;
pub mod fetch;
mod json;
pub mod profile;
mod rows;
pub mod symbol;
pub mod types;

pub use drift::{DriftPoint, NetPremium, TradeBook, drift, net_premium, utc_day_start};
pub use error::{OptionsError, Result};
pub use exposure::{StrikeRow, Totals, by_strike, flip_level, gex_profile, totals};
pub use fetch::{TradePage, fetch_chain, fetch_trades};
pub use types::{Chain, OptionRow, OptionTrade, Venue};
