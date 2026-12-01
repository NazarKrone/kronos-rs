// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Any timestamp below this is almost certainly seconds, not milliseconds
/// (it is September 2001 in ms). Catches the classic "every trade is in 1970" bug.
const MIN_PLAUSIBLE_MS: i64 = 1_000_000_000_000;

/// One closed candle. Order-flow fields are optional: candle-only feeds leave
/// them empty and the nodes that need them emit `NaN` instead of guessing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    /// Open time, Unix milliseconds, UTC.
    pub t_ms: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    /// Base-asset volume.
    pub volume: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buy_volume: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sell_volume: Option<f64>,
    /// USD value of long positions force-closed during the bar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liq_long_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liq_short_usd: Option<f64>,
}

impl Bar {
    pub fn ohlcv(t_ms: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Self {
        Self {
            t_ms,
            open,
            high,
            low,
            close,
            volume,
            buy_volume: None,
            sell_volume: None,
            liq_long_usd: None,
            liq_short_usd: None,
        }
    }

    pub fn validate(&self, index: usize) -> Result<(), CoreError> {
        let bad = |reason: &str| CoreError::BadBar {
            index,
            reason: reason.to_string(),
        };
        let prices = [self.open, self.high, self.low, self.close];
        if prices.iter().any(|p| !p.is_finite() || *p <= 0.0) {
            return Err(bad("price is not a positive finite number"));
        }
        if !self.volume.is_finite() || self.volume < 0.0 {
            return Err(bad("volume is negative or not finite"));
        }
        if self.high < self.open.max(self.close) || self.low > self.open.min(self.close) {
            return Err(bad("high/low do not contain open/close"));
        }
        if self.t_ms < MIN_PLAUSIBLE_MS {
            return Err(bad("timestamp looks like seconds, expected milliseconds"));
        }
        Ok(())
    }
}

/// Checks every bar and that open times strictly increase.
pub fn validate_series(bars: &[Bar]) -> Result<(), CoreError> {
    for (i, bar) in bars.iter().enumerate() {
        bar.validate(i)?;
        if i > 0 && bar.t_ms <= bars[i - 1].t_ms {
            return Err(CoreError::BadBar {
                index: i,
                reason: "timestamps not strictly increasing".into(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_764_000_000_000;

    #[test]
    fn rejects_seconds_timestamps() {
        let bar = Bar::ohlcv(1_764_000_000, 1.0, 1.0, 1.0, 1.0, 0.0);
        assert!(matches!(bar.validate(0), Err(CoreError::BadBar { .. })));
    }

    #[test]
    fn rejects_high_below_close() {
        let bar = Bar::ohlcv(T0, 10.0, 10.5, 9.0, 11.0, 1.0);
        assert!(bar.validate(0).is_err());
    }

    #[test]
    fn rejects_out_of_order_series() {
        let a = Bar::ohlcv(T0 + 60_000, 1.0, 1.0, 1.0, 1.0, 1.0);
        let b = Bar::ohlcv(T0, 1.0, 1.0, 1.0, 1.0, 1.0);
        assert!(validate_series(&[a, b]).is_err());
        assert!(validate_series(&[b, a]).is_ok());
    }
}
