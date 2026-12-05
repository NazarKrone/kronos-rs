// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The order action in Hyperliquid's wire form. Field order in these structs
//! is the order of the msgpack that is hashed and of the JSON that is sent,
//! copied from the official python SDK: do not reorder.

use serde::Serialize;

use crate::error::HlError;

/// Decimals kept by the wire form of a number.
const WIRE_DECIMALS: usize = 8;
/// Largest change the 8 decimal form may make to a number.
const WIRE_TOLERANCE: f64 = 1e-12;

/// The python SDK's `float_to_wire`: 8 decimals, refused if that changed the
/// value, "-0" written as "0", trailing zeros and a trailing dot removed.
pub fn float_to_wire(x: f64) -> Result<String, HlError> {
    if !x.is_finite() {
        return Err(HlError::Shape(
            "a price or size that is not a number".into(),
        ));
    }
    let fixed = format!("{x:.WIRE_DECIMALS$}");
    let back: f64 = fixed
        .parse()
        .map_err(|_| HlError::Shape("a price or size KRONOS could not write".into()))?;
    if (back - x).abs() >= WIRE_TOLERANCE {
        return Err(HlError::Shape(
            "a price or size with more than 8 decimals".into(),
        ));
    }
    let trimmed = fixed.trim_end_matches('0').trim_end_matches('.');
    Ok(if trimmed == "-0" { "0" } else { trimmed }.to_string())
}

/// `{"type":"order","orders":[..],"grouping":"na"}`
#[derive(Serialize)]
pub struct OrderAction {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub orders: Vec<OrderWire>,
    pub grouping: &'static str,
}

/// One order: asset, is buy, price, size, reduce only, type, client id.
#[derive(Serialize)]
pub struct OrderWire {
    pub a: u32,
    pub b: bool,
    pub p: String,
    pub s: String,
    pub r: bool,
    pub t: OrderType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub c: Option<String>,
}

#[derive(Serialize)]
pub struct OrderType {
    pub limit: Limit,
}

/// "Ioc", "Gtc" or "Alo".
#[derive(Serialize)]
pub struct Limit {
    pub tif: &'static str,
}

#[cfg(test)]
#[path = "wire_tests.rs"]
pub(crate) mod tests;
