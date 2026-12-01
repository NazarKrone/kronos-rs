// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The key that tells whether the cached Monte Carlo run is still valid.

use kronos_backtest::{Trade, montecarlo::McConfig};

/// What the cached Monte Carlo run was computed from.
#[derive(PartialEq)]
pub(crate) struct McKey {
    pub(crate) trades: usize,
    pub(crate) net_pnl: u64,
    pub(crate) start_equity: u64,
    pub(crate) cfg: McConfig,
    pub(crate) fingerprint: u64,
    pub(crate) bt_from: usize,
    pub(crate) coin: String,
    pub(crate) interval: String,
}

/// Cheap order-sensitive hash of a trade list (pnl bits and entry bar of each trade).
pub(crate) fn trades_fingerprint(trades: &[Trade]) -> u64 {
    trades.iter().fold(0xcbf2_9ce4_8422_2325, |h, t| {
        let h = (h ^ t.pnl.to_bits()).wrapping_mul(0x0000_0100_0000_01b3);
        (h ^ t.entry_idx as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kronos_backtest::ExitReason;
    use kronos_core::Side;

    fn trade(pnl: f64, entry_idx: usize) -> Trade {
        Trade {
            side: Side::Long,
            signal_idx: entry_idx,
            entry_idx,
            exit_idx: entry_idx + 1,
            entry_px: 100.0,
            exit_px: 101.0,
            qty: 1.0,
            fees: 0.0,
            funding: 0.0,
            pnl,
            r: 1.0,
            reason: ExitReason::Target,
        }
    }

    #[test]
    fn fingerprint_tracks_content_and_order() {
        let a = vec![trade(5.0, 1), trade(-2.0, 7)];
        assert_eq!(trades_fingerprint(&a), trades_fingerprint(&a.clone()));
        let rev = vec![a[1].clone(), a[0].clone()];
        assert_ne!(trades_fingerprint(&a), trades_fingerprint(&rev));
        // Same count and same net pnl, different trades.
        let other = vec![trade(3.0, 1), trade(0.0, 7)];
        assert_ne!(trades_fingerprint(&a), trades_fingerprint(&other));
        let moved = vec![trade(5.0, 2), trade(-2.0, 7)];
        assert_ne!(trades_fingerprint(&a), trades_fingerprint(&moved));
    }
}
