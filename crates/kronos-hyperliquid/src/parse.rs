// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Parsers of the info answers. Hyperliquid sends numbers as strings; a value
//! that does not parse to a finite number is left out, never guessed.

use std::collections::HashMap;

use serde::Deserialize;

use crate::address::Address;
use crate::error::HlError;
use crate::info::{AssetInfo, AssetTable, Role};
use crate::network::Network;

/// A finite number from Hyperliquid's string form.
pub(crate) fn num(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|x| x.is_finite())
}

fn shape(what: &str) -> HlError {
    HlError::Shape(what.to_string())
}

#[derive(Deserialize)]
struct MetaWire {
    universe: Vec<AssetWire>,
}

#[derive(Deserialize)]
struct AssetWire {
    name: String,
    #[serde(rename = "szDecimals")]
    sz_decimals: u32,
    #[serde(rename = "isDelisted", default)]
    is_delisted: bool,
}

/// The asset list; an asset's index is its position, delisted rows included.
pub(crate) fn parse_meta(json: &str, network: Network) -> Result<AssetTable, HlError> {
    let wire: MetaWire = serde_json::from_str(json).map_err(|_| shape("the asset list"))?;
    let assets = wire
        .universe
        .into_iter()
        .enumerate()
        .map(|(i, a)| AssetInfo {
            name: a.name,
            index: i as u32,
            sz_decimals: a.sz_decimals,
            delisted: a.is_delisted,
        })
        .collect();
    Ok(AssetTable::from_assets(network, assets))
}

/// Mid prices by coin; entries that do not parse are left out.
pub(crate) fn parse_mids(json: &str) -> Result<HashMap<String, f64>, HlError> {
    let wire: HashMap<String, String> =
        serde_json::from_str(json).map_err(|_| shape("the price list"))?;
    Ok(wire
        .into_iter()
        .filter_map(|(coin, v)| num(&v).map(|x| (coin, x)))
        .collect())
}

#[derive(Deserialize)]
struct RoleWire {
    role: String,
    data: Option<RoleData>,
}

#[derive(Deserialize)]
struct RoleData {
    user: Option<String>,
}

pub(crate) fn parse_role(json: &str) -> Result<Role, HlError> {
    let wire: RoleWire = serde_json::from_str(json).map_err(|_| shape("the userRole answer"))?;
    Ok(match wire.role.as_str() {
        "agent" => {
            let user = wire.data.and_then(|d| d.user).unwrap_or_default();
            let user =
                Address::parse(&user).map_err(|_| shape("the account address in userRole"))?;
            Role::Agent { user }
        }
        "missing" => Role::Missing,
        "user" => Role::User,
        "vault" => Role::Vault,
        "subAccount" => Role::SubAccount,
        other => Role::Other(other.to_string()),
    })
}

#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;
