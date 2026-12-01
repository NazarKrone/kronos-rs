// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};

/// Hard limits applied before any order is built. Fractions are of equity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiskPolicy {
    /// Equity lost if the stop is hit, e.g. 0.005 = 0.5%.
    pub risk_per_trade: f64,
    pub max_leverage: f64,
    pub max_notional_usd: f64,
    /// No new entries for the rest of the UTC day after losing this fraction.
    pub daily_loss_stop: f64,
    /// Bars to wait after a trade closes before the next entry.
    pub cooldown_bars: usize,
}

impl Default for RiskPolicy {
    fn default() -> Self {
        Self {
            risk_per_trade: 0.005,
            max_leverage: 3.0,
            max_notional_usd: 5_000.0,
            daily_loss_stop: 0.03,
            cooldown_bars: 3,
        }
    }
}

impl RiskPolicy {
    pub fn validate(&self) -> Result<(), String> {
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && v > lo && v <= hi;
        if !ok(self.risk_per_trade, 0.0, 0.05) {
            return Err("risk_per_trade must be in (0, 0.05]".into());
        }
        if !ok(self.max_leverage, 0.0, 50.0) {
            return Err("max_leverage must be in (0, 50]".into());
        }
        if !ok(self.max_notional_usd, 0.0, f64::MAX) {
            return Err("max_notional_usd must be positive".into());
        }
        if !ok(self.daily_loss_stop, 0.0, 1.0) {
            return Err("daily_loss_stop must be in (0, 1]".into());
        }
        if self.cooldown_bars > MAX_COOLDOWN_BARS {
            return Err(format!("cooldown_bars must be at most {MAX_COOLDOWN_BARS}"));
        }
        Ok(())
    }
}

/// Largest accepted cooldown, in bars.
pub const MAX_COOLDOWN_BARS: usize = 100_000;

/// Position size in base units so that hitting `stop` loses `risk_per_trade` of
/// equity including costs, capped by leverage and the notional ceiling.
/// `cost_rate` is fees plus slippage per side as a fraction (0.00065 = 6.5 bps).
/// Zero means "do not trade".
pub fn size_position(equity: f64, entry: f64, stop: f64, cost_rate: f64, risk: &RiskPolicy) -> f64 {
    let dist = (entry - stop).abs() + cost_rate.max(0.0) * (entry + stop);
    if !(equity > 0.0 && entry > 0.0 && dist > 0.0 && dist.is_finite()) {
        return 0.0;
    }
    let by_risk = equity * risk.risk_per_trade / dist;
    let cap_notional = (equity * risk.max_leverage).min(risk.max_notional_usd);
    by_risk.min(cap_notional / entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huge_cooldown_is_rejected() {
        let with = |cooldown_bars: usize| RiskPolicy {
            cooldown_bars,
            ..RiskPolicy::default()
        };
        assert!(with(usize::MAX).validate().is_err());
        assert!(with(100_000).validate().is_ok());
    }

    #[test]
    fn risk_sized_then_capped() {
        let r = RiskPolicy {
            risk_per_trade: 0.01,
            max_leverage: 2.0,
            max_notional_usd: 1e9,
            daily_loss_stop: 0.05,
            cooldown_bars: 0,
        };
        // $10k equity, 1% risk = $100, $1 stop distance => 100 units, but 2x cap => $20k / $100 = 200 units.
        assert_eq!(size_position(10_000.0, 100.0, 99.0, 0.0, &r), 100.0);
        // Tight $0.10 stop => 1000 units by risk, capped to 200 by leverage.
        assert_eq!(size_position(10_000.0, 100.0, 99.9, 0.0, &r), 200.0);
        assert_eq!(size_position(10_000.0, 100.0, 100.0, 0.0, &r), 0.0);
        // With 0.05% per side, the $100 budget must cover $1 + $0.0995 per unit.
        let q = size_position(10_000.0, 100.0, 99.0, 0.0005, &r);
        assert!((q * (1.0 + 0.0005 * 199.0) - 100.0).abs() < 1e-9);
    }
}
