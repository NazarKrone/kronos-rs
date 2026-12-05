// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Source scans that make two hard rules mechanical: no test can build a
//! client for a real Hyperliquid host, and no code of this crate writes a
//! file or prints. Doc examples never run.

/// (file name, source) of every file in src/.
const FILES: &[(&str, &str)] = &[
    ("lib.rs", include_str!("lib.rs")),
    ("address.rs", include_str!("address.rs")),
    ("error.rs", include_str!("error.rs")),
    ("network.rs", include_str!("network.rs")),
    ("info.rs", include_str!("info.rs")),
    ("parse.rs", include_str!("parse.rs")),
    ("wire.rs", include_str!("wire.rs")),
    ("sign.rs", include_str!("sign.rs")),
    ("plain.rs", include_str!("plain.rs")),
    ("exec.rs", include_str!("exec.rs")),
    ("mock_server.rs", include_str!("mock_server.rs")),
    ("address_tests.rs", include_str!("address_tests.rs")),
    ("network_tests.rs", include_str!("network_tests.rs")),
    ("info_tests.rs", include_str!("info_tests.rs")),
    ("parse_tests.rs", include_str!("parse_tests.rs")),
    ("wire_tests.rs", include_str!("wire_tests.rs")),
    ("sign_tests.rs", include_str!("sign_tests.rs")),
    ("exec_tests.rs", include_str!("exec_tests.rs")),
    ("fence_tests.rs", include_str!("fence_tests.rs")),
];

fn is_test(name: &str) -> bool {
    name.ends_with("_tests.rs")
}

/// Joined so this file does not hold the patterns it hunts for.
fn pat(parts: &[&str]) -> String {
    parts.concat()
}

#[test]
fn the_scan_covers_every_file_in_src() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut on_disk: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".rs"))
        .collect();
    on_disk.sort();
    let mut listed: Vec<String> = FILES.iter().map(|(n, _)| n.to_string()).collect();
    listed.sort();
    assert_eq!(on_disk, listed);
}

#[test]
fn every_code_fence_in_a_doc_comment_is_ignore_or_no_run() {
    for (name, src) in FILES {
        let mut open = false;
        for line in src.lines() {
            let t = line.trim_start();
            let Some(doc) = t.strip_prefix("///").or_else(|| t.strip_prefix("//!")) else {
                continue;
            };
            let doc = doc.trim();
            if !doc.starts_with("```") {
                continue;
            }
            if !open {
                let ok = doc.starts_with("```ignore") || doc.starts_with("```no_run");
                assert!(ok, "{name}: doc example that would run: {line}");
            }
            open = !open;
        }
    }
}

#[test]
fn no_code_of_the_crate_writes_files_or_prints() {
    let banned = [
        pat(&["std::", "fs"]),
        pat(&["File", "::"]),
        pat(&["Open", "Options"]),
        pat(&["print", "ln!"]),
        pat(&["eprint", "ln!"]),
        pat(&["dbg", "!"]),
    ];
    for (name, src) in FILES.iter().filter(|(n, _)| !is_test(n)) {
        for b in &banned {
            assert!(!src.contains(b.as_str()), "{name} contains {b}");
        }
    }
}

fn count(src: &str, needle: &str) -> usize {
    src.matches(needle).count()
}

#[test]
fn no_test_builds_a_client_for_a_real_host() {
    let info_new = pat(&["Info", "::new("]);
    let endpoint_new = pat(&["Endpoint", "::new("]);
    let exec_new = pat(&["LiveExecutor", "::new("]);
    for (name, src) in FILES
        .iter()
        .filter(|(n, _)| is_test(n) && *n != "fence_tests.rs")
    {
        assert_eq!(count(src, &info_new), 0, "{name}");
        let endpoints = if *name == "network_tests.rs" { 2 } else { 0 };
        assert_eq!(count(src, &endpoint_new), endpoints, "{name}");
        let execs = if *name == "exec_tests.rs" { 3 } else { 0 };
        assert_eq!(count(src, &exec_new), execs, "{name}");
        for (i, _) in src.match_indices(&exec_new) {
            let stmt = src[i..].split(';').next().unwrap_or("");
            assert!(
                !stmt.contains(".send(") && !stmt.contains(".place("),
                "{name}: a real executor is used: {stmt}"
            );
        }
    }
}

#[test]
fn only_allowed_addresses_appear_in_the_crate() {
    let allowed = [
        "0xdfc24b077bc1425ad1dea75bcb6f8158e10df303",
        "0x0000000000000000000000000000000000000000",
        "0x14791697260e4c9a71f18484c9f997b308e59325",
    ];
    let fixtures = [
        include_str!("../fixtures/meta.trimmed.json"),
        include_str!("../fixtures/allMids.trimmed.json"),
        include_str!("../fixtures/userRole.agent.json"),
        include_str!("../fixtures/userRole.missing.json"),
        include_str!("../fixtures/userRole.user.json"),
        include_str!("../fixtures/README.md"),
    ];
    let texts = FILES.iter().map(|(_, s)| *s).chain(fixtures);
    for text in texts {
        for addr in addresses(text) {
            assert!(allowed.contains(&addr.as_str()), "address {addr}");
        }
    }
}

/// Every "0x" + exactly 40 hex digits (not part of a longer hex run), lowercased.
fn addresses(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 <= b.len() {
        if b[i] == b'0' && (b[i + 1] == b'x' || b[i + 1] == b'X') {
            let run = b[i + 2..]
                .iter()
                .take_while(|c| c.is_ascii_hexdigit())
                .count();
            if run == 40 {
                out.push(text[i..i + 42].to_lowercase());
            }
            i += 2 + run;
        } else {
            i += 1;
        }
    }
    out
}
