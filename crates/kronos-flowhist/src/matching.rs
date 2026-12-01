// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Lines flow candles up with the app's own candles by open time.

use crate::types::FlowCandle;

/// For each of the app's candle open times in ms, the taker buy and taker
/// sell volume in coins of the flow candle with exactly that open time, or
/// `None` when there is none. Both inputs must be in ascending open time.
/// Runs in O(n + m).
pub fn splits(opens_ms: &[i64], flow: &[FlowCandle]) -> Vec<Option<(f64, f64)>> {
    let mut out = Vec::with_capacity(opens_ms.len());
    let mut j = 0;
    for &open in opens_ms {
        while flow.get(j).is_some_and(|c| c.open_ms < open) {
            j += 1;
        }
        let hit = flow
            .get(j)
            .filter(|c| c.open_ms == open)
            .map(|c| (c.buy_coins, c.sell_coins));
        out.push(hit);
    }
    out
}
