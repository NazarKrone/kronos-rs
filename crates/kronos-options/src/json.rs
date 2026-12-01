// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Small helpers that read single fields out of untrusted JSON rows.
//! Each returns `None` for a missing field, a wrong type or a non-finite value.

use serde_json::Value;

use crate::error::{OptionsError, Result};

/// Most chain rows accepted from one response (Deribit USDC had 2,768).
pub const MAX_CHAIN_ROWS: usize = 20_000;
/// Most trade rows accepted from one response (both venues cap a page at 1,000).
pub const MAX_TRADE_ROWS: usize = 5_000;
/// Longest trade id accepted, in bytes.
pub const MAX_ID_CHARS: usize = 128;

/// Parses the whole body. Malformed JSON is a bad envelope, and so is a
/// number beyond the f64 range (1e999) anywhere in it: the whole response
/// is refused, no row of it is used.
pub fn parse_body(json: &str) -> Result<Value> {
    serde_json::from_str(json).map_err(|e| OptionsError::BadEnvelope(format!("not JSON: {e}")))
}

/// A JSON number field that is finite.
pub fn num(row: &Value, key: &str) -> Option<f64> {
    row.get(key)?.as_f64().filter(|v| v.is_finite())
}

/// A field sent as a decimal string (Bybit style) that parses to a finite number.
pub fn str_num(row: &Value, key: &str) -> Option<f64> {
    let v: f64 = row.get(key)?.as_str()?.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

/// A string field.
pub fn text<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    row.get(key)?.as_str()
}

/// A trade id: a non-empty string of at most `MAX_ID_CHARS` bytes.
pub fn trade_id(row: &Value, key: &str) -> Option<String> {
    let id = text(row, key)?;
    (!id.is_empty() && id.len() <= MAX_ID_CHARS).then(|| id.to_string())
}

/// The array at `value[key]`, or a bad envelope error naming `what`.
pub fn array<'a>(value: &'a Value, key: &str, what: &str) -> Result<&'a Vec<Value>> {
    value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| OptionsError::BadEnvelope(format!("missing {what}")))
}

/// Fails with `TooLarge` when a row list is longer than `cap`.
pub fn check_len(rows: &[Value], cap: usize) -> Result<()> {
    if rows.len() > cap {
        return Err(OptionsError::TooLarge(format!(
            "{} rows, cap {cap}",
            rows.len()
        )));
    }
    Ok(())
}

/// Median of the values. `None` for an empty list.
pub fn median(values: &[f64]) -> Option<f64> {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(v[n / 2]),
        _ => Some((v[n / 2 - 1] + v[n / 2]) / 2.0),
    }
}

/// True for a value that is finite and above zero.
pub fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn field_readers_reject_wrong_types() {
        let row = json!({"a": "1.5", "b": 2.5, "c": "NaN", "d": "inf", "e": null, "f": true});
        assert_eq!(str_num(&row, "a"), Some(1.5));
        assert_eq!(str_num(&row, "b"), None);
        assert_eq!(num(&row, "a"), None);
        assert_eq!(num(&row, "b"), Some(2.5));
        assert_eq!(str_num(&row, "c"), None);
        assert_eq!(str_num(&row, "d"), None);
        assert_eq!(num(&row, "e"), None);
        assert_eq!(text(&row, "f"), None);
        assert_eq!(num(&row, "missing"), None);
    }

    #[test]
    fn median_odd_even_empty() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
    }

    #[test]
    fn ids_are_capped() {
        let long = "x".repeat(MAX_ID_CHARS + 1);
        assert_eq!(trade_id(&json!({"id": long}), "id"), None);
        assert_eq!(trade_id(&json!({"id": ""}), "id"), None);
        assert_eq!(trade_id(&json!({"id": "7"}), "id"), Some("7".into()));
    }
}
