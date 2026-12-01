// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Weekly candles from daily ones, on the app's Thursday week.

use kronos_flowhist::error::FlowError;
use kronos_flowhist::symbol::DAY_MS;
use kronos_flowhist::weekly::weekly_history;
use kronos_flowhist::{FlowCandle, History, weekly_from_daily};

/// Thursday 2026-11-26 00:00 UTC.
const THURSDAY_MS: i64 = 1_795_651_200_000;

fn day(open_ms: i64, buy: f64) -> FlowCandle {
    FlowCandle {
        open_ms,
        close_ms: open_ms + DAY_MS - 1,
        volume_coins: buy * 3.0,
        buy_coins: buy,
        sell_coins: buy * 2.0,
    }
}

fn days(start_ms: i64, count: i64) -> Vec<FlowCandle> {
    (0..count)
        .map(|i| day(start_ms + i * DAY_MS, (i + 1) as f64))
        .collect()
}

#[test]
fn thursday_is_a_thursday() {
    // 1970-01-01 was a Thursday, so a Thursday open is a multiple of 7 days.
    assert_eq!(THURSDAY_MS % (7 * DAY_MS), 0);
}

#[test]
fn sums_seven_days_from_a_thursday() {
    let daily = days(THURSDAY_MS - 3 * DAY_MS, 17);
    let weeks = weekly_from_daily(&daily, &[THURSDAY_MS]);
    assert_eq!(weeks.len(), 1);
    let w = weeks[0];
    assert_eq!(w.open_ms, THURSDAY_MS);
    assert_eq!(w.close_ms, THURSDAY_MS + 7 * DAY_MS - 1);
    // Days 4..=10 of the list carry buy 4..=10: sum 49.
    assert_eq!(w.buy_coins, 49.0);
    assert_eq!(w.sell_coins, 98.0);
    assert_eq!(w.volume_coins, 147.0);
}

#[test]
fn leaves_out_a_week_with_a_missing_day() {
    let mut daily = days(THURSDAY_MS - 7 * DAY_MS, 21);
    daily.remove(10); // a day inside the middle week
    let opens = [
        THURSDAY_MS - 7 * DAY_MS,
        THURSDAY_MS,
        THURSDAY_MS + 7 * DAY_MS,
    ];
    let weeks = weekly_from_daily(&daily, &opens);
    assert_eq!(
        weeks.iter().map(|w| w.open_ms).collect::<Vec<_>>(),
        [opens[0], opens[2]]
    );
    // A week whose last day is not there yet (still forming) is left out.
    let short = days(THURSDAY_MS, 6);
    assert!(weekly_from_daily(&short, &[THURSDAY_MS]).is_empty());
    // An open time between two days matches no day.
    assert!(weekly_from_daily(&daily, &[THURSDAY_MS + 1]).is_empty());
    assert!(weekly_from_daily(&[], &[THURSDAY_MS]).is_empty());
}

#[test]
fn history_keeps_counts() {
    let daily = History {
        candles: days(THURSDAY_MS, 14),
        skipped: 4,
        partial: true,
        stop_error: Some(FlowError::Http("x".into())),
    };
    let w = weekly_history(daily, &[THURSDAY_MS, THURSDAY_MS + 7 * DAY_MS]);
    assert_eq!(w.candles.len(), 2);
    assert_eq!((w.skipped, w.partial), (4, true));
    assert_eq!(w.stop_error, Some(FlowError::Http("x".into())));
}
