// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Source scans that keep two promises mechanical: no test of the terminal
//! can build the real Hyperliquid link, and the real-order code never writes
//! a file, prints or serializes anything.

/// Joined so this file does not hold the patterns it hunts for.
fn pat(parts: &[&str]) -> String {
    parts.concat()
}

/// Every `*_tests.rs` file in src, read from disk so a test file added later
/// is scanned too (a test may read files; the app code may not).
fn every_test_file() -> Vec<(String, String)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut files: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with("_tests.rs"))
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            (name, std::fs::read_to_string(&p).unwrap())
        })
        .collect();
    files.sort();
    files
}

#[test]
fn no_terminal_test_builds_the_real_link() {
    let tests = every_test_file();
    let names: Vec<&str> = tests.iter().map(|(n, _)| n.as_str()).collect();
    for known in ["trade_link_tests.rs", "trade_view_tests.rs", "app_tests.rs"] {
        assert!(names.contains(&known), "the scan missed {known}");
    }
    let banned = [
        pat(&["TradeLink", "::live("]),
        pat(&["Live", "Port"]),
        pat(&["LiveExecutor", "::new("]),
        pat(&["Info", "::new("]),
        pat(&["Endpoint", "::new("]),
        pat(&["Terminal", "::new("]),
    ];
    for (name, src) in &tests {
        for b in &banned {
            assert!(!src.contains(b.as_str()), "{name} contains {b}");
        }
    }
}

#[test]
fn the_real_order_code_never_writes_prints_or_serializes() {
    let code = [
        ("trade_link.rs", include_str!("trade_link.rs")),
        ("trade_view.rs", include_str!("trade_view.rs")),
        ("app_entry.rs", include_str!("app_entry.rs")),
    ];
    let banned = [
        pat(&["std::", "fs"]),
        pat(&["File", "::"]),
        pat(&["Open", "Options"]),
        pat(&["print", "ln!"]),
        pat(&["eprint", "ln!"]),
        pat(&["dbg", "!"]),
        pat(&["Serial", "ize"]),
    ];
    for (name, src) in code {
        for b in &banned {
            assert!(!src.contains(b.as_str()), "{name} contains {b}");
        }
    }
}

#[test]
fn only_the_app_start_builds_the_real_link() {
    let live = pat(&["TradeLink", "::live("]);
    let app = include_str!("app.rs");
    assert_eq!(app.matches(live.as_str()).count(), 1);
    let new_at = app.find("pub fn new(cc").unwrap();
    let for_test_at = app.find("fn for_test(").unwrap();
    let at = app.find(live.as_str()).unwrap();
    assert!(
        new_at < at && at < for_test_at,
        "the real link is built outside Terminal::new"
    );
}
