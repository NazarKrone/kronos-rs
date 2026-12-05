// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Address checks: what is accepted, how it is written back, and that a
//! refused text is never echoed.

use super::*;

const LOWER: &str = "0x14791697260e4c9a71f18484c9f997b308e59325";
const MIXED: &str = "0x14791697260E4c9a71F18484C9f997B308e59325";
/// 64 hex digits: the shape of a key. The python SDK's public test key.
const KEY_SHAPE: &str = "0123456789012345678901234567890123456789012345678901234567890123";
const PHRASE: &str =
    "zebra quartz velvet ignite harbor mosaic lantern pepper canyon orbit fossil tundra";

#[test]
fn lower_upper_and_mixed_case_parse_to_the_same_address() {
    let a = Address::parse(LOWER).unwrap();
    assert_eq!(Address::parse(MIXED).unwrap(), a);
    assert_eq!(
        Address::parse(&LOWER.to_uppercase().replace("0X", "0x")).unwrap(),
        a
    );
    assert_eq!(Address::parse(&LOWER.replace("0x", "0X")).unwrap(), a);
    assert_eq!(a.bytes()[0], 0x14);
    assert_eq!(a.bytes()[19], 0x25);
}

#[test]
fn the_hex_form_is_lowercase_and_display_and_debug_match_it() {
    let a = Address::parse(MIXED).unwrap();
    assert_eq!(a.to_hex(), LOWER);
    assert_eq!(a.to_string(), LOWER);
    assert_eq!(format!("{a:?}"), LOWER);
    assert_eq!(a.short(), "0x1479...9325");
}

#[test]
fn spaces_and_line_breaks_around_it_are_trimmed() {
    let a = Address::parse(&format!("  {LOWER}\n")).unwrap();
    assert_eq!(a.to_hex(), LOWER);
}

#[test]
fn wrong_lengths_a_missing_prefix_and_non_hex_are_refused() {
    let digits = &LOWER[2..];
    for bad in [
        format!("0x{}", &digits[..39]),
        format!("0x{digits}a"),
        digits.to_string(),
        format!("0x{}g", &digits[..39]),
        "0x".to_string(),
        String::new(),
        "hello".to_string(),
        format!("1x{digits}"),
    ] {
        assert_eq!(Address::parse(&bad), Err(HlError::BadAddress), "{bad}");
    }
}

/// Every 8 character window of `secret`.
fn windows(secret: &str) -> Vec<&str> {
    (0..=secret.len().saturating_sub(8))
        .map(|i| &secret[i..i + 8])
        .collect()
}

#[test]
fn no_error_text_repeats_any_part_of_the_input() {
    let inputs = [
        KEY_SHAPE.to_string(),
        format!("0x{KEY_SHAPE}"),
        PHRASE.into(),
    ];
    for input in &inputs {
        let err = Address::parse(input).unwrap_err();
        assert_eq!(err, HlError::BadAddress);
        let text = err.to_string();
        for w in windows(input) {
            assert!(!text.contains(w), "{text} repeats {w}");
        }
    }
    let bad = "0x14791697260e4c9a71f18484c9f997b308e5932";
    let text = Address::parse(bad).unwrap_err().to_string();
    assert!(windows(bad).iter().all(|w| !text.contains(w)), "{text}");
}
