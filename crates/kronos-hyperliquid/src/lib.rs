// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Hyperliquid orders for KRONOS: an API wallet key, the official signing
//! scheme and a live executor behind the `kronos_core::exchange::Executor`
//! trait. No UI, no async runtime: every call blocks, so callers run it on a
//! worker thread.
//!
//! What is sent where: `POST /info` carries only public data (the API
//! wallet's address, or a request for the asset list or prices). `POST
//! /exchange` carries a signed order. Testnet is the default network;
//! mainnet is used only when a caller picks it. The key never leaves memory:
//! it is not written, logged or shown, and it is wiped when dropped.

pub mod address;
pub mod error;
pub mod exec;
pub mod info;
pub mod network;
mod parse;
pub mod plain;
pub mod sign;
pub mod wire;

#[cfg(test)]
mod mock_server;

#[cfg(test)]
#[path = "fence_tests.rs"]
mod fence_tests;

pub use address::Address;
pub use error::HlError;
pub use exec::{LiveExecutor, MAX_ORDER_CEILING_USD, MIN_ORDER_USD};
pub use info::{AssetInfo, AssetTable, Info, Role};
pub use network::Network;
pub use plain::{PlaceError, PlaceKind};
pub use sign::{AgentKey, NonceClock};
