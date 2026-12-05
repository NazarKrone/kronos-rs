// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The live executor: one capped IOC order per call, signed with the API
//! wallet key and sent to /exchange. Every check runs before the POST, so a
//! refusal before it means nothing was sent. After the POST began, anything
//! but a clear answer is `Unknown`: the order may have filled.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use kronos_core::exchange::{Executor, Fill, OrderIntent, Tif, round_price_perp, round_size};
use serde::Serialize;
use serde_json::Value;

use crate::error::HlError;
use crate::info::{AssetInfo, AssetTable, Info};
use crate::network::{Endpoint, Network, post_json};
use crate::parse::num;
use crate::plain::{PlaceError, PlaceKind, order_error};
use crate::sign::{AgentKey, NonceClock, SigWire, sign_l1_action};
use crate::wire::{Limit, OrderAction, OrderType, OrderWire, float_to_wire};

/// Hyperliquid's documented minimum order value, in dollars.
pub const MIN_ORDER_USD: f64 = 10.0;
/// The cap can never be set above this, in dollars.
pub const MAX_ORDER_CEILING_USD: f64 = 10_000.0;
/// The IOC limit price is the fresh mid plus or minus this share.
pub const IOC_BAND: f64 = 0.005;
/// Taker fee used for the `Fill.fee` estimate only.
pub const TAKER_FEE_EST: f64 = 0.000_45;
/// Float slack on the cap check.
const CAP_SLACK: f64 = 1e-9;
/// HTTP answers that mean the request was turned away before any order was
/// read. Every other 4xx (408, 409, 425, 499, ...) can come from a proxy
/// after the request went through, so it stays Unknown.
const REFUSED_STATUSES: [u16; 7] = [400, 401, 403, 404, 413, 415, 422];

/// The /exchange body. The struct fixes the key order of the python SDK.
#[derive(Serialize)]
struct ExchangeRequest<'a> {
    action: &'a OrderAction,
    nonce: u64,
    signature: SigWire,
    #[serde(rename = "vaultAddress")]
    vault_address: Option<String>,
    #[serde(rename = "expiresAfter")]
    expires_after: Option<u64>,
}

pub struct LiveExecutor {
    ep: Endpoint,
    key: Arc<AgentKey>,
    assets: Arc<AssetTable>,
    max_order_usd: f64,
    nonce: Arc<NonceClock>,
    clock: fn() -> u64,
}

/// The system time in ms; a clock before 1970 gives 0 (the nonce still rises).
fn system_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The highest price an IOC order can fill at: the limit for a buy; for a
/// sell, which fills at its limit or higher, the mid plus the band.
pub(crate) fn worst_fill_price(is_buy: bool, limit: f64, mid: f64) -> f64 {
    if is_buy {
        limit
    } else {
        limit.max(mid * (1.0 + IOC_BAND))
    }
}

fn not_sent(text: impl Into<String>) -> PlaceError {
    PlaceError::new(PlaceKind::NotSent, text)
}

fn unknown(detail: &str) -> PlaceError {
    let detail = detail.trim_end_matches('.');
    PlaceError::new(
        PlaceKind::Unknown,
        format!(
            "No clear answer from Hyperliquid ({detail}). The order may have filled: check your fills on Hyperliquid before you arm again."
        ),
    )
}

const UNREADABLE: &str = "the answer could not be read";

impl LiveExecutor {
    /// Refuses (`NotSent`) a cap that is not finite, under the $10 minimum or
    /// over the ceiling, and an asset table of another network.
    pub fn new(
        network: Network,
        key: Arc<AgentKey>,
        assets: Arc<AssetTable>,
        max_order_usd: f64,
        nonce: Arc<NonceClock>,
    ) -> Result<Self, PlaceError> {
        Self::build(
            Endpoint::new(network),
            key,
            assets,
            max_order_usd,
            nonce,
            system_ms,
        )
    }

    #[cfg(test)]
    pub(crate) fn with_endpoint(
        ep: Endpoint,
        key: Arc<AgentKey>,
        assets: Arc<AssetTable>,
        max_order_usd: f64,
        nonce: Arc<NonceClock>,
        clock: fn() -> u64,
    ) -> Result<Self, PlaceError> {
        Self::build(ep, key, assets, max_order_usd, nonce, clock)
    }

    fn build(
        ep: Endpoint,
        key: Arc<AgentKey>,
        assets: Arc<AssetTable>,
        max_order_usd: f64,
        nonce: Arc<NonceClock>,
        clock: fn() -> u64,
    ) -> Result<Self, PlaceError> {
        let in_range = (MIN_ORDER_USD..=MAX_ORDER_CEILING_USD).contains(&max_order_usd);
        if !max_order_usd.is_finite() || !in_range {
            return Err(not_sent(format!(
                "Max order must be between ${MIN_ORDER_USD:.0} and ${MAX_ORDER_CEILING_USD:.0}."
            )));
        }
        if assets.network != ep.network() {
            return Err(not_sent("The asset list belongs to the other network."));
        }
        Ok(LiveExecutor {
            ep,
            key,
            assets,
            max_order_usd,
            nonce,
            clock,
        })
    }

    fn network(&self) -> Network {
        self.ep.network()
    }

    /// Sends one IOC order, cut to the cap. The typed path the terminal uses.
    pub fn send(&mut self, o: &OrderIntent) -> Result<Fill, PlaceError> {
        let (action, sz) = self.prepare(o)?;
        let nonce = self.nonce.next((self.clock)());
        let sig = sign_l1_action(&self.key, &action, nonce, self.network())
            .map_err(|e| not_sent(e.to_string()))?;
        let body = serde_json::to_string(&ExchangeRequest {
            action: &action,
            nonce,
            signature: sig.wire(),
            vault_address: None,
            expires_after: None,
        })
        .map_err(|_| not_sent("KRONOS could not write the order."))?;
        match post_json(&self.ep, "/exchange", &body) {
            Ok(answer) => self.read_answer(&answer, sz),
            Err(e) => Err(self.transport_error(e)),
        }
    }

    /// Steps 1 to 7: checks, the fresh price, the capped size and the action.
    /// Every failure here is `NotSent`.
    fn prepare(&self, o: &OrderIntent) -> Result<(OrderAction, f64), PlaceError> {
        let positive = |x: f64| x.is_finite() && x > 0.0;
        if !positive(o.px) || !positive(o.sz) || o.tif != Tif::Ioc {
            return Err(not_sent(
                "KRONOS sends only immediate orders with a positive price and size.",
            ));
        }
        let asset = self.asset(&o.coin)?;
        let (limit, mid) = self.limit_price(&o.coin, o.is_buy, asset.sz_decimals)?;
        let worst = worst_fill_price(o.is_buy, limit, mid);
        let sz = self.capped_size(&o.coin, o.sz, limit, worst, asset.sz_decimals)?;
        let wire = |x: f64| float_to_wire(x).map_err(|e| not_sent(e.to_string()));
        let order = OrderWire {
            a: asset.index,
            b: o.is_buy,
            p: wire(limit)?,
            s: wire(sz)?,
            r: o.reduce_only,
            t: OrderType {
                limit: Limit { tif: "Ioc" },
            },
            c: None,
        };
        let action = OrderAction {
            kind: "order",
            orders: vec![order],
            grouping: "na",
        };
        Ok((action, sz))
    }

    fn asset(&self, coin: &str) -> Result<AssetInfo, PlaceError> {
        let net = self.network().name();
        match self.assets.get(coin) {
            None => Err(not_sent(format!("{coin} is not listed on {net}."))),
            Some(a) if a.delisted => Err(not_sent(format!("{coin} is delisted on {net}."))),
            Some(a) => Ok(a.clone()),
        }
    }

    /// The fresh mid moved by the IOC band, rounded to Hyperliquid's price
    /// rules, returned with the mid itself.
    fn limit_price(
        &self,
        coin: &str,
        is_buy: bool,
        sz_decimals: u32,
    ) -> Result<(f64, f64), PlaceError> {
        let mid = Info::with_endpoint(self.ep.clone())
            .mids()
            .ok()
            .and_then(|m| m.get(coin).copied())
            .ok_or_else(|| not_sent(format!("Hyperliquid gave no price for {coin}.")))?;
        let band = if is_buy {
            1.0 + IOC_BAND
        } else {
            1.0 - IOC_BAND
        };
        let limit = round_price_perp(mid * band, sz_decimals);
        if !limit.is_finite() || limit <= 0.0 {
            return Err(not_sent(format!(
                "Hyperliquid gave no usable price for {coin}."
            )));
        }
        Ok((limit, mid))
    }

    /// The size cut to the cap at the worst fill price, rounded down to a lot,
    /// between $10 (at the limit) and the cap (at the worst fill price).
    fn capped_size(
        &self,
        coin: &str,
        want: f64,
        limit: f64,
        worst: f64,
        szd: u32,
    ) -> Result<f64, PlaceError> {
        let cap = self.max_order_usd;
        let sz = round_size(want.min(cap / worst), szd);
        if sz <= 0.0 || !sz.is_finite() {
            return Err(not_sent(format!(
                "Max order ${cap:.0} is less than one lot of {coin}."
            )));
        }
        if sz * worst > cap * (1.0 + CAP_SLACK) {
            return Err(not_sent("KRONOS stopped an order above Max order."));
        }
        let notional = sz * limit;
        if notional < MIN_ORDER_USD {
            return Err(not_sent(format!(
                "The order would be worth ${notional:.2}, under Hyperliquid's $10 minimum. Raise Max order or the strategy's Risk."
            )));
        }
        Ok(sz)
    }

    fn transport_error(&self, e: HlError) -> PlaceError {
        match e {
            HlError::NotReached(d) => not_sent(format!(
                "Could not reach Hyperliquid, so no order went out: {d}."
            )),
            HlError::RateLimited => PlaceError::new(
                PlaceKind::Refused,
                "Hyperliquid says too many requests, so the order was not taken.",
            ),
            HlError::Http { status, .. } if REFUSED_STATUSES.contains(&status) => PlaceError::new(
                PlaceKind::Refused,
                format!("Hyperliquid refused the request (HTTP {status}), so nothing filled."),
            ),
            other => unknown(&other.to_string()),
        }
    }

    /// Maps a 200 answer: a fill, a clear no, a resting order or Unknown.
    fn read_answer(&self, answer: &str, sent_sz: f64) -> Result<Fill, PlaceError> {
        let Ok(v) = serde_json::from_str::<Value>(answer) else {
            return Err(unknown(UNREADABLE));
        };
        let net = self.network();
        match v.get("status").and_then(Value::as_str) {
            Some("err") => match v.get("response").and_then(Value::as_str) {
                Some(s) => Err(order_error(s, net)),
                None => Err(unknown(UNREADABLE)),
            },
            Some("ok") => {
                let first = v
                    .pointer("/response/data/statuses")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first());
                match first {
                    Some(st) => read_status(st, sent_sz, net),
                    None => Err(unknown(UNREADABLE)),
                }
            }
            _ => Err(unknown(UNREADABLE)),
        }
    }
}

/// One entry of `statuses`: filled, resting or error.
fn read_status(st: &Value, sent_sz: f64, net: Network) -> Result<Fill, PlaceError> {
    if let Some(f) = st.get("filled") {
        let field = |k: &str| f.get(k).and_then(Value::as_str).and_then(num);
        return match (field("totalSz"), field("avgPx")) {
            (Some(sz), Some(px)) if sz > 0.0 && sz <= sent_sz * (1.0 + CAP_SLACK) && px > 0.0 => {
                Ok(Fill {
                    px,
                    sz,
                    fee: px * sz * TAKER_FEE_EST,
                })
            }
            _ => Err(unknown(UNREADABLE)),
        };
    }
    if let Some(r) = st.get("resting") {
        let oid = r.get("oid").map_or("unknown".to_string(), Value::to_string);
        return Err(PlaceError::new(
            PlaceKind::Fatal,
            format!(
                "The order is resting on the book as order {oid}. KRONOS only sends orders that fill at once, so cancel it on Hyperliquid."
            ),
        ));
    }
    match st.get("error").and_then(Value::as_str) {
        Some(s) => Err(order_error(s, net)),
        None => Err(unknown(UNREADABLE)),
    }
}

impl Executor for LiveExecutor {
    fn place(&mut self, o: &OrderIntent) -> Result<Fill, String> {
        self.send(o).map_err(|e| e.text)
    }

    fn is_live(&self) -> bool {
        true
    }
}

#[cfg(test)]
#[path = "exec_tests.rs"]
mod tests;
