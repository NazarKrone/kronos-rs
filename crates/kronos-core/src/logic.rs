// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Series helpers for the logic gates and math nodes in [`crate::graph`].
//!
//! Booleans are `1.0` (true) and `0.0` (false). An input counts as true when it
//! is finite and above 0.5, the same rule AND / OR use. Math outputs are `NaN`
//! until enough history exists, like the indicators.

use std::collections::VecDeque;

/// True when `v` reads as a true boolean.
pub fn on(v: f64) -> bool {
    v.is_finite() && v > 0.5
}

fn truth(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

/// Number of true inputs on each bar.
fn counts(cols: &[&[f64]], n: usize) -> Vec<usize> {
    (0..n)
        .map(|i| {
            cols.iter()
                .filter(|c| c.get(i).is_some_and(|v| on(*v)))
                .count()
        })
        .collect()
}

/// Gate over 2+ inputs. `rule(true_count, input_count)` decides each bar.
pub fn gate(cols: &[&[f64]], n: usize, rule: impl Fn(usize, usize) -> bool) -> Vec<f64> {
    counts(cols, n)
        .into_iter()
        .map(|c| truth(rule(c, cols.len())))
        .collect()
}

/// True when the input has been true on this bar and the `bars - 1` before it.
pub fn streak(a: &[f64], bars: usize) -> Vec<f64> {
    let mut run = 0usize;
    a.iter()
        .map(|v| {
            run = if on(*v) { run + 1 } else { 0 };
            truth(run >= bars)
        })
        .collect()
}

/// True when the input was true at least once in the last `bars` bars, this one included.
pub fn recent(a: &[f64], bars: usize) -> Vec<f64> {
    let mut last: Option<usize> = None;
    (0..a.len())
        .map(|i| {
            if on(a[i]) {
                last = Some(i);
            }
            truth(last.is_some_and(|j| i - j < bars))
        })
        .collect()
}

/// True only on the bar the input turns from false to true.
pub fn rises(a: &[f64]) -> Vec<f64> {
    (0..a.len())
        .map(|i| truth(i > 0 && on(a[i]) && !on(a[i - 1])))
        .collect()
}

/// True when `lo <= x <= hi` (bounds may come in either order).
pub fn between(x: &[f64], lo: &[f64], hi: &[f64]) -> Vec<f64> {
    (0..x.len())
        .map(|i| {
            let (v, a, b) = (x[i], lo[i], hi[i]);
            let ok = [v, a, b].iter().all(|z| z.is_finite()) && v >= a.min(b) && v <= a.max(b);
            truth(ok)
        })
        .collect()
}

/// Highest (`max = true`) or lowest value over the last `len` bars, this one included.
/// `NaN` until `len` bars exist or while any value in the window is not finite.
/// Runs in O(n) with a monotonic deque and a running count of non-finite values.
pub fn extreme(a: &[f64], len: usize, max: bool) -> Vec<f64> {
    let mut out = vec![f64::NAN; a.len()];
    if len == 0 {
        return out;
    }
    // Indices whose values are finite, ordered so the front is the window's extreme.
    let mut dq: VecDeque<usize> = VecDeque::new();
    let mut bad = 0usize;
    for i in 0..a.len() {
        if a[i].is_finite() {
            while let Some(&j) = dq.back() {
                let worse = if max { a[j] <= a[i] } else { a[j] >= a[i] };
                if !worse {
                    break;
                }
                dq.pop_back();
            }
            dq.push_back(i);
        } else {
            bad += 1;
        }
        if i >= len {
            let gone = i - len;
            if !a[gone].is_finite() {
                bad -= 1;
            }
            if dq.front() == Some(&gone) {
                dq.pop_front();
            }
        }
        if i + 1 >= len
            && bad == 0
            && let Some(&j) = dq.front()
        {
            out[i] = a[j];
        }
    }
    out
}

/// Percent change against `bars` bars ago: 1.5 means +1.5%.
/// A negative base is measured against its absolute value, so a move from -10 to -5 is
/// +50%. A zero base gives `NaN`.
pub fn change_pct(a: &[f64], bars: usize) -> Vec<f64> {
    (0..a.len())
        .map(|i| {
            if bars == 0 || i < bars {
                return f64::NAN;
            }
            let base = a[i - bars];
            let r = if base > 0.0 {
                (a[i] / base - 1.0) * 100.0
            } else if base < 0.0 {
                (a[i] - base) / base.abs() * 100.0
            } else {
                return f64::NAN;
            };
            if r.is_finite() { r } else { f64::NAN }
        })
        .collect()
}

/// Element-wise math on two inputs. Division by zero gives `NaN`.
pub fn arith(a: &[f64], b: &[f64], f: impl Fn(f64, f64) -> f64) -> Vec<f64> {
    a.iter()
        .zip(b)
        .map(|(x, y)| {
            let r = f(*x, *y);
            if r.is_finite() { r } else { f64::NAN }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: f64 = 1.0;
    const F: f64 = 0.0;

    #[test]
    fn xor_means_exactly_one() {
        let a = [T, T, F, F];
        let b = [T, F, T, F];
        let out = gate(&[&a, &b], 4, |c, _| c == 1);
        assert_eq!(out, vec![F, T, T, F]);
        let c = [T, T, T, T];
        let three = gate(&[&a, &b, &c], 4, |c, _| c == 1);
        assert_eq!(three, vec![F, F, F, T]);
    }

    #[test]
    fn nand_nor_at_least() {
        let a = [T, T, F, F];
        let b = [T, F, T, F];
        assert_eq!(gate(&[&a, &b], 4, |c, n| c < n), vec![F, T, T, T]);
        assert_eq!(gate(&[&a, &b], 4, |c, _| c == 0), vec![F, F, F, T]);
        let c = [F, T, T, F];
        assert_eq!(gate(&[&a, &b, &c], 4, |c, _| c >= 2), vec![T, T, T, F]);
    }

    #[test]
    fn nan_is_false() {
        let a = [f64::NAN, T];
        let b = [F, F];
        assert_eq!(gate(&[&a, &b], 2, |c, _| c == 1), vec![F, T]);
        assert_eq!(rises(&[f64::NAN, T]), vec![F, T]);
    }

    #[test]
    fn streak_needs_unbroken_run() {
        assert_eq!(streak(&[T, T, F, T, T, T], 2), vec![F, T, F, F, T, T]);
        assert_eq!(streak(&[T, F], 1), vec![T, F]);
    }

    #[test]
    fn recent_window_includes_this_bar() {
        assert_eq!(recent(&[F, T, F, F, F], 3), vec![F, T, T, T, F]);
        assert_eq!(recent(&[T, F], 1), vec![T, F]);
    }

    #[test]
    fn rises_only_on_the_turn() {
        assert_eq!(rises(&[T, T, F, T, T]), vec![F, F, F, T, F]);
    }

    #[test]
    fn between_any_order_and_inclusive() {
        let x = [5.0, 1.0, 10.0, f64::NAN];
        let lo = [1.0, 2.0, 10.0, 0.0];
        let hi = [10.0, 3.0, 1.0, 9.0];
        assert_eq!(between(&x, &lo, &hi), vec![T, F, T, F]);
    }

    #[test]
    fn highest_lowest_windows() {
        let a = [3.0, 1.0, 4.0, 1.0, 5.0];
        let hi = extreme(&a, 3, true);
        let lo = extreme(&a, 3, false);
        assert!(hi[0].is_nan() && hi[1].is_nan());
        assert_eq!(&hi[2..], &[4.0, 4.0, 5.0]);
        assert_eq!(&lo[2..], &[1.0, 1.0, 1.0]);
        assert!(extreme(&[1.0, f64::NAN, 2.0], 2, true)[2].is_nan());
    }

    fn extreme_ref(a: &[f64], len: usize, max: bool) -> Vec<f64> {
        (0..a.len())
            .map(|i| {
                if len == 0 || i + 1 < len {
                    return f64::NAN;
                }
                let w = &a[i + 1 - len..=i];
                if w.iter().any(|v| !v.is_finite()) {
                    return f64::NAN;
                }
                let pick = if max { f64::max } else { f64::min };
                w.iter().copied().reduce(pick).unwrap_or(f64::NAN)
            })
            .collect()
    }

    #[test]
    fn extreme_matches_reference() {
        let mut seed = 12345u64;
        let a: Vec<f64> = (0..400)
            .map(|i| {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let r = (seed >> 33) % 40;
                match r {
                    0 => f64::NAN,
                    1 => f64::INFINITY,
                    2 => f64::NEG_INFINITY,
                    3..=12 => 5.0,
                    _ => ((seed >> 20) % 21) as f64 - 10.0 + (i % 3) as f64,
                }
            })
            .collect();
        for len in [0, 1, 2, 3, 7, 25, 399, 400, 401, 1000] {
            for max in [true, false] {
                let (got, want) = (extreme(&a, len, max), extreme_ref(&a, len, max));
                for (g, w) in got.iter().zip(&want) {
                    assert!((g.is_nan() && w.is_nan()) || g == w, "len {len} max {max}");
                }
            }
        }
    }

    #[test]
    fn change_negative_and_zero_base() {
        let c = change_pct(&[-10.0, -5.0], 1);
        assert!((c[1] - 50.0).abs() < 1e-12);
        let d = change_pct(&[-5.0, -10.0], 1);
        assert!((d[1] + 100.0).abs() < 1e-12);
        assert!(change_pct(&[0.0, 1.0], 1)[1].is_nan());
    }

    #[test]
    fn change_in_percent() {
        let c = change_pct(&[100.0, 101.0, 99.0], 1);
        assert!(c[0].is_nan());
        assert!((c[1] - 1.0).abs() < 1e-9);
        assert!((c[2] - (99.0 / 101.0 - 1.0) * 100.0).abs() < 1e-9);
        assert!(change_pct(&[0.0, 1.0], 1)[1].is_nan());
    }

    #[test]
    fn divide_by_zero_is_nan() {
        let r = arith(&[1.0, 4.0], &[0.0, 2.0], |x, y| x / y);
        assert!(r[0].is_nan());
        assert_eq!(r[1], 2.0);
    }
}
