// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Exchange-facing pieces that do not need a network: fee model, Hyperliquid
//! price/size rounding and a paper executor. A live executor implements the
//! same [`Executor`] trait; KRONOS ships one in the kronos-hyperliquid crate,
//! outside this crate.

use serde::{Deserialize, Serialize};

/// Hyperliquid perps allow at most this many price decimals minus `szDecimals`.
pub const PERP_MAX_DECIMALS: i32 = 6;
/// Hyperliquid prices may carry at most 5 significant figures (integers excepted).
pub const MAX_SIG_FIGS: i32 = 5;

/// Fees as fractions of notional. Defaults: Hyperliquid perps base tier
/// (0.045% taker, 0.015% maker, checked 2026-11-25).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeeModel {
    pub taker: f64,
    pub maker: f64,
}

impl Default for FeeModel {
    fn default() -> Self {
        Self {
            taker: 0.000_45,
            maker: 0.000_15,
        }
    }
}

fn round_to(x: f64, decimals: i32) -> f64 {
    let m = 10f64.powi(decimals);
    (x * m).round() / m
}

/// Rounds a perp price to what Hyperliquid accepts for an asset with `sz_decimals`.
pub fn round_price_perp(px: f64, sz_decimals: u32) -> f64 {
    if !px.is_finite() || px <= 0.0 {
        return f64::NAN;
    }
    if px.fract() == 0.0 {
        return px;
    }
    let magnitude = px.log10().floor() as i32;
    let by_sig = (MAX_SIG_FIGS - 1 - magnitude).max(0);
    let max_dec = (PERP_MAX_DECIMALS - sz_decimals as i32).max(0);
    round_to(px, by_sig.min(max_dec))
}

/// Rounds a size down to the asset's lot (never rounds up past the risk budget).
pub fn round_size(sz: f64, sz_decimals: u32) -> f64 {
    let m = 10f64.powi(sz_decimals as i32);
    let x = sz * m;
    // Snap only true float noise (e.g. 122.99999999999999) to the integer above.
    let near = x.round();
    let lots = if (x - near).abs() <= near.abs() * 1e-12 {
        near
    } else {
        x.floor()
    };
    lots / m
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tif {
    /// Good till cancelled.
    Gtc,
    /// Immediate or cancel (how market orders are sent).
    Ioc,
    /// Add liquidity only (post-only).
    Alo,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrderIntent {
    pub coin: String,
    pub is_buy: bool,
    pub px: f64,
    pub sz: f64,
    pub reduce_only: bool,
    pub tif: Tif,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    pub px: f64,
    pub sz: f64,
    pub fee: f64,
}

pub trait Executor {
    fn place(&mut self, order: &OrderIntent) -> Result<Fill, String>;
    fn is_live(&self) -> bool;
}

/// Fills IOC orders at the given price plus slippage, charges taker fees.
#[derive(Clone, Debug)]
pub struct PaperExecutor {
    pub fees: FeeModel,
    pub slippage_bps: f64,
    pub sz_decimals: u32,
}

impl Executor for PaperExecutor {
    fn place(&mut self, o: &OrderIntent) -> Result<Fill, String> {
        if !(o.px > 0.0 && o.sz > 0.0) {
            return Err("price and size must be positive".into());
        }
        let sz = round_size(o.sz, self.sz_decimals);
        if sz <= 0.0 {
            return Err("size rounds to zero at this lot size".into());
        }
        let slip = self.slippage_bps / 10_000.0;
        let raw = if o.is_buy {
            o.px * (1.0 + slip)
        } else {
            o.px * (1.0 - slip)
        };
        let px = round_price_perp(raw, self.sz_decimals);
        let fee_rate = if o.tif == Tif::Alo {
            self.fees.maker
        } else {
            self.fees.taker
        };
        Ok(Fill {
            px,
            sz,
            fee: px * sz * fee_rate,
        })
    }

    fn is_live(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_rounding_follows_hyperliquid_rules() {
        assert_eq!(round_price_perp(98_765.43, 5), 98_765.0); // 5 sig figs
        assert_eq!(round_price_perp(123_456.0, 5), 123_456.0); // integers always allowed
        assert_eq!(round_price_perp(1_234.567_8, 0), 1_234.6);
        assert_eq!(round_price_perp(0.001_234_567_8, 0), 0.001_235); // capped at 6 decimals
        assert_eq!(round_price_perp(0.001_234_567_8, 2), 0.0012); // 6 - 2 = 4 decimals
    }

    #[test]
    fn size_rounds_down() {
        assert_eq!(round_size(0.123_99, 3), 0.123);
        assert_eq!(round_size(5.0, 0), 5.0);
        assert_eq!(round_size(0.999_999_999_5, 0), 0.0);
        assert_eq!(round_size(0.123, 3), 0.123);
    }

    #[test]
    fn paper_fill_charges_taker_and_slippage() {
        let mut ex = PaperExecutor {
            fees: FeeModel::default(),
            slippage_bps: 10.0,
            sz_decimals: 2,
        };
        let f = ex
            .place(&OrderIntent {
                coin: "SOL".into(),
                is_buy: true,
                px: 100.0,
                sz: 1.239,
                reduce_only: false,
                tif: Tif::Ioc,
            })
            .unwrap();
        assert_eq!(f.sz, 1.23);
        assert_eq!(f.px, 100.1);
        assert!((f.fee - 100.1 * 1.23 * 0.000_45).abs() < 1e-12);
    }
}
