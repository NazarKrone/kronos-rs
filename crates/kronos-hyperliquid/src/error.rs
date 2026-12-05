// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The one error type of the crate. Every message is a plain sentence that
//! can go on screen as it is. None of them repeats what the user typed, and
//! none holds the body of a request.

use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq)]
pub enum HlError {
    #[error(
        "That is not a Hyperliquid address. It is 0x followed by 40 characters, each 0 to 9 or a to f."
    )]
    BadAddress,
    /// Never carries any part of what was pasted.
    #[error(
        "That is not an API wallet key. A key is 64 characters, each 0 to 9 or a to f, with or without 0x in front."
    )]
    BadKey,
    /// Nothing left this computer: no connection was made.
    #[error("Could not reach Hyperliquid: {0}.")]
    NotReached(String),
    /// The connection broke after it was made, so the request may have arrived.
    #[error("The connection to Hyperliquid broke: {0}.")]
    Network(String),
    #[error("Hyperliquid says too many requests. Wait a minute and try again.")]
    RateLimited,
    /// Any status but 200 and 429, with the start of the answer's body.
    #[error("Hyperliquid answered HTTP {status}: {snippet}")]
    Http { status: u16, snippet: String },
    #[error("Hyperliquid's answer had an unexpected shape: {0}.")]
    Shape(String),
}
