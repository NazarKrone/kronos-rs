// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Number and time formatting. Times are shown in UTC so every viewer agrees.

/// Price with about 6 significant digits, never scientific notation.
pub fn px(p: f64) -> String {
    if !p.is_finite() {
        return "-".into();
    }
    let mag = if p.abs() > 0.0 {
        p.abs().log10().floor() as i32
    } else {
        0
    };
    let decimals = (5 - mag).clamp(0, 8) as usize;
    format!("{p:.decimals$}")
}

/// Compact dollar amount: $812, $12.4K, $3.21M, $1.05B.
pub fn usd(v: f64) -> String {
    if !v.is_finite() {
        return "-".into();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let a = v.abs();
    let (x, s) = match a {
        a if a >= 1e9 => (a / 1e9, "B"),
        a if a >= 1e6 => (a / 1e6, "M"),
        a if a >= 1e3 => (a / 1e3, "K"),
        _ => return format!("{sign}${a:.0}"),
    };
    format!("{sign}${x:.2}{s}")
}

pub fn pct(v: f64) -> String {
    if v.is_finite() {
        format!("{:+.2}%", v * 100.0)
    } else {
        "-".into()
    }
}

/// (year, month, day) from days since 1970-01-01 (Howard Hinnant's civil algorithm).
pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub fn hm(t_ms: i64) -> String {
    let mins = t_ms.div_euclid(60_000).rem_euclid(1_440);
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

pub fn date(t_ms: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (_, m, d) = civil(t_ms.div_euclid(86_400_000));
    format!("{} {d}", MONTHS[(m - 1) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(px(97_123.456), "97123.5");
        assert_eq!(px(0.007_227_12), "0.00722712");
        assert_eq!(usd(898_000.0), "$898.00K");
        assert_eq!(usd(6_700_000.0), "$6.70M");
        assert_eq!(pct(-0.0161), "-1.61%");
        assert_eq!(usd(-53.2), "-$53");
        assert_eq!(usd(-1_500.0), "-$1.50K");
        // 2025-11-25 09:53 UTC
        assert_eq!(hm(1_764_064_380_000), "09:53");
        assert_eq!(date(1_764_064_380_000), "Nov 25");
    }
}
