// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Weekly candles built from daily ones, so they open when the app's
//! weekly candles open (Thursday 00:00 UTC) instead of Binance's Monday.

use crate::symbol::DAY_MS;
use crate::types::{FlowCandle, History};

/// Days summed into one week.
pub const DAYS_PER_WEEK: usize = 7;

/// For each weekly open time in ms, the sum of the daily candle that opens
/// at it and the daily candles of the six following UTC days. The close
/// time is the seventh day's close time. A week with any day missing is
/// left out, never filled. `daily` must be in ascending open time.
pub fn weekly_from_daily(daily: &[FlowCandle], week_opens_ms: &[i64]) -> Vec<FlowCandle> {
    week_opens_ms
        .iter()
        .filter_map(|&open_ms| one_week(daily, open_ms))
        .collect()
}

fn one_week(daily: &[FlowCandle], open_ms: i64) -> Option<FlowCandle> {
    let mut week = FlowCandle {
        open_ms,
        close_ms: open_ms,
        volume_coins: 0.0,
        buy_coins: 0.0,
        sell_coins: 0.0,
    };
    for day in 0..DAYS_PER_WEEK as i64 {
        let day_open = open_ms.checked_add(day.checked_mul(DAY_MS)?)?;
        let d = find_open(daily, day_open)?;
        week.close_ms = d.close_ms;
        week.volume_coins += d.volume_coins;
        week.buy_coins += d.buy_coins;
        week.sell_coins += d.sell_coins;
    }
    Some(week)
}

fn find_open(daily: &[FlowCandle], open_ms: i64) -> Option<&FlowCandle> {
    let i = daily.binary_search_by_key(&open_ms, |c| c.open_ms).ok()?;
    daily.get(i)
}

/// A daily history turned into a weekly one on the given weekly opens.
/// The skipped count, the partial flag and the stop error are kept.
pub fn weekly_history(daily: History, week_opens_ms: &[i64]) -> History {
    History {
        candles: weekly_from_daily(&daily.candles, week_opens_ms),
        skipped: daily.skipped,
        partial: daily.partial,
        stop_error: daily.stop_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflowing_week_is_left_out() {
        let day = FlowCandle {
            open_ms: i64::MAX - 1,
            close_ms: i64::MAX,
            volume_coins: 1.0,
            buy_coins: 1.0,
            sell_coins: 0.0,
        };
        assert!(weekly_from_daily(&[day], &[i64::MAX - 1]).is_empty());
    }
}
