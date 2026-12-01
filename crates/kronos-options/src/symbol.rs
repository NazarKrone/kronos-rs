// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Instrument names to (coin, expiry, strike, call or put).
//!
//! Bybit: `BTC-1DEC26-57000-C-USDT`, the settle suffix is optional.
//! Deribit: `BTC-26MAR27-40000-C` (inverse) and `SOL_USDC-2DEC26-78-C`
//! (linear). Deribit writes a decimal point as `d`: `0d295` is 0.295.
//! Both exchanges expire options at 08:00:00 UTC on the date in the name.

/// A parsed instrument name.
#[derive(Clone, Debug, PartialEq)]
pub struct Instrument {
    /// Upper-case coin, for example "BTC".
    pub coin: String,
    /// Settle currency named in the instrument, for example "USDT" or "USDC".
    /// `None` when the name has none (Deribit inverse options).
    pub settle: Option<String>,
    /// Expiry, ms since the Unix epoch.
    pub expiry_ms: i64,
    /// Strike in quote currency per coin.
    pub strike: f64,
    /// True for a call.
    pub call: bool,
}

const MS_PER_DAY: i64 = 86_400_000;
const MS_PER_HOUR: i64 = 3_600_000;
/// Hour of day (UTC) at which both exchanges expire options.
const EXPIRY_HOUR_UTC: i64 = 8;
/// The two-digit year in a name is read as 2000 plus that year.
const CENTURY: i32 = 2000;
const FIRST_YEAR: i32 = 2000;
const LAST_YEAR: i32 = 2099;
/// Longest coin or settle name accepted.
const MAX_COIN_CHARS: usize = 10;
/// Longest strike text accepted, decimal mark included.
const MAX_STRIKE_CHARS: usize = 12;
const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];
/// Bybit strikes use a dot as decimal mark (none seen in the captures).
const BYBIT_DECIMAL: u8 = b'.';
/// Deribit strikes use the letter `d` as decimal mark.
const DERIBIT_DECIMAL: u8 = b'd';

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to the given proleptic Gregorian date
/// (H. Hinnant's integer algorithm). Inputs must already be valid.
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 08:00:00 UTC on the given date in ms since the Unix epoch.
/// `None` for years outside 2000 to 2099 and for impossible dates.
pub fn expiry_ms(year: i32, month: u32, day: u32) -> Option<i64> {
    if !(FIRST_YEAR..=LAST_YEAR).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    if day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some(days_from_civil(year, month, day) * MS_PER_DAY + EXPIRY_HOUR_UTC * MS_PER_HOUR)
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Parses the date part of a name, `DMMMYY` or `DDMMMYY` in upper case,
/// into the expiry in ms (08:00 UTC that day).
pub fn parse_date(s: &str) -> Option<i64> {
    let len = s.len();
    if !(6..=7).contains(&len) || !s.is_ascii() {
        return None;
    }
    let (day_s, rest) = s.split_at(len - 5);
    let (mon_s, year_s) = rest.split_at(3);
    if !all_digits(day_s) || !all_digits(year_s) || day_s.starts_with('0') {
        return None;
    }
    let month = MONTHS.iter().position(|m| *m == mon_s)? as u32 + 1;
    let day: u32 = day_s.parse().ok()?;
    let year: i32 = year_s.parse().ok()?;
    expiry_ms(CENTURY + year, month, day)
}

/// Strike text with digits and at most one decimal mark between digits.
fn parse_strike(s: &str, decimal: u8) -> Option<f64> {
    if s.is_empty() || s.len() > MAX_STRIKE_CHARS {
        return None;
    }
    let mut parts = s.split(decimal as char);
    let whole = parts.next()?;
    let frac = parts.next();
    if parts.next().is_some() || !all_digits(whole) || frac.is_some_and(|f| !all_digits(f)) {
        return None;
    }
    let text = match frac {
        Some(f) => format!("{whole}.{f}"),
        None => whole.to_string(),
    };
    let v: f64 = text.parse().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

fn is_coin(s: &str) -> bool {
    (1..=MAX_COIN_CHARS).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn parse_kind(s: &str) -> Option<bool> {
    match s {
        "C" => Some(true),
        "P" => Some(false),
        _ => None,
    }
}

/// Shared core: coin, date, strike and kind parts.
fn parse_parts(
    coin: &str,
    settle: Option<&str>,
    date: &str,
    strike: &str,
    kind: &str,
    decimal: u8,
) -> Option<Instrument> {
    if !is_coin(coin) || settle.is_some_and(|s| !is_coin(s)) {
        return None;
    }
    Some(Instrument {
        coin: coin.to_string(),
        settle: settle.map(str::to_string),
        expiry_ms: parse_date(date)?,
        strike: parse_strike(strike, decimal)?,
        call: parse_kind(kind)?,
    })
}

/// Parses a Bybit option symbol, with or without the settle suffix.
pub fn parse_bybit(name: &str) -> Option<Instrument> {
    let parts: Vec<&str> = name.splitn(6, '-').collect();
    match parts.as_slice() {
        [coin, date, strike, kind] => parse_parts(coin, None, date, strike, kind, BYBIT_DECIMAL),
        [coin, date, strike, kind, settle] => {
            parse_parts(coin, Some(settle), date, strike, kind, BYBIT_DECIMAL)
        }
        _ => None,
    }
}

/// Parses a Deribit option name. `COIN_SETTLE-...` is a linear option.
pub fn parse_deribit(name: &str) -> Option<Instrument> {
    let parts: Vec<&str> = name.splitn(5, '-').collect();
    let [head, date, strike, kind] = parts.as_slice() else {
        return None;
    };
    let (coin, settle) = match head.split_once('_') {
        Some((c, s)) => (c, Some(s)),
        None => (*head, None),
    };
    parse_parts(coin, settle, date, strike, kind, DERIBIT_DECIMAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_days_known_points() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(days_from_civil(1969, 12, 31), -1);
    }

    #[test]
    fn strike_forms() {
        assert_eq!(parse_strike("57000", BYBIT_DECIMAL), Some(57_000.0));
        assert_eq!(parse_strike("2.5", BYBIT_DECIMAL), Some(2.5));
        assert_eq!(parse_strike("0d295", DERIBIT_DECIMAL), Some(0.295));
        assert_eq!(parse_strike("0", DERIBIT_DECIMAL), None);
        assert_eq!(parse_strike("0d0", DERIBIT_DECIMAL), None);
    }
}
