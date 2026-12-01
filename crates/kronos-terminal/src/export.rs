// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! CSV export of a backtest, for opening in Excel. Only numbers and fixed words
//! are written, so no cell ever needs quoting.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use kronos_backtest::{ExitReason, Report, stats::drawdown_curve};
use kronos_core::{Bar, Side};

const TRADES_HEADER: &str = "n,side,entry_time_utc,exit_time_utc,entry_px,exit_px,qty,fees_usd,funding_usd,pnl_usd,r,exit_reason";
const EQUITY_HEADER: &str = "time_utc,close,equity_usd,drawdown_pct";
const MS_PER_DAY: i64 = 86_400_000;

/// (year, month, day) from days since 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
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

/// `YYYY-MM-DD HH:MM` in UTC.
fn iso_minute(t_ms: i64) -> String {
    let (y, m, d) = civil(t_ms.div_euclid(MS_PER_DAY));
    let mins = t_ms.div_euclid(60_000).rem_euclid(1_440);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", mins / 60, mins % 60)
}

/// `YYYYMMDD-HHMMSS` in UTC.
fn stamp(t_ms: i64) -> String {
    let (y, m, d) = civil(t_ms.div_euclid(MS_PER_DAY));
    let secs = t_ms.div_euclid(1_000).rem_euclid(86_400);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        secs / 3_600,
        secs % 3_600 / 60,
        secs % 60
    )
}

fn time_cell(bars: &[Bar], idx: usize) -> String {
    bars.get(idx)
        .map(|b| iso_minute(b.t_ms))
        .unwrap_or_default()
}

fn side_word(s: Side) -> &'static str {
    match s {
        Side::Long => "long",
        Side::Short => "short",
    }
}

fn reason_word(r: ExitReason) -> &'static str {
    match r {
        ExitReason::Stop => "stop",
        ExitReason::Target => "target",
        ExitReason::StopSameBarAsTarget => "stop_same_bar_as_target",
        ExitReason::Timeout => "timeout",
        ExitReason::EndOfData => "end_of_data",
    }
}

/// One row per trade. Header: n,side,entry_time_utc,exit_time_utc,entry_px,exit_px,qty,fees_usd,funding_usd,pnl_usd,r,exit_reason
pub fn trades_csv(report: &Report, bars: &[Bar]) -> String {
    let mut out = String::from(TRADES_HEADER);
    out.push('\n');
    for (i, t) in report.trades.iter().enumerate() {
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{}",
            i + 1,
            side_word(t.side),
            time_cell(bars, t.entry_idx),
            time_cell(bars, t.exit_idx),
            t.entry_px,
            t.exit_px,
            t.qty,
            t.fees,
            t.funding,
            t.pnl,
            t.r,
            reason_word(t.reason)
        );
    }
    out
}

/// One row per candle: time_utc,close,equity_usd,drawdown_pct
pub fn equity_csv(report: &Report, bars: &[Bar]) -> String {
    let dd = drawdown_curve(&report.equity);
    let mut out = String::from(EQUITY_HEADER);
    out.push('\n');
    for (i, b) in bars.iter().enumerate() {
        let eq = report
            .equity
            .get(i)
            .map(|v| v.to_string())
            .unwrap_or_default();
        let d = dd
            .get(i)
            .map(|v| format!("{:.4}", v * 100.0))
            .unwrap_or_default();
        let _ = writeln!(out, "{},{},{},{}", iso_minute(b.t_ms), b.close, eq, d);
    }
    out
}

/// Lowercase, non-alphanumerics to '-', collapsed, trimmed, max 40 chars; "preset" if empty.
fn preset_slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "preset".into()
    } else {
        slug.into()
    }
}

/// Keeps a filename part safe: ASCII alphanumerics, '.', '_' stay; the rest becomes '-'.
fn file_part(s: &str) -> String {
    let p: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if p.is_empty() { "x".into() } else { p }
}

/// Writes both files into `dir` (created if missing) as
/// kronos-{coin}-{interval}-{preset_slug}-{stamp}-trades.csv and ...-equity.csv,
/// where stamp = YYYYMMDD-HHMMSS UTC of `now_ms`. Returns the two paths.
pub fn write(
    dir: &Path,
    coin: &str,
    interval: &str,
    preset_name: &str,
    now_ms: i64,
    report: &Report,
    bars: &[Bar],
) -> io::Result<[PathBuf; 2]> {
    std::fs::create_dir_all(dir)?;
    let base = format!(
        "kronos-{}-{}-{}-{}",
        file_part(coin),
        file_part(interval),
        preset_slug(preset_name),
        stamp(now_ms)
    );
    let trades = dir.join(format!("{base}-trades.csv"));
    let equity = dir.join(format!("{base}-equity.csv"));
    std::fs::write(&trades, trades_csv(report, bars))?;
    std::fs::write(&equity, equity_csv(report, bars))?;
    Ok([trades, equity])
}

#[cfg(test)]
mod tests {
    use super::*;
    use kronos_backtest::Metrics;

    // 2025-11-25 09:53:07 UTC
    const T0: i64 = 1_764_064_387_000;

    fn bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let t = (T0 / 3_600_000) * 3_600_000 + i as i64 * 3_600_000;
                Bar::ohlcv(t, 100.0, 101.0, 99.0, 100.0 + i as f64, 5.0)
            })
            .collect()
    }

    fn trade(side: Side, e: usize, x: usize, reason: ExitReason) -> kronos_backtest::Trade {
        kronos_backtest::Trade {
            side,
            signal_idx: e.saturating_sub(1),
            entry_idx: e,
            exit_idx: x,
            entry_px: 100.5,
            exit_px: 103.25,
            qty: 0.5,
            fees: 0.12,
            funding: -0.01,
            pnl: 1.25,
            r: 0.8,
            reason,
        }
    }

    fn report(trades: Vec<kronos_backtest::Trade>, equity: Vec<f64>) -> Report {
        Report {
            trades,
            equity,
            metrics: Metrics::default(),
        }
    }

    #[test]
    fn headers_exact() {
        let r = report(vec![], vec![]);
        assert_eq!(
            trades_csv(&r, &[]),
            "n,side,entry_time_utc,exit_time_utc,entry_px,exit_px,qty,fees_usd,funding_usd,pnl_usd,r,exit_reason\n"
        );
        assert_eq!(
            equity_csv(&r, &[]),
            "time_utc,close,equity_usd,drawdown_pct\n"
        );
    }

    #[test]
    fn row_counts_match() {
        let b = bars(5);
        let r = report(
            vec![
                trade(Side::Long, 1, 2, ExitReason::Target),
                trade(Side::Short, 3, 4, ExitReason::Stop),
            ],
            vec![100.0, 110.0, 99.0, 99.0, 120.0],
        );
        assert_eq!(trades_csv(&r, &b).lines().count(), 1 + 2);
        assert_eq!(equity_csv(&r, &b).lines().count(), 1 + 5);
    }

    #[test]
    fn trade_row_content() {
        let b = bars(5);
        let r = report(
            vec![trade(Side::Short, 1, 2, ExitReason::StopSameBarAsTarget)],
            vec![0.0; 5],
        );
        let csv = trades_csv(&r, &b);
        assert_eq!(
            csv.lines().nth(1).unwrap(),
            "1,short,2025-11-25 10:00,2025-11-25 11:00,100.5,103.25,0.5,0.12,-0.01,1.25,0.8,stop_same_bar_as_target"
        );
    }

    #[test]
    fn exit_reasons_snake_case() {
        let b = bars(3);
        let all = [
            (ExitReason::Stop, "stop"),
            (ExitReason::Target, "target"),
            (ExitReason::StopSameBarAsTarget, "stop_same_bar_as_target"),
            (ExitReason::Timeout, "timeout"),
            (ExitReason::EndOfData, "end_of_data"),
        ];
        for (reason, word) in all {
            let r = report(vec![trade(Side::Long, 0, 1, reason)], vec![]);
            assert!(trades_csv(&r, &b).trim_end().ends_with(&format!(",{word}")));
        }
    }

    #[test]
    fn equity_drawdown_four_decimals() {
        let b = bars(3);
        let r = report(vec![], vec![100.0, 200.0, 150.0]);
        let lines: Vec<String> = equity_csv(&r, &b).lines().map(String::from).collect();
        assert_eq!(lines[1], "2025-11-25 09:00,100,100,0.0000");
        assert_eq!(lines[3], "2025-11-25 11:00,102,150,-25.0000");
    }

    #[test]
    fn missing_bar_index_does_not_panic() {
        let b = bars(2);
        let r = report(
            vec![trade(Side::Long, 7, 9, ExitReason::Timeout)],
            vec![1.0],
        );
        let t = trades_csv(&r, &b);
        assert!(t.contains(",long,,,100.5,"));
        let e = equity_csv(&r, &b);
        assert_eq!(e.lines().count(), 3);
        assert!(e.lines().nth(2).unwrap().ends_with(",101,,"));
        // no bars at all
        assert_eq!(trades_csv(&r, &[]).lines().count(), 2);
    }

    #[test]
    fn slug_rules() {
        assert_eq!(preset_slug("My Preset"), "my-preset");
        assert_eq!(preset_slug("  RSI<30 / EMA--50!! "), "rsi-30-ema-50");
        assert_eq!(preset_slug(""), "preset");
        assert_eq!(preset_slug("***"), "preset");
        let long = preset_slug(&"ab ".repeat(40));
        assert!(long.len() <= 40);
        assert!(!long.ends_with('-') && !long.starts_with('-'));
        assert_eq!(preset_slug(&"a".repeat(60)).len(), 40);
    }

    #[test]
    fn stamp_and_time_format() {
        assert_eq!(stamp(T0), "20251125-095307");
        assert_eq!(iso_minute(0), "1970-01-01 00:00");
        assert_eq!(iso_minute(-60_000), "1969-12-31 23:59");
    }

    #[test]
    fn write_creates_dir_and_files() {
        let dir = std::env::temp_dir().join(format!("kronos-export-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nested = dir.join("a").join("b");
        let b = bars(4);
        let r = report(
            vec![trade(Side::Long, 1, 3, ExitReason::Target)],
            vec![10.0, 12.0, 11.0, 13.0],
        );
        let [tp, ep] = write(&nested, "BTC", "1h", "My Preset!", T0, &r, &b).unwrap();
        assert_eq!(
            tp.file_name().unwrap().to_str().unwrap(),
            "kronos-BTC-1h-my-preset-20251125-095307-trades.csv"
        );
        assert_eq!(
            ep.file_name().unwrap().to_str().unwrap(),
            "kronos-BTC-1h-my-preset-20251125-095307-equity.csv"
        );
        assert_eq!(std::fs::read_to_string(&tp).unwrap(), trades_csv(&r, &b));
        assert_eq!(std::fs::read_to_string(&ep).unwrap(), equity_csv(&r, &b));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
