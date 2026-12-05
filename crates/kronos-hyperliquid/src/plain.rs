// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! What happened to an order, in plain words. The kind decides what the
//! terminal does next; the text goes on screen and in the log. No text ever
//! holds a key, a request body or a signature.

use crate::network::Network;

/// Characters of Hyperliquid's own text kept when no rule matches it.
const QUOTE_CHARS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceKind {
    /// Refused before the POST to /exchange began; nothing can have filled.
    NotSent,
    /// Hyperliquid answered with a clear no; nothing filled.
    Refused,
    /// A clear no that means stop: unknown API wallet, no deposit, an order
    /// left resting.
    Fatal,
    /// Anything after the POST began that is not a parsed answer.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaceError {
    pub kind: PlaceKind,
    pub text: String,
}

impl PlaceError {
    pub fn new(kind: PlaceKind, text: impl Into<String>) -> Self {
        PlaceError {
            kind,
            text: text.into(),
        }
    }
}

/// Reads Hyperliquid's raw refusal text (never KRONOS's own words).
pub fn order_error(hl_text: &str, network: Network) -> PlaceError {
    use PlaceKind::{Fatal, Refused};
    let net = network.name();
    let rules: [(&str, PlaceKind, String); 8] = [
        (
            "minimum value of $10",
            Refused,
            "Hyperliquid refuses orders worth less than $10. Raise Max order.".into(),
        ),
        (
            "Insufficient margin",
            Refused,
            "The account does not have enough free margin for this order.".into(),
        ),
        (
            "could not immediately match",
            Refused,
            "Nothing was on offer within 0.5% of the price, so nothing filled and no position opened.".into(),
        ),
        (
            "divisible by tick size",
            Refused,
            "Hyperliquid refused the price format, so nothing filled. Please report this as a KRONOS bug.".into(),
        ),
        (
            "too far from oracle",
            Refused,
            "The price was too far from Hyperliquid's reference price, so nothing filled.".into(),
        ),
        (
            "away from the reference price",
            Refused,
            "The price was too far from Hyperliquid's reference price, so nothing filled.".into(),
        ),
        (
            "does not exist",
            Fatal,
            format!("Hyperliquid does not know this API wallet on {net}. Make it on the same network, and check that the account holds money there."),
        ),
        (
            "Must deposit before performing actions",
            Fatal,
            format!("The account has no deposit on {net} yet."),
        ),
    ];
    for (needle, kind, text) in rules {
        if hl_text.contains(needle) {
            return PlaceError::new(kind, text);
        }
    }
    let quote: String = hl_text.chars().take(QUOTE_CHARS).collect();
    PlaceError::new(Refused, format!("Hyperliquid said: {quote}"))
}
