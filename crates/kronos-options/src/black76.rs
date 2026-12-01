// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Black-76 delta and gamma on the forward, with zero interest rates.
//!
//! `d1 = (ln(F / K) + iv^2 * t / 2) / (iv * sqrt(t))`, t in years of 365 days.
//! Call delta is `N(d1)`, put delta is `N(d1) - 1`. Both are coins of the
//! underlying per coin of the option. Gamma is `pdf(d1) / (F * iv * sqrt(t))`:
//! the change of delta (coins per coin) for a forward move of 1 quote unit.
//!
//! `N` uses the double precision rational approximation of Hart (1968) in the
//! form given by G. West, "Better approximations to cumulative normal
//! functions" (2005). Its error is about 1e-14, tested against erfc values.

/// Milliseconds in a year of 365 days, the time base of the exchanges' greeks.
pub const MS_PER_YEAR: f64 = 365.0 * 86_400_000.0;

/// `1 / sqrt(2 * pi)`.
const INV_SQRT_2PI: f64 = 0.398_942_280_401_432_7;
/// `sqrt(2 * pi)`, as printed in West (2005).
const SQRT_2PI_WEST: f64 = 2.506_628_274_631;
/// Beyond this |x| the tail is below the smallest double and reads as 0 or 1.
const CDF_CUTOFF: f64 = 37.0;
/// Switch from the rational form to the continued fraction (10 / sqrt(2)).
const RATIONAL_LIMIT: f64 = 7.071_067_811_865_47;
/// Hart numerator, highest power first.
const HART_NUM: [f64; 7] = [
    3.526_249_659_989_11e-2,
    0.700_383_064_443_688,
    6.373_962_203_531_65,
    33.912_866_078_383,
    112.079_291_497_871,
    221.213_596_169_931,
    220.206_867_912_376,
];
/// Hart denominator, highest power first.
const HART_DEN: [f64; 8] = [
    8.838_834_764_831_84e-2,
    1.755_667_163_182_64,
    16.064_177_579_207,
    86.780_732_202_946_1,
    296.564_248_779_674,
    637.333_633_378_831,
    793.826_512_519_948,
    440.413_735_824_752,
];
/// Continued fraction terms for the far tail, innermost first.
const TAIL_TERMS: [f64; 4] = [4.0, 3.0, 2.0, 1.0];
/// Innermost offset of the far tail continued fraction.
const TAIL_SEED: f64 = 0.65;

/// Years between two times in ms, on the 365 day base. Negative when `to_ms`
/// is before `from_ms`.
pub fn year_fraction(from_ms: i64, to_ms: i64) -> f64 {
    (to_ms as f64 - from_ms as f64) / MS_PER_YEAR
}

fn horner(coeffs: &[f64], x: f64) -> f64 {
    coeffs.iter().fold(0.0, |acc, c| acc * x + c)
}

/// Lower tail `N(-|x|)` for `|x| <= CDF_CUTOFF`.
fn lower_tail(ax: f64) -> f64 {
    let e = (-ax * ax / 2.0).exp();
    if ax < RATIONAL_LIMIT {
        return e * horner(&HART_NUM, ax) / horner(&HART_DEN, ax);
    }
    let frac = TAIL_TERMS
        .iter()
        .fold(ax + TAIL_SEED, |acc, term| ax + term / acc);
    e / frac / SQRT_2PI_WEST
}

/// Standard normal cumulative distribution `N(x)`. NaN gives NaN.
pub fn norm_cdf(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    let ax = x.abs();
    let tail = if ax > CDF_CUTOFF { 0.0 } else { lower_tail(ax) };
    if x > 0.0 { 1.0 - tail } else { tail }
}

/// Standard normal density.
pub fn norm_pdf(x: f64) -> f64 {
    INV_SQRT_2PI * (-x * x / 2.0).exp()
}

fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

/// Black-76 `d1`. `None` unless forward, strike, iv (decimal) and t (years)
/// are all finite and above zero.
pub fn d1(forward: f64, strike: f64, iv: f64, t_years: f64) -> Option<f64> {
    if !(positive(forward) && positive(strike) && positive(iv) && positive(t_years)) {
        return None;
    }
    let vol_t = iv * t_years.sqrt();
    let d = ((forward / strike).ln() + 0.5 * iv * iv * t_years) / vol_t;
    d.is_finite().then_some(d)
}

/// Delta in coins per coin of option: `N(d1)` for a call, `N(d1) - 1` for a put.
pub fn delta(forward: f64, strike: f64, iv: f64, t_years: f64, call: bool) -> Option<f64> {
    let n = norm_cdf(d1(forward, strike, iv, t_years)?);
    Some(if call { n } else { n - 1.0 })
}

/// Gamma, the same for calls and puts: change of delta (coins per coin) per
/// 1 quote unit move of the forward.
pub fn gamma(forward: f64, strike: f64, iv: f64, t_years: f64) -> Option<f64> {
    let d = d1(forward, strike, iv, t_years)?;
    let g = norm_pdf(d) / (forward * iv * t_years.sqrt());
    g.is_finite().then_some(g)
}
