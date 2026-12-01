// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The one error type of the crate.

use thiserror::Error;

/// Why a fetch or a parse failed as a whole. Single bad rows never cause this;
/// they are skipped and counted instead.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum OptionsError {
    /// The response is not the JSON shape the exchange documents.
    #[error("bad response envelope: {0}")]
    BadEnvelope(String),
    /// The exchange answered with an error code.
    #[error("exchange error {code}: {message}")]
    Exchange { code: i64, message: String },
    /// The response holds no option rows for the coin.
    #[error("no option rows for {0}")]
    NoRows(String),
    /// The coin name is not 1 to 10 ASCII letters or digits.
    #[error("bad coin name: {0:?}")]
    BadCoin(String),
    /// The HTTP request failed or returned a non-success status.
    #[error("http: {0}")]
    Http(String),
    /// The response or the row list is above the named cap.
    #[error("response too large: {0}")]
    TooLarge(String),
}

/// Short form for results of this crate.
pub type Result<T> = std::result::Result<T, OptionsError>;
