// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Offline tests of the klines parser.
//! tests/fixtures/klines-btcusdt-4h-tail.json: the last 12 rows of the full
//! capture klines-btcusdt-4h-1500.json (saved 2026-11-30, now_ms
//! 1796076934768); its last row is the candle still forming.
//! tests/fixtures/klines-btcusdt-4h-head.json: the first 12 rows of it.
//! klines-btcusdt-1m-10.json and klines-invalid-symbol.json are whole captures.

use kronos_flowhist::error::FlowError;
use kronos_flowhist::parse::{
    CLOSE_MARGIN_MS, MAX_PAGE_ROWS, parse_klines, parse_page, taker_split,
};
use kronos_flowhist::symbol::{HOUR_MS, MINUTE_MS};

const NOW_MS: i64 = 1_796_076_934_768;
const H4_MS: i64 = 4 * HOUR_MS;
const TAIL: &str = include_str!("fixtures/klines-btcusdt-4h-tail.json");
const HEAD: &str = include_str!("fixtures/klines-btcusdt-4h-head.json");
const M1: &str = include_str!("fixtures/klines-btcusdt-1m-10.json");
const INVALID: &str = include_str!("fixtures/klines-invalid-symbol.json");

/// A real 4h row with its fields as raw JSON text, for editing one field.
fn real_fields() -> Vec<String> {
    [
        "1796054400000",
        "\"58872.30\"",
        "\"59435.00\"",
        "\"58020.10\"",
        "\"58071.40\"",
        "\"42425.738\"",
        "1796068799999",
        "\"2488653378.69350\"",
        "1086546",
        "\"21156.477\"",
        "\"1241201847.12490\"",
        "\"0\"",
    ]
    .map(String::from)
    .to_vec()
}

fn row_with(index: usize, raw: &str) -> String {
    let mut f = real_fields();
    f[index] = raw.to_string();
    format!("[[{}]]", f.join(","))
}

fn parse_one(json: &str) -> (usize, usize) {
    let (c, s) = parse_klines(json, H4_MS, NOW_MS).unwrap();
    (c.len(), s)
}

#[test]
fn real_tail_drops_the_forming_candle() {
    let (candles, skipped) = parse_klines(TAIL, H4_MS, NOW_MS).unwrap();
    assert_eq!((candles.len(), skipped), (11, 0));
    let last = candles.last().unwrap();
    assert_eq!(last.open_ms, 1_796_054_400_000);
    assert_eq!(last.close_ms, 1_796_068_799_999);
    assert_eq!(last.volume_coins, 42425.738);
    assert_eq!(last.buy_coins, 21156.477);
    assert!((last.sell_coins - 21269.261).abs() < 1e-6);
    assert!(
        candles
            .windows(2)
            .all(|w| w[1].open_ms - w[0].open_ms == H4_MS)
    );
    // Once its end plus the clock margin has passed, it counts too.
    let end_ms = 1_796_083_200_000;
    let (later, _) = parse_klines(TAIL, H4_MS, end_ms + CLOSE_MARGIN_MS).unwrap();
    assert_eq!(later.len(), 12);
    // 1 ms earlier it is still forming.
    let (at_close, _) = parse_klines(TAIL, H4_MS, end_ms + CLOSE_MARGIN_MS - 1).unwrap();
    assert_eq!(at_close.len(), 11);
    // The page keeps the raw row count, the forming row included.
    let page = parse_page(TAIL, H4_MS, NOW_MS).unwrap();
    assert_eq!((page.candles.len(), page.skipped, page.rows), (11, 0, 12));
}

#[test]
fn real_head_and_one_minute() {
    let (head, skipped) = parse_klines(HEAD, H4_MS, NOW_MS).unwrap();
    assert_eq!((head.len(), skipped), (12, 0));
    assert_eq!(head[0].open_ms, 1_774_483_200_000);
    let (m1, skipped) = parse_klines(M1, MINUTE_MS, NOW_MS).unwrap();
    assert_eq!((m1.len(), skipped), (9, 0));
    assert_eq!(m1[0].buy_coins, 43.472);
    // 1m rows read with the 4h interval are not aligned: all ten skipped,
    // the forming one too (a bad row is counted before the time check).
    let (wrong, skipped) = parse_klines(M1, H4_MS, NOW_MS).unwrap();
    assert_eq!((wrong.len(), skipped), (0, 10));
}

#[test]
fn invalid_symbol_and_other_error_objects() {
    assert_eq!(
        parse_klines(INVALID, H4_MS, NOW_MS),
        Err(FlowError::NotListed("Invalid symbol.".into()))
    );
    assert_eq!(
        parse_klines(
            r#"{"code":-1003,"msg":"Too many requests."}"#,
            H4_MS,
            NOW_MS
        ),
        Err(FlowError::Exchange {
            code: -1003,
            message: "Too many requests.".into()
        })
    );
    for bad in [r#"{"code":"-1121","msg":"x"}"#, r#"{"msg":"x"}"#, "{}"] {
        assert!(
            matches!(
                parse_klines(bad, H4_MS, NOW_MS),
                Err(FlowError::BadShape(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn whole_answer_shapes() {
    assert_eq!(parse_one("[]"), (0, 0));
    let truncated = &TAIL[..TAIL.len() / 2];
    for bad in [truncated, "", "null", "\"x\"", "7", "[1e999]", "<html>"] {
        assert!(
            matches!(
                parse_klines(bad, H4_MS, NOW_MS),
                Err(FlowError::BadShape(_))
            ),
            "{bad}"
        );
    }
    assert!(matches!(
        parse_klines(TAIL, 0, NOW_MS),
        Err(FlowError::BadArgument(_))
    ));
}

#[test]
fn too_many_rows_is_refused() {
    let rows = vec!["[]"; MAX_PAGE_ROWS + 1].join(",");
    let json = format!("[{rows}]");
    assert!(matches!(
        parse_klines(&json, H4_MS, NOW_MS),
        Err(FlowError::TooLarge(_))
    ));
    let ok = format!("[{}]", vec!["[]"; MAX_PAGE_ROWS].join(","));
    assert_eq!(parse_one(&ok), (0, MAX_PAGE_ROWS));
}

#[test]
fn the_template_row_is_good() {
    assert_eq!(
        parse_one(&format!("[[{}]]", real_fields().join(","))),
        (1, 0)
    );
}

#[test]
fn bad_fields_are_skipped_and_counted() {
    let cases: &[(usize, &str)] = &[
        (0, "\"1796054400000\""), // open time as a string
        (0, "null"),
        (0, "1796054400000.5"),
        (0, "1796054400001"), // not a multiple of 4h
        (5, "42425.738"),     // volume as a number
        (5, "null"),
        (5, "\"NaN\""),
        (5, "\"1e999\""),
        (5, "\"inf\""),
        (5, "\"-1\""),
        (5, "\"abc\""),
        (6, "\"1796068799999\""),
        (6, "1796054400000"), // close time not after open time
        (6, "1796068799998"), // close time not open + 4h - 1
        (8, "\"1086546\""),
        (8, "-1"),
        (9, "\"42425.739\""), // taker buy above volume
        (9, "\"-0.1\""),
        (9, "21156.477"),
        (1, "\"0\""), // impossible price
        (4, "null"),
        (7, "\"-5\""),
        (10, "\"x\""),
    ];
    for &(i, raw) in cases {
        assert_eq!(parse_one(&row_with(i, raw)), (0, 1), "field {i} = {raw}");
    }
}

#[test]
fn short_and_odd_rows_are_skipped() {
    let short = real_fields()[..10].join(",");
    let json = format!("[[{short}], null, 5, \"row\", {{}}, []]");
    assert_eq!(parse_one(&json), (0, 6));
    // The unused 12th field may be missing or anything.
    let eleven = real_fields()[..11].join(",");
    assert_eq!(parse_one(&format!("[[{eleven}]]")), (1, 0));
}

#[test]
fn taker_buy_tolerance() {
    assert_eq!(taker_split(10.0, 4.0), Some((4.0, 6.0)));
    assert_eq!(taker_split(10.0, 10.0), Some((10.0, 0.0)));
    assert_eq!(taker_split(1e6, 1e6 + 1e-4), Some((1e6, 0.0)));
    assert_eq!(taker_split(1e6, 1e6 + 1e-2), None);
    assert_eq!(taker_split(0.0, 0.0), Some((0.0, 0.0)));
    assert_eq!(taker_split(0.0, 1e-12), None);
}

#[test]
fn duplicates_and_order() {
    let mut a = real_fields();
    let mut b = real_fields();
    b[0] = "1796040000000".into();
    b[6] = "1796054399999".into();
    let first = format!("[{}]", a.join(","));
    a[9] = "\"1.0\"".into();
    let repeat = format!("[{}]", a.join(","));
    let older = format!("[{}]", b.join(","));
    let json = format!("[{first},{older},{repeat}]");
    let (candles, skipped) = parse_klines(&json, H4_MS, NOW_MS).unwrap();
    assert_eq!(skipped, 1);
    assert_eq!(
        candles.iter().map(|c| c.open_ms).collect::<Vec<_>>(),
        [1_796_040_000_000, 1_796_054_400_000]
    );
    assert_eq!(
        candles[1].buy_coins, 21156.477,
        "the first row of an open time is kept"
    );
}

#[test]
fn forming_candle_needs_a_clock_margin() {
    // Review problem 2: a local clock a little ahead of the exchange must
    // not let the forming candle through.
    let row = format!("[[{}]]", real_fields().join(","));
    let close_ms = 1_796_068_799_999;
    let at = |now_ms: i64| parse_klines(&row, H4_MS, now_ms).unwrap().0.len();
    assert_eq!(at(close_ms + 1), 0);
    assert_eq!(at(close_ms + CLOSE_MARGIN_MS), 0);
    assert_eq!(at(close_ms + 1 + CLOSE_MARGIN_MS), 1);
}

#[test]
fn close_time_must_end_the_interval() {
    // Review problem 3: close time must be open + interval - 1.
    assert_eq!(parse_one(&row_with(6, "1796054400001")), (0, 1));
    assert_eq!(parse_one(&row_with(6, "1796068800000")), (0, 1));
    // The real 4h answer read as 1h is refused row by row.
    assert_eq!(
        parse_klines(TAIL, HOUR_MS, NOW_MS).map(|(c, s)| (c.len(), s)),
        Ok((0, 12))
    );
}

#[test]
fn buy_within_tolerance_is_capped_at_volume() {
    // Review problem 4: buy + sell must equal volume.
    let mut f = real_fields();
    f[5] = "\"1000000.0\"".into();
    f[9] = "\"1000000.0005\"".into();
    let (c, s) = parse_klines(&format!("[[{}]]", f.join(",")), H4_MS, NOW_MS).unwrap();
    assert_eq!((c.len(), s), (1, 0));
    assert_eq!((c[0].buy_coins, c[0].sell_coins), (1_000_000.0, 0.0));
}
