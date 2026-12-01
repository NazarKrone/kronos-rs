// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Row checks and chain assembly shared by the two venue parsers.

use std::collections::{HashMap, HashSet};

use crate::error::{OptionsError, Result};
use crate::fetch::MAX_COIN_CHARS;
use crate::json::{median, positive};
use crate::symbol::Instrument;
use crate::types::{Chain, OptionRow, OptionTrade, Venue};

/// Highest mark iv accepted, as a decimal (10.0 = 1000% a year). No
/// captured row came near it (the highest was 1.78 on Bybit SOL and 158.2%
/// on Deribit USDC ETH); it only stops broken values.
pub const MAX_IV_DECIMAL: f64 = 10.0;
/// Lowest mark iv accepted, as a decimal (0.05 = 5% a year). The lowest in
/// the captures was 0.29 (Deribit TRX_USDC). A lower value most likely means
/// a decimal was sent where percent was due, so the row is skipped.
pub const MIN_IV_DECIMAL: f64 = 0.05;
/// Lowest forward / index ratio accepted. The captures ranged from 0.9994
/// to 1.0415; outside 0.5 to 2 a price is taken to be in the wrong unit.
pub const MIN_FORWARD_TO_INDEX: f64 = 0.5;
/// Highest forward / index ratio accepted. See `MIN_FORWARD_TO_INDEX`.
pub const MAX_FORWARD_TO_INDEX: f64 = 2.0;

/// The fields one chain row supplies, already in crate units.
pub struct Fields {
    pub inst: Option<Instrument>,
    pub oi_coins: Option<f64>,
    /// Decimal iv.
    pub iv: Option<f64>,
    pub forward: Option<f64>,
    pub index: Option<f64>,
}

/// What became of one row of the requested coin.
pub enum Outcome {
    /// Valid row, plus its index price. Open interest may be zero.
    Keep(OptionRow, f64),
    /// Unusable row (missing, bad or out of range field, or expired).
    Skip,
}

/// The coin part of an instrument name: text before the first `-`, without
/// a `_SETTLE` part. Used only to decide which coin a row belongs to.
pub fn name_coin(name: &str) -> &str {
    let head = name.split('-').next().unwrap_or("");
    head.split('_').next().unwrap_or("")
}

/// The coin part of a name when it is 1 to 10 upper-case ASCII letters or
/// digits. `None` means the row's coin cannot be known; such rows are
/// counted as skipped for whichever coin was asked for.
pub fn readable_coin(name: Option<&str>) -> Option<&str> {
    let coin = name_coin(name?);
    let ok = (1..=MAX_COIN_CHARS).contains(&coin.len())
        && coin
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    ok.then_some(coin)
}

/// True when the forward is within the accepted ratio of the index.
fn forward_plausible(forward: f64, index: f64) -> bool {
    let ratio = forward / index;
    (MIN_FORWARD_TO_INDEX..=MAX_FORWARD_TO_INDEX).contains(&ratio)
}

/// Checks one row of the requested coin against the snapshot time.
pub fn classify(f: Fields, time_ms: i64) -> Outcome {
    let (Some(inst), Some(oi), Some(iv), Some(fwd), Some(index)) =
        (f.inst, f.oi_coins, f.iv, f.forward, f.index)
    else {
        return Outcome::Skip;
    };
    let iv_ok = (MIN_IV_DECIMAL..=MAX_IV_DECIMAL).contains(&iv);
    let oi_ok = oi.is_finite() && oi >= 0.0;
    let prices_ok = positive(fwd) && positive(index) && forward_plausible(fwd, index);
    if !iv_ok || !oi_ok || !prices_ok || inst.expiry_ms <= time_ms {
        return Outcome::Skip;
    }
    let row = OptionRow {
        expiry_ms: inst.expiry_ms,
        strike: inst.strike,
        call: inst.call,
        oi_coins: oi,
        iv,
        forward: fwd,
    };
    Outcome::Keep(row, index)
}

/// One instrument: expiry in ms, strike bits, call flag.
type Key = (i64, u64, bool);

fn key(r: &OptionRow) -> Key {
    (r.expiry_ms, r.strike.to_bits(), r.call)
}

/// Instruments that appear more than once with different values.
fn conflicts(outcomes: &[Outcome]) -> HashSet<Key> {
    let mut first: HashMap<Key, &OptionRow> = HashMap::new();
    let mut bad = HashSet::new();
    for o in outcomes {
        let Outcome::Keep(r, _) = o else { continue };
        match first.get(&key(r)) {
            Some(f) if *f != r => {
                bad.insert(key(r));
            }
            Some(_) => {}
            None => {
                first.insert(key(r), r);
            }
        }
    }
    bad
}

/// Builds the chain. Spot is the median index price over the valid rows.
/// Rows with zero open interest count for spot but are left out of `rows`.
/// An instrument sent twice with equal values is kept once and the repeat
/// is counted in `skipped`; copies that disagree are all dropped and counted.
/// Fails with `NoRows` when the coin has no rows or no valid row at all.
pub fn assemble(venue: Venue, coin: &str, time_ms: i64, outcomes: Vec<Outcome>) -> Result<Chain> {
    if outcomes.is_empty() {
        return Err(OptionsError::NoRows(coin.to_string()));
    }
    let bad = conflicts(&outcomes);
    let mut seen = HashSet::new();
    let (mut rows, mut index, mut skipped) = (Vec::new(), Vec::new(), 0);
    for o in outcomes {
        let Outcome::Keep(r, i) = o else {
            skipped += 1;
            continue;
        };
        if bad.contains(&key(&r)) || !seen.insert(key(&r)) {
            skipped += 1;
            continue;
        }
        index.push(i);
        if r.oi_coins > 0.0 {
            rows.push(r);
        }
    }
    let spot = median(&index)
        .ok_or_else(|| OptionsError::NoRows(format!("{coin}: all {skipped} rows unusable")))?;
    Ok(Chain {
        venue,
        coin: coin.to_string(),
        time_ms,
        spot,
        rows,
        skipped,
    })
}

/// Keeps the first trade of each id. Returns the trades and the number of
/// repeats dropped.
pub fn dedup_trades(trades: Vec<OptionTrade>) -> (Vec<OptionTrade>, usize) {
    let total = trades.len();
    let mut seen = HashSet::new();
    let kept: Vec<OptionTrade> = trades
        .into_iter()
        .filter(|t| seen.insert(t.id.clone()))
        .collect();
    let repeats = total - kept.len();
    (kept, repeats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coin_part_of_names() {
        assert_eq!(name_coin("BTC-1DEC26-57000-C-USDT"), "BTC");
        assert_eq!(name_coin("SOL_USDC-2DEC26-78-C"), "SOL");
        assert_eq!(name_coin(""), "");
        assert_eq!(name_coin("_X"), "");
        assert_eq!(readable_coin(Some("SOL_USDC-2DEC26-78-C")), Some("SOL"));
        assert_eq!(readable_coin(Some("btc-1DEC26-1-C")), None);
        assert_eq!(readable_coin(Some("")), None);
        assert_eq!(readable_coin(None), None);
    }

    #[test]
    fn all_skipped_is_no_rows() {
        let r = assemble(Venue::Bybit, "BTC", 0, vec![Outcome::Skip, Outcome::Skip]);
        assert!(matches!(r, Err(OptionsError::NoRows(m)) if m.contains("2 rows")));
    }
}
