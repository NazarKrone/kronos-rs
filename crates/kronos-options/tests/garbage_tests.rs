// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Fuzz-like checks: no input may panic a parser. Inputs are fixed strings,
//! cut fixtures and fixtures with bytes changed by a fixed pseudo random
//! sequence, so every run is the same.

use kronos_options::symbol::{parse_bybit, parse_date, parse_deribit};
use kronos_options::{bybit, deribit};

const FIXTURES: [&str; 8] = [
    include_str!("fixtures/bybit-chain-btc.json"),
    include_str!("fixtures/bybit-trades-btc.json"),
    include_str!("fixtures/deribit-chain-btc.json"),
    include_str!("fixtures/deribit-chain-usdc.json"),
    include_str!("fixtures/deribit-trades-btc.json"),
    include_str!("fixtures/deribit-trades-usdc.json"),
    include_str!("fixtures/deribit-trades-history-btc.json"),
    include_str!("fixtures/deribit-ticker-btc.json"),
];

const FIXED: [&str; 22] = [
    "",
    " ",
    "null",
    "[]",
    "{}",
    "0",
    "\"x\"",
    "{\"retCode\":0}",
    "{\"retCode\":\"0\",\"result\":{\"list\":[]},\"time\":1}",
    "{\"retCode\":0,\"result\":{\"list\":[1,\"a\",null,{},[]]},\"time\":1}",
    "{\"retCode\":0,\"result\":{\"list\":{}},\"time\":1}",
    "{\"retCode\":0,\"result\":{\"list\":[]},\"time\":-5}",
    "{\"retCode\":1e400}",
    "{\"result\":[1,\"a\",null,{},[]],\"usOut\":1}",
    "{\"result\":[],\"usOut\":1}",
    "{\"result\":{\"trades\":[1,null,{}],\"has_more\":true}}",
    "{\"result\":{\"trades\":[],\"has_more\":\"yes\"}}",
    "{\"error\":{\"code\":\"x\",\"message\":5}}",
    "{\"error\":null}",
    "{\"result\":[{\"instrument_name\":\"BTC-1DEC26-1-C\",\"base_currency\":\"BTC\",\"open_interest\":1e308,\"mark_iv\":1e308,\"underlying_price\":1e308,\"estimated_delivery_price\":1e308}],\"usOut\":1}",
    "{\"retCode\":0,\"result\":{\"list\":[{\"symbol\":\"BTC-1DEC26-1-C\",\"openInterest\":\"1e308\",\"markIv\":\"1e-308\",\"underlyingPrice\":\"1e308\",\"indexPrice\":\"1e308\"}]},\"time\":1}",
    "\u{0}\u{1}\u{ff}",
];

fn run_all(input: &str) {
    for coin in ["BTC", "ETH", "SOL", "", "x y"] {
        let _ = bybit::parse_chain(input, coin);
        let _ = bybit::parse_trades(input, coin);
        let _ = deribit::parse_chain(input, coin);
        let _ = deribit::parse_trades(input, coin);
    }
    let _ = bybit::raw_trade_times(input);
    let _ = deribit::parse_trade_page(input);
}

/// Linear congruential generator (Knuth MMIX constants).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

#[test]
fn fixed_garbage() {
    for input in FIXED {
        run_all(input);
    }
}

#[test]
fn deep_nesting_is_refused_without_overflow() {
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    run_all(&deep);
    let deep_obj = format!("{}1{}", "{\"a\":".repeat(50_000), "}".repeat(50_000));
    run_all(&deep_obj);
}

#[test]
fn truncated_fixtures() {
    for raw in FIXTURES {
        for cut in (0..raw.len()).step_by(37) {
            if raw.is_char_boundary(cut) {
                run_all(&raw[..cut]);
            }
        }
    }
}

#[test]
fn mutated_fixtures() {
    let mut rng = Lcg(42);
    let alphabet = b"0123456789-.eE\"{}[],:dCPnul_ ";
    for raw in FIXTURES {
        for _ in 0..150 {
            let mut bytes = raw.as_bytes().to_vec();
            for _ in 0..(1 + rng.next() % 6) {
                let at = (rng.next() as usize) % bytes.len();
                bytes[at] = alphabet[(rng.next() as usize) % alphabet.len()];
            }
            run_all(&String::from_utf8_lossy(&bytes));
        }
    }
}

#[test]
fn random_names() {
    let mut rng = Lcg(7);
    let alphabet = "ABCDEPSTUVXYZ0123456789-_d.é ";
    let chars: Vec<char> = alphabet.chars().collect();
    for _ in 0..20_000 {
        let len = (rng.next() % 30) as usize;
        let name: String = (0..len)
            .map(|_| chars[(rng.next() as usize) % chars.len()])
            .collect();
        let _ = parse_bybit(&name);
        let _ = parse_deribit(&name);
        let _ = parse_date(&name);
    }
}
