// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The three public info reads KRONOS needs. None carries the key: the arm
//! check sends only the API wallet's public address.

use std::collections::HashMap;

use serde_json::json;

use crate::address::Address;
use crate::error::HlError;
use crate::network::{Endpoint, Network, post_json};
use crate::parse::{parse_meta, parse_mids, parse_role};

/// One perp asset: its order index is its position in `meta`.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetInfo {
    pub name: String,
    pub index: u32,
    pub sz_decimals: u32,
    pub delisted: bool,
}

/// The perp asset list of one network.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetTable {
    pub network: Network,
    assets: Vec<AssetInfo>,
}

impl AssetTable {
    /// A table from a list, in index order. The app reads its tables from
    /// Hyperliquid with `Info::meta`; this is for fakes in tests.
    pub fn from_assets(network: Network, assets: Vec<AssetInfo>) -> Self {
        AssetTable { network, assets }
    }

    pub fn get(&self, coin: &str) -> Option<&AssetInfo> {
        self.assets.iter().find(|a| a.name == coin)
    }

    pub fn len(&self) -> usize {
        self.assets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }
}

/// What Hyperliquid says an address is.
#[derive(Clone, Debug, PartialEq)]
pub enum Role {
    /// No record on this network.
    Missing,
    /// A main wallet, which can withdraw.
    User,
    /// An API wallet that trades for `user`.
    Agent {
        user: Address,
    },
    Vault,
    SubAccount,
    Other(String),
}

pub struct Info {
    ep: Endpoint,
}

impl Info {
    pub fn new(network: Network) -> Self {
        Info {
            ep: Endpoint::new(network),
        }
    }

    pub(crate) fn with_endpoint(ep: Endpoint) -> Self {
        Info { ep }
    }

    fn post(&self, body: serde_json::Value) -> Result<String, HlError> {
        post_json(&self.ep, "/info", &body.to_string())
    }

    /// `userRole` of `user`: is it an API wallet, and of which account.
    pub fn role(&self, user: &Address) -> Result<Role, HlError> {
        parse_role(&self.post(json!({"type": "userRole", "user": user.to_hex()}))?)
    }

    /// The perp asset list, tagged with this network.
    pub fn meta(&self) -> Result<AssetTable, HlError> {
        parse_meta(&self.post(json!({"type": "meta"}))?, self.ep.network())
    }

    /// Mid price of every coin.
    pub fn mids(&self) -> Result<HashMap<String, f64>, HlError> {
        parse_mids(&self.post(json!({"type": "allMids"}))?)
    }
}

#[cfg(test)]
#[path = "info_tests.rs"]
mod tests;
