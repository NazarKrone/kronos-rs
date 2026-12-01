// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Plain data shared by the parsers and the maths.
//!
//! Every number carries its unit in its name or its doc comment. "Quote" means
//! the currency the strike and forward are priced in. That is USDT on Bybit,
//! USDC for Deribit linear options and USD for Deribit inverse options. This
//! crate treats USDT and USDC as one US dollar each.

use serde::{Deserialize, Serialize};

/// The exchange a snapshot or trade came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Venue {
    Bybit,
    Deribit,
}

impl Venue {
    /// Lower-case name, the same as the serde form.
    pub fn name(self) -> &'static str {
        match self {
            Venue::Bybit => "bybit",
            Venue::Deribit => "deribit",
        }
    }

    /// Parses the lower-case name. Anything else is `None`.
    pub fn from_name(raw: &str) -> Option<Venue> {
        match raw {
            "bybit" => Some(Venue::Bybit),
            "deribit" => Some(Venue::Deribit),
            _ => None,
        }
    }
}

/// One option line of a chain snapshot with open interest above zero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionRow {
    /// Expiry, ms since the Unix epoch (08:00:00 UTC on the expiry date).
    pub expiry_ms: i64,
    /// Strike in quote currency per coin.
    pub strike: f64,
    /// True for a call, false for a put.
    pub call: bool,
    /// Open interest in coins of the underlying (the exchange's coin field,
    /// never a contract count; Deribit SOL_USDC has 10 coins per contract).
    pub oi_coins: f64,
    /// Mark implied volatility as a decimal: 0.65 means 65% a year.
    pub iv: f64,
    /// Forward price of this expiry in quote currency per coin.
    pub forward: f64,
}

/// A chain snapshot for one coin on one exchange.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chain {
    pub venue: Venue,
    /// Upper-case coin, for example "BTC".
    pub coin: String,
    /// Exchange time of the snapshot, ms since the Unix epoch.
    pub time_ms: i64,
    /// Spot index price in quote currency per coin (median over the rows).
    pub spot: f64,
    /// Usable rows with open interest above zero.
    pub rows: Vec<OptionRow>,
    /// Rows of this coin that were dropped: a bad or implausible field, an
    /// expired option, an unreadable name or a repeated instrument.
    pub skipped: usize,
}

/// One option trade, already converted to US dollars and coins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionTrade {
    /// Exchange trade id, unique per venue.
    pub id: String,
    /// Trade time, ms since the Unix epoch.
    pub time_ms: i64,
    /// Expiry of the traded option, ms since the Unix epoch.
    pub expiry_ms: i64,
    /// Strike in quote currency per coin.
    pub strike: f64,
    /// True for a call, false for a put.
    pub call: bool,
    /// True when the taker bought, false when the taker sold.
    pub taker_buy: bool,
    /// Premium paid for the whole trade in US dollars. Always above zero.
    pub premium_usd: f64,
    /// Trade size in coins of the underlying.
    pub size_coins: f64,
    /// Spot index price at the trade in US dollars per coin.
    pub index: f64,
    /// True for a block trade.
    pub block: bool,
}
