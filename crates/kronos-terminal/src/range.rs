// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Which candles the backtest runs on. Pure code: no egui, no I/O.

use std::ops::Range;

use kronos_core::{Bar, Evaluation};

const MS_PER_DAY: i64 = 86_400_000;

/// The period a backtest covers. Indicators are still evaluated on every loaded
/// candle, so this only picks which candles are traded and scored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RangeSel {
    #[default]
    All,
    /// The last `days` days, counted back from the open time of the last loaded candle.
    Last { days: u32 },
    /// From 00:00 UTC of the first day to the last millisecond of the last day, both inclusive.
    Custom { from_ms: i64, to_ms: i64 },
}

impl RangeSel {
    /// A custom range from two day starts (00:00 UTC, as `parse_ymd` returns them).
    pub fn custom(first_day_ms: i64, last_day_ms: i64) -> Self {
        Self::Custom {
            from_ms: first_day_ms,
            to_ms: last_day_ms + MS_PER_DAY - 1,
        }
    }
}

/// Half-open index range of the bars whose open time falls inside `sel`.
/// `bars` must be sorted by time. The result is clamped to the data and may be empty.
/// `Last { days }` keeps the candles opened after `last open - days` up to the last one,
/// so 2 days of hourly candles is exactly 48 candles; `days: 0` is empty.
pub fn range_indices(bars: &[Bar], sel: &RangeSel) -> Range<usize> {
    let (from, to) = match (*sel, bars.last()) {
        (RangeSel::All, _) => return 0..bars.len(),
        (_, None) => return 0..0,
        (RangeSel::Last { days }, Some(last)) => {
            (last.t_ms - i64::from(days) * MS_PER_DAY + 1, last.t_ms)
        }
        (RangeSel::Custom { from_ms, to_ms }, Some(_)) => (from_ms, to_ms),
    };
    let start = bars.partition_point(|b| b.t_ms < from);
    let end = bars.partition_point(|b| b.t_ms <= to).max(start);
    start..end
}

/// Days in month `m` (1..=12) of year `y`, with the Gregorian leap rule.
pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm, the inverse of `fmt::civil`).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 00:00 UTC of a civil date, in ms.
pub fn day_start_ms(y: i64, m: u32, d: u32) -> i64 {
    days_from_civil(y, m, d) * MS_PER_DAY
}

/// The UTC (year, month, day) of `ms`.
pub fn ymd(ms: i64) -> (i64, u32, u32) {
    crate::fmt::civil(ms.div_euclid(MS_PER_DAY))
}

/// Weekday of a date with Monday = 0 and Sunday = 6 (1970-01-01 was a Thursday).
pub fn weekday_monday_first(y: i64, m: u32, d: u32) -> u32 {
    (days_from_civil(y, m, d) + 3).rem_euclid(7) as u32
}

/// One month as a Monday-first grid: blanks up to the first weekday, then each day.
/// The caller cuts it into rows of 7.
pub fn month_grid(y: i64, m: u32) -> Vec<Option<u32>> {
    let blanks = weekday_monday_first(y, m, 1) as usize;
    let days = (1..=days_in_month(y, m)).map(Some);
    std::iter::repeat_n(None, blanks).chain(days).collect()
}

/// The day starts of the first and the last loaded candle; `None` without candles.
pub fn loaded_span(bars: &[Bar]) -> Option<(i64, i64)> {
    let day = |b: &Bar| b.t_ms.div_euclid(MS_PER_DAY) * MS_PER_DAY;
    Some((day(bars.first()?), day(bars.last()?)))
}

/// True when a candle opens in `[from_ms, to_ms)`. `bars` are sorted by open time.
fn any_candle_in(bars: &[Bar], from_ms: i64, to_ms: i64) -> bool {
    bars.get(bars.partition_point(|b| b.t_ms < from_ms))
        .is_some_and(|b| b.t_ms < to_ms)
}

/// True when a candle opens on the day that starts at `day_start` (00:00 UTC).
/// Only such days can be picked: on weekly candles that is one day in seven, and
/// a range of days without candles would give an empty backtest.
pub fn day_has_candle(bars: &[Bar], day_start: i64) -> bool {
    any_candle_in(bars, day_start, day_start + MS_PER_DAY)
}

/// True when a candle opens in that calendar month (UTC).
pub fn month_has_candle(bars: &[Bar], y: i64, m: u32) -> bool {
    let end = day_start_ms(y, m, days_in_month(y, m)) + MS_PER_DAY;
    any_candle_in(bars, day_start_ms(y, m, 1), end)
}

/// The (year, month) to show: `view` when it lies inside the loaded span, else
/// the span's first or last month, so the calendar never opens on an empty page.
pub fn clamp_month(span: (i64, i64), view: (i64, u32)) -> (i64, u32) {
    let (first, last) = (ymd(span.0), ymd(span.1));
    let (lo, hi) = ((first.0, first.1), (last.0, last.1));
    view.clamp(lo, hi)
}

/// Which end of the range a picked day sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    From,
    To,
}

/// Applies a picked day to one bound and moves the other bound along when they would
/// cross, so From is never after To. All values are day starts (00:00 UTC, in ms).
pub fn cross_bounds(bound: Bound, picked: i64, from: i64, to: i64) -> (i64, i64) {
    match bound {
        Bound::From => (picked, to.max(picked)),
        Bound::To => (from.min(picked), picked),
    }
}

/// Digits only, exactly `len` of them.
#[cfg(test)]
fn digits(s: &str, len: usize) -> Option<u32> {
    if s.len() != len || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `YYYY-MM-DD` to 00:00 UTC in ms; rejects impossible dates and years outside 2000..=2100.
/// Test-only: the app no longer parses typed dates, but `range_bt.rs` tests still build days this way.
#[cfg(test)]
pub fn parse_ymd(s: &str) -> Option<i64> {
    let mut it = s.split('-');
    let (y, m, d) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() {
        return None;
    }
    let (y, m, d) = (digits(y, 4)?, digits(m, 2)?, digits(d, 2)?);
    let y = i64::from(y);
    if !(2000..=2100).contains(&y) || !(1..=12).contains(&m) {
        return None;
    }
    (d != 0 && d <= days_in_month(y, m)).then(|| day_start_ms(y, m, d))
}

/// The UTC day of `ms` as `YYYY-MM-DD`.
pub fn format_ymd(ms: i64) -> String {
    let (y, m, d) = crate::fmt::civil(ms.div_euclid(MS_PER_DAY));
    format!("{y:04}-{m:02}-{d:02}")
}

/// Full-bars index of a trade index that is relative to a range starting at `from`.
pub fn to_full(from: usize, idx: usize) -> usize {
    from + idx
}

/// True when the range-relative index `idx` lies before the exclusive end `end` of the
/// visible full bars (replay hides the future).
pub fn visible_before(from: usize, idx: usize, end: usize) -> bool {
    to_full(from, idx) < end
}

/// The `len` candles of `all` starting at `from`. A window that does not fit gives no
/// candles, so a stale report shows nothing instead of dates from the wrong candles.
pub fn window(all: &[Bar], from: usize, len: usize) -> &[Bar] {
    from.checked_add(len)
        .and_then(|end| all.get(from..end))
        .unwrap_or(&[])
}

/// Full-bars indices of the first and last candle of a range, for the chart's edge lines.
/// `None` when the range is All or empty.
pub fn edge_indices(sel: &RangeSel, from: usize, len: usize) -> Option<(usize, usize)> {
    (*sel != RangeSel::All && len > 0).then(|| (from, from + len - 1))
}

/// The part of a full evaluation that covers `r` (clamped to what the evaluation holds).
/// `outputs` is left empty on purpose: `run_with` and `cost_stress` read only `signal`
/// and `atr`, and copying every node series of 5,000 candles on each recompute buys nothing.
/// Live cards and the chart read the full evaluation, never this one.
pub fn slice_eval(ev: &Evaluation, r: Range<usize>) -> Evaluation {
    let part = |len: usize| {
        let end = r.end.min(len);
        r.start.min(end)..end
    };
    Evaluation {
        outputs: Default::default(),
        met: ev.met[part(ev.met.len())].to_vec(),
        signal: ev.signal[part(ev.signal.len())].to_vec(),
        atr: ev.atr[part(ev.atr.len())].to_vec(),
    }
}

/// Why a range has no candles, for the results panel.
pub fn empty_reason(bars: &[Bar], sel: &RangeSel) -> String {
    let covers = match (bars.first(), bars.last()) {
        (Some(a), Some(b)) => format!(
            "Loaded data covers {} to {}.",
            format_ymd(a.t_ms),
            format_ymd(b.t_ms)
        ),
        _ => "No candles are loaded.".into(),
    };
    let (from, to) = match (*sel, bars.last()) {
        (RangeSel::Custom { from_ms, to_ms }, _) => (from_ms, to_ms),
        (RangeSel::Last { days }, Some(last)) => {
            (last.t_ms - i64::from(days) * MS_PER_DAY, last.t_ms)
        }
        _ => return format!("No candles in the selected range. {covers}"),
    };
    format!(
        "No candles between {} and {}. {covers}",
        format_ymd(from),
        format_ymd(to)
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_out_of_bounds_is_empty_not_the_full_bars() {
        let b = hourly(10);
        assert_eq!(window(&b, 2, 3).len(), 3);
        assert_eq!(window(&b, 2, 3)[0].t_ms, b[2].t_ms);
        assert!(window(&b, 8, 5).is_empty());
        assert!(window(&b, 20, 1).is_empty());
        assert!(window(&b, usize::MAX, 2).is_empty());
    }

    #[test]
    fn edge_lines_sit_on_the_first_and_last_candle_of_the_range() {
        let sel = RangeSel::Last { days: 2 };
        assert_eq!(edge_indices(&sel, 100, 48), Some((100, 147)));
        assert_eq!(edge_indices(&RangeSel::All, 0, 720), None);
        assert_eq!(edge_indices(&sel, 0, 0), None);
    }

    #[test]
    fn replay_filter_uses_the_full_index() {
        // Range starts at full bar 100; replay shows bars 0..=104 (end 105).
        assert!(visible_before(100, 4, 105));
        assert!(!visible_before(100, 5, 105));
        assert!(!visible_before(100, 0, 100));
    }

    use super::*;
    use kronos_core::Preset;

    const HOUR: i64 = 3_600_000;
    /// 2026-06-01 00:00 UTC.
    const JUN1: i64 = 1_780_272_000_000;

    /// 30 days of hourly candles from 2026-06-01 00:00 UTC (720 bars).
    fn hourly(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let x = i as f64;
                let c = 100.0 + (x * 0.21).sin() * 6.0 + (x * 0.043).sin() * 9.0;
                Bar::ohlcv(
                    JUN1 + i as i64 * HOUR,
                    c - 0.3,
                    c + 1.2,
                    c - 1.2,
                    c,
                    10.0 + (i % 5) as f64,
                )
            })
            .collect()
    }

    fn day(s: &str) -> i64 {
        let n: Vec<i64> = s.split('-').map(|p| p.parse().unwrap()).collect();
        day_start_ms(n[0], n[1] as u32, n[2] as u32)
    }

    #[test]
    fn all_is_every_bar() {
        let b = hourly(720);
        assert_eq!(range_indices(&b, &RangeSel::All), 0..720);
        assert_eq!(RangeSel::default(), RangeSel::All);
    }

    #[test]
    fn no_bars_gives_an_empty_range_for_every_selection() {
        let sels = [
            RangeSel::All,
            RangeSel::Last { days: 30 },
            RangeSel::custom(day("2026-06-01"), day("2026-06-02")),
        ];
        for s in sels {
            assert_eq!(range_indices(&[], &s), 0..0);
        }
    }

    #[test]
    fn last_days_are_measured_from_the_last_bar() {
        let b = hourly(720);
        // 2 days = 48 hourly candles ending on the last one.
        assert_eq!(range_indices(&b, &RangeSel::Last { days: 2 }), 672..720);
        // The wall clock plays no part: shift every bar by a year, same answer.
        let shifted: Vec<Bar> = b
            .iter()
            .map(|x| Bar {
                t_ms: x.t_ms + 365 * 86_400_000,
                ..*x
            })
            .collect();
        assert_eq!(
            range_indices(&shifted, &RangeSel::Last { days: 2 }),
            672..720
        );
    }

    #[test]
    fn last_days_longer_than_the_data_take_everything() {
        let b = hourly(720);
        assert_eq!(range_indices(&b, &RangeSel::Last { days: 365 }), 0..720);
    }

    #[test]
    fn custom_includes_the_first_and_the_last_day() {
        let b = hourly(720);
        let r = range_indices(&b, &RangeSel::custom(day("2026-06-03"), day("2026-06-04")));
        assert_eq!(r, 48..96);
        assert_eq!(b[r.start].t_ms, day("2026-06-03"));
        assert_eq!(b[r.end - 1].t_ms, day("2026-06-04") + 23 * HOUR);
        // One single day.
        let one = range_indices(&b, &RangeSel::custom(day("2026-06-10"), day("2026-06-10")));
        assert_eq!(one.len(), 24);
    }

    #[test]
    fn custom_is_clamped_to_the_loaded_data() {
        let b = hourly(720);
        let early = RangeSel::custom(day("2026-05-01"), day("2026-06-02"));
        assert_eq!(range_indices(&b, &early), 0..48);
        let late = RangeSel::custom(day("2026-06-30"), day("2026-08-01"));
        assert_eq!(range_indices(&b, &late), 696..720);
        let wide = RangeSel::custom(day("2026-01-01"), day("2026-12-31"));
        assert_eq!(range_indices(&b, &wide), 0..720);
    }

    #[test]
    fn a_range_outside_the_data_is_empty_and_inside_bounds() {
        let b = hourly(720);
        for (a, z) in [
            ("2027-01-01", "2027-01-05"),
            ("2025-01-01", "2025-01-05"),
            ("2026-06-05", "2026-06-02"),
        ] {
            let r = range_indices(&b, &RangeSel::custom(day(a), day(z)));
            assert!(r.is_empty(), "{a}..{z} gave {r:?}");
            assert!(r.start <= b.len() && r.end <= b.len());
        }
    }

    #[test]
    fn dates_format_and_round_trip() {
        assert_eq!(day("2026-06-16"), 1_781_568_000_000);
        assert_eq!(day("2000-01-01"), 946_684_800_000);
        assert_eq!(day("2024-02-29"), 1_709_164_800_000);
        for s in ["2026-06-16", "2024-02-29", "2000-01-01", "2100-12-31"] {
            assert_eq!(format_ymd(day(s)), s);
        }
        // Any time inside a day formats as that day.
        assert_eq!(format_ymd(day("2026-06-16") + 86_399_999), "2026-06-16");
        assert_eq!(ymd(day("2026-06-16") + 5), (2026, 6, 16));
    }

    #[test]
    fn the_test_only_parser_rejects_nonsense() {
        assert_eq!(parse_ymd("2026-06-16"), Some(day("2026-06-16")));
        for bad in [
            "2026-02-30",
            "2025-02-29",
            "2026-13-01",
            "1999-12-31",
            "2026-6-16",
            "",
        ] {
            assert_eq!(parse_ymd(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn month_lengths_follow_the_leap_rules() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(2026, 4), 30);
        assert_eq!(days_in_month(2026, 12), 31);
    }

    #[test]
    fn weekdays_count_from_monday() {
        assert_eq!(weekday_monday_first(2026, 6, 1), 0);
        assert_eq!(weekday_monday_first(2026, 11, 30), 0);
        assert_eq!(weekday_monday_first(2024, 2, 29), 3);
        assert_eq!(weekday_monday_first(2026, 11, 1), 6);
        assert_eq!(weekday_monday_first(1970, 1, 1), 3);
    }

    #[test]
    fn the_month_grid_has_leading_blanks_then_the_days() {
        let june = month_grid(2026, 6);
        assert_eq!(june.len(), 30);
        assert_eq!(june[0], Some(1));
        let nov = month_grid(2026, 11);
        assert_eq!(nov.len(), 6 + 30);
        assert!(nov[..6].iter().all(Option::is_none));
        assert_eq!(nov[6], Some(1));
        assert_eq!(nov.last(), Some(&Some(30)));
        // 2024-02 starts on a Thursday: 3 blanks, 29 days.
        let feb = month_grid(2024, 2);
        assert_eq!((feb.len(), feb[3]), (32, Some(1)));
    }

    fn weekly(n: usize) -> Vec<Bar> {
        // 2026-06-01 is a Monday.
        (0..n)
            .map(|i| {
                Bar::ohlcv(
                    day("2026-06-01") + i as i64 * 7 * MS_PER_DAY,
                    1.0,
                    2.0,
                    0.5,
                    1.5,
                    1.0,
                )
            })
            .collect()
    }

    #[test]
    fn the_loaded_span_is_the_first_and_last_candle_day() {
        assert_eq!(
            loaded_span(&hourly(720)).unwrap(),
            (day("2026-06-01"), day("2026-06-30"))
        );
        assert!(loaded_span(&[]).is_none());
    }

    /// A day is only pickable when a candle opens on it. On weekly candles that
    /// is one day in seven, and a pickable day must never give an empty range.
    #[test]
    fn only_days_that_hold_a_candle_count_as_loaded() {
        let bars = weekly(6);
        assert!(day_has_candle(&bars, day("2026-06-01")));
        assert!(day_has_candle(&bars, day("2026-06-08")));
        assert!(
            !day_has_candle(&bars, day("2026-06-03")),
            "a Wednesday holds no weekly open"
        );
        assert!(!day_has_candle(&bars, day("2026-05-31")));
        assert!(!day_has_candle(&[], day("2026-06-01")));
        let mut pickable = 0;
        for d in 0..60 {
            let start = day("2026-05-20") + d * MS_PER_DAY;
            if day_has_candle(&bars, start) {
                pickable += 1;
                let one_day = RangeSel::custom(start, start);
                assert!(
                    !range_indices(&bars, &one_day).is_empty(),
                    "{}",
                    format_ymd(start)
                );
            }
        }
        assert_eq!(pickable, 6);
        let hours = hourly(720);
        assert!(
            day_has_candle(&hours, day("2026-06-30")),
            "a candle at 23:00 counts"
        );
        assert!(!day_has_candle(&hours, day("2026-07-01")));
    }

    #[test]
    fn a_month_counts_when_a_candle_opens_in_it() {
        let hours = hourly(720);
        assert!(month_has_candle(&hours, 2026, 6));
        assert!(!month_has_candle(&hours, 2026, 5) && !month_has_candle(&hours, 2026, 7));
        assert!(!month_has_candle(&hours, 2025, 6));
        // Two candles four months apart: the months between are empty.
        let gap = vec![
            Bar::ohlcv(day("2026-01-15"), 1.0, 2.0, 0.5, 1.5, 1.0),
            Bar::ohlcv(day("2026-05-02"), 1.0, 2.0, 0.5, 1.5, 1.0),
        ];
        assert!(month_has_candle(&gap, 2026, 1) && month_has_candle(&gap, 2026, 5));
        assert!(!month_has_candle(&gap, 2026, 3));
        assert!(!month_has_candle(&[], 2026, 1));
    }

    #[test]
    fn the_viewed_month_is_pulled_into_the_loaded_span() {
        let span = (day("2025-11-15"), day("2026-02-10"));
        assert_eq!(clamp_month(span, (2026, 1)), (2026, 1));
        assert_eq!(clamp_month(span, (2025, 3)), (2025, 11));
        assert_eq!(clamp_month(span, (2027, 1)), (2026, 2));
        assert_eq!(clamp_month(span, (2026, 9)), (2026, 2));
        assert_eq!(clamp_month(span, (2025, 11)), (2025, 11));
    }

    #[test]
    fn picking_a_bound_never_leaves_from_after_to() {
        let (a, b) = (day("2026-06-10"), day("2026-06-20"));
        // No crossing.
        let p = day("2026-06-12");
        assert_eq!(cross_bounds(Bound::From, p, a, b), (p, b));
        let p = day("2026-06-18");
        assert_eq!(cross_bounds(Bound::To, p, a, b), (a, p));
        // From picked after To: To follows.
        let p = day("2026-06-25");
        assert_eq!(cross_bounds(Bound::From, p, a, b), (p, p));
        // To picked before From: From follows.
        let p = day("2026-06-05");
        assert_eq!(cross_bounds(Bound::To, p, a, b), (p, p));
        // Equal days are allowed.
        assert_eq!(cross_bounds(Bound::From, b, a, b), (b, b));
    }

    #[test]
    fn a_trade_index_maps_back_to_the_full_bars() {
        let b = hourly(720);
        let r = range_indices(&b, &RangeSel::custom(day("2026-06-03"), day("2026-06-04")));
        let rel_last = r.len() - 1;
        assert_eq!(to_full(r.start, 0), r.start);
        assert_eq!(b[to_full(r.start, 0)].t_ms, day("2026-06-03"));
        assert_eq!(to_full(r.start, rel_last), r.end - 1);
        assert_eq!(
            b[to_full(r.start, rel_last)].t_ms,
            day("2026-06-04") + 23 * HOUR
        );
    }

    fn full_eval(b: &[Bar]) -> (Preset, Evaluation) {
        let p = Preset::example_band_reclaim("BTC");
        let c = p.check().expect("example preset is valid");
        let ev = p.evaluate(&c, b);
        (p, ev)
    }

    #[test]
    fn slice_eval_covers_exactly_the_range() {
        let b = hourly(720);
        let (_, ev) = full_eval(&b);
        let s = slice_eval(&ev, 100..250);
        assert_eq!((s.signal.len(), s.atr.len(), s.met.len()), (150, 150, 150));
        assert_eq!(s.signal[..], ev.signal[100..250]);
        assert_eq!(s.met[..], ev.met[100..250]);
        assert_eq!(s.atr[0].to_bits(), ev.atr[100].to_bits());
        // Out-of-range input is clamped, never a panic.
        let far = slice_eval(&ev, 700..9_999);
        assert_eq!(far.signal.len(), 20);
        let past = slice_eval(&ev, 800..900);
        assert!(past.signal.is_empty() && past.atr.is_empty() && past.met.is_empty());
        assert_eq!(slice_eval(&ev, 0..720).signal, ev.signal);
    }

    #[test]
    fn warm_up_comes_from_before_the_range() {
        let b = hourly(720);
        let (p, ev) = full_eval(&b);
        let sel = RangeSel::custom(day("2026-06-12"), day("2026-06-25"));
        let r = range_indices(&b, &sel);
        assert!(r.start > 200, "range starts mid-way, got {r:?}");
        let sub = &b[r.clone()];
        let sev = slice_eval(&ev, r.clone());
        // The sliced evaluation starts with the full evaluation's values at the range start.
        assert!(sev.atr[0].is_finite());
        assert_eq!(sev.atr[0].to_bits(), ev.atr[r.start].to_bits());
        assert_eq!(sev.signal[0], ev.signal[r.start]);
        assert_eq!(sev.met[0], ev.met[r.start]);
        // Evaluating on the slice alone would restart the indicators cold (NaN atr at the start).
        let c = p.check().unwrap();
        let cold = p.evaluate(&c, sub);
        assert_ne!(cold.atr[0].to_bits(), sev.atr[0].to_bits());
        assert!(
            cold.atr[..5].iter().any(|v| !v.is_finite()),
            "a cold start has no ATR yet"
        );
        // Backtest on the slice only: every trade lives inside the range.
        let rep = kronos_backtest::run_with(&p, &sev, sub, &kronos_backtest::Config::default());
        assert_eq!(rep.equity.len(), sub.len());
        assert!(!rep.trades.is_empty(), "synthetic data should trade");
        for t in &rep.trades {
            let full = to_full(r.start, t.entry_idx);
            assert!(r.contains(&full), "entry {full} outside {r:?}");
            assert!(t.exit_idx < sub.len());
        }
    }
}
