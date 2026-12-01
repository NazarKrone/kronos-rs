// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The one error type of the crate.

use thiserror::Error;

/// Why a fetch or a parse failed as a whole. Single bad rows never cause this;
/// they are skipped and counted instead.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum FlowError {
    /// The coin name is not one this crate can turn into a symbol.
    #[error("bad coin name: {0:?}")]
    BadCoin(String),
    /// An interval, page size or end time given by the caller is not accepted.
    #[error("bad argument: {0}")]
    BadArgument(String),
    /// The exchange does not list the symbol (code -1121).
    #[error("symbol not listed: {0}")]
    NotListed(String),
    /// The exchange answered with another error code.
    #[error("exchange error {code}: {message}")]
    Exchange { code: i64, message: String },
    /// HTTP 429 (slow down) or HTTP 418 (`banned` is true: the IP is
    /// blocked for a while). `retry_after_s` is the Retry-After header in
    /// seconds, when it was sent and readable.
    #[error("rate limited (banned: {banned}), retry after {retry_after_s:?} s")]
    RateLimited {
        retry_after_s: Option<u64>,
        banned: bool,
    },
    /// The HTTP request failed or returned a non-success status.
    #[error("http: {0}")]
    Http(String),
    /// The response or its row list is above the named cap.
    #[error("response too large: {0}")]
    TooLarge(String),
    /// The response is not the JSON shape the exchange documents.
    #[error("bad response shape: {0}")]
    BadShape(String),
}

/// Short form for results of this crate.
pub type Result<T> = std::result::Result<T, FlowError>;
