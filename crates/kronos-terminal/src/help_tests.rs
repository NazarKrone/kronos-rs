// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Guards for the help texts: plain writing, and an explanation for every
//! switch, tab and card the screens show. The screens' own source files are
//! read with include_str!, so a new card or switch without a text fails here.

use super::*;

/// Words the house style bans in user-facing text.
const BANNED: [&str; 14] = [
    "robust",
    "powerful",
    "seamless",
    "comprehensive",
    "crucial",
    "showcase",
    "unlock",
    "streamline",
    "delve",
    "simply",
    "just",
    "easy",
    "easily",
    "obviously",
];

/// Longest sentence allowed, in words.
const MAX_WORDS: usize = 28;

/// Sentences of `text`: split after a full stop or question mark that ends
/// the text or comes before a space, so "1.50" stays whole.
pub(crate) fn sentences(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    for (i, &c) in b.iter().enumerate() {
        let end = i + 1 == b.len() || b[i + 1] == b' ';
        if (c == b'.' || c == b'?') && end {
            out.push(text[start..=i].trim());
            start = i + 1;
        }
    }
    let rest = text[start..].trim();
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

/// True when `word` occurs in `text` as a whole word, ignoring case. A plural
/// or past form ("s", "es", "d", "ed") still counts as the word.
pub(crate) fn has_word(text: &str, word: &str) -> bool {
    let (hay, w) = (text.to_lowercase(), word.to_lowercase());
    let alnum = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    hay.match_indices(&w).any(|(i, _)| {
        let before = hay[..i].chars().next_back();
        let after = &hay[i + w.len()..];
        let tail = ["es", "ed", "s", "d", ""]
            .iter()
            .find(|t| after.starts_with(**t) && !alnum(after[t.len()..].chars().next()));
        !alnum(before) && tail.is_some()
    })
}

/// Every way `text` breaks the house style, empty when it reads plainly.
pub(crate) fn style_problems(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    if text.trim().is_empty() {
        out.push("empty".to_string());
    }
    if let Some(c) = text
        .chars()
        .find(|c| !c.is_ascii() || matches!(c, '!' | '*' | '_'))
    {
        out.push(format!("character {c:?} (em dash, emoji, ! or markup)"));
    }
    for w in BANNED.iter().filter(|w| has_word(text, w)) {
        out.push(format!("banned word {w:?}"));
    }
    for bad in [", it is ", ", it's "] {
        if text.contains(bad) {
            out.push(format!("'not X, it is Y' shape: {bad:?}"));
        }
    }
    for s in sentences(text) {
        let n = s.split_whitespace().count();
        if n > MAX_WORDS {
            out.push(format!("{n} words: {s}"));
        }
    }
    out
}

/// Fails with every problem of every text at once.
pub(crate) fn assert_plain<'a>(texts: impl IntoIterator<Item = (&'a str, &'a str)>) {
    let problems: Vec<String> = texts
        .into_iter()
        .flat_map(|(key, text)| {
            style_problems(text)
                .into_iter()
                .map(move |p| format!("{key}: {p}"))
        })
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

const SCREENS: [Screen; 5] = [
    Screen::Chart,
    Screen::Builder,
    Screen::Presets,
    Screen::Results,
    Screen::Options,
];

fn every_text() -> impl Iterator<Item = (&'static str, &'static str)> {
    [SWITCHES, TABS, CARDS, CONTROLS, trade::CONTROLS]
        .into_iter()
        .flatten()
        .copied()
}

#[test]
fn every_help_text_reads_plainly_in_at_most_three_sentences() {
    assert_plain(every_text());
    for (key, text) in every_text() {
        let n = sentences(text).len();
        assert!(n <= 3, "{key}: {n} sentences");
    }
}

#[test]
fn every_screen_tip_is_one_or_two_plain_sentences() {
    let tips: Vec<(&str, &str)> = SCREENS.iter().map(|s| ("tip", tip(*s))).collect();
    assert_plain(tips.iter().copied());
    for (_, t) in tips {
        assert!((1..=2).contains(&sentences(t).len()), "{t}");
    }
}

#[test]
fn keys_are_unique_in_each_table() {
    for table in [SWITCHES, TABS, CARDS, CONTROLS] {
        let mut keys: Vec<&str> = table.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        let n = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), n, "a key repeats");
    }
    // The Real orders keys share `control` with CONTROLS, so they are unique across both.
    let mut keys: Vec<&str> = CONTROLS
        .iter()
        .chain(trade::CONTROLS)
        .map(|(k, _)| *k)
        .collect();
    keys.sort_unstable();
    let n = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), n, "a Real orders key repeats a control key");
}

#[test]
fn the_style_checks_catch_what_they_should() {
    assert!(has_word("Just one.", "just"));
    assert!(!has_word("Adjust it.", "just"));
    assert!(has_word("Two candles.", "candle"));
    assert!(has_word("It stays hedged.", "hedge"));
    assert!(!has_word("Candlestick.", "candle"));
    assert_eq!(sentences("A 1.50 b. C? D").len(), 3);
    assert!(!style_problems("An em \u{2014} dash.").is_empty());
    assert!(!style_problems("Wow!").is_empty());
    assert!(!style_problems("").is_empty());
    let long = "word ".repeat(MAX_WORDS + 1);
    assert!(!style_problems(&long).is_empty());
    assert!(
        style_problems("A profit factor of 1.50 means 1.50 won for every 1.00 lost.").is_empty()
    );
}

// The scans below read the screens' source. Card and tab labels are string
// literals; the test module of each file is left out, and so are line
// comments, so fixtures and doc text never count.

/// `src` up to its first test module, without `//` comments outside strings.
/// A test module starts with `#[cfg(test)]` on its own line, followed by
/// `mod` or `#[path`; a single `#[cfg(test)]` function does not end the code.
pub(crate) fn code_only(src: &str) -> String {
    let lines: Vec<&str> = src.lines().collect();
    let test_mod = (0..lines.len()).find(|&i| {
        let next = lines.get(i + 1).copied().unwrap_or("");
        lines[i] == "#[cfg(test)]" && (next.starts_with("mod ") || next.starts_with("#[path"))
    });
    lines[..test_mod.unwrap_or(lines.len())]
        .iter()
        .map(|line| {
            let mut quotes = 0;
            let bytes = line.as_bytes();
            let cut = (0..bytes.len()).find(|&i| {
                quotes += usize::from(bytes[i] == b'"');
                bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') && quotes % 2 == 0
            });
            &line[..cut.unwrap_or(line.len())]
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every string literal in `code`, with the last non-space character before it.
pub(crate) fn literals(code: &str) -> Vec<(Option<char>, String)> {
    let mut out = Vec::new();
    let mut chars = code.char_indices().peekable();
    let mut before = None;
    while let Some((_, c)) = chars.next() {
        if c != '"' {
            if !c.is_whitespace() {
                before = Some(c);
            }
            continue;
        }
        let mut lit = String::new();
        while let Some((_, d)) = chars.next() {
            match d {
                '\\' => lit.extend(chars.next().map(|(_, e)| e)),
                '"' => break,
                _ => lit.push(d),
            }
        }
        out.push((before, lit));
        before = Some('"');
    }
    out
}

/// Card labels: literals that open a tuple, `("NET P&L", ...)`, and start
/// with two capital letters. Every card grid in the app is built that way.
pub(crate) fn card_labels(src: &str) -> Vec<String> {
    literals(&code_only(src))
        .into_iter()
        .filter(|(before, s)| {
            let caps = s.bytes().take(2).filter(u8::is_ascii_uppercase).count() == 2;
            *before == Some('(') && caps
        })
        .map(|(_, s)| s)
        .collect()
}

/// The text between the first `from` and the next `to` after it.
fn between<'a>(src: &'a str, from: &str, to: &str) -> &'a str {
    let start = src.find(from).unwrap_or_else(|| panic!("{from} not found"));
    let rest = &src[start..];
    &rest[..rest.find(to).unwrap_or(rest.len())]
}

/// Names of the switches in `chart_flow::toggle_column`: the capital-only
/// literals of its body.
fn switch_names() -> Vec<String> {
    let src = include_str!("chart_flow.rs");
    let body = between(src, "pub fn toggle_column", "overlay_toggle(");
    literals(body)
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase()))
        .collect()
}

#[test]
fn every_switch_in_the_chart_strip_is_explained() {
    let names = switch_names();
    assert!(names.len() >= 8, "the scan found only {names:?}");
    for n in &names {
        assert!(switch(n).is_some(), "switch {n} has no explanation");
    }
    let asked = [
        "BB", "FIB", "SIG", "TRD", "DELTA", "PROF", "FP", "AVWAP", "GEX",
    ];
    for n in asked {
        assert!(switch(n).is_some(), "switch {n} has no explanation");
    }
}

#[test]
fn every_result_tab_is_explained() {
    let body = between(include_str!("results.rs"), "const TABS", "];");
    let names: Vec<String> = literals(body).into_iter().map(|(_, s)| s).collect();
    assert_eq!(names.len(), 8, "{names:?}");
    for n in &names {
        assert!(tab(n).is_some(), "tab {n} has no explanation");
    }
    assert_eq!(TABS.len(), names.len(), "a tab text has no tab");
}

fn screen_cards() -> Vec<String> {
    let mut all: Vec<String> = [
        include_str!("results.rs"),
        include_str!("results_mc.rs"),
        include_str!("options_view.rs"),
    ]
    .into_iter()
    .flat_map(card_labels)
    .collect();
    all.sort();
    all.dedup();
    all
}

#[test]
fn every_card_on_screen_is_explained_and_no_text_is_stale() {
    let labels = screen_cards();
    assert!(labels.len() >= 40, "the scan found only {labels:?}");
    let missing: Vec<&String> = labels.iter().filter(|l| card(l).is_none()).collect();
    assert!(missing.is_empty(), "cards with no explanation: {missing:?}");
    let stale: Vec<&str> = CARDS
        .iter()
        .map(|(k, _)| *k)
        .filter(|k| !labels.iter().any(|l| l == k))
        .collect();
    assert!(
        stale.is_empty(),
        "texts for cards that no longer exist: {stale:?}"
    );
}

#[test]
fn the_card_scan_reads_tuples_and_skips_tests_and_comments() {
    let src = "// (\"IN COMMENT\", 1)\nlet v = vec![(\"NET P&L\", 1), (\n  \"AVG R\", 2), (\"Low\", 3)];\nlet s = \"NO TUPLE\";\n#[cfg(test)]\nfn f() {}\nlet w = (\"KEPT\", 5);\n#[cfg(test)]\nmod tests {\n(\"IN TEST\", 4)\n}";
    assert_eq!(card_labels(src), ["NET P&L", "AVG R", "KEPT"]);
}

/// Keys with no text of their own on screen (see the module note).
const DESCRIPTIVE: [&str; 7] = [
    "Price",
    "Feed status",
    "Status dot",
    "Strategy name",
    "Download",
    "Upload",
    "Snapshot status",
];

/// True when `label` starts or ends a string literal of `code`, so
/// "Signal now" matches "Signal now, {met} of {conditions} met".
pub(crate) fn on_screen(code: &str, label: &str) -> bool {
    code.contains(&format!("\"{label}")) || code.contains(&format!("{label}\""))
}

/// Where the controls are drawn.
fn interface_code() -> String {
    [
        include_str!("panels.rs"),
        include_str!("data.rs"),
        include_str!("results.rs"),
        include_str!("results_mc.rs"),
        include_str!("range_row.rs"),
        include_str!("options_view.rs"),
        include_str!("builder.rs"),
        include_str!("graph_view.rs"),
        include_str!("trade_view.rs"),
    ]
    .map(code_only)
    .join("\n")
}

#[test]
fn every_control_key_is_text_that_is_on_screen() {
    let code = interface_code();
    let mut missing = Vec::new();
    let all = CONTROLS.iter().chain(trade::CONTROLS);
    for (key, _) in all.filter(|(k, _)| !DESCRIPTIVE.contains(k)) {
        missing.extend(key.split(" > ").filter(|part| !on_screen(&code, part)));
    }
    assert!(missing.is_empty(), "not found on screen: {missing:?}");
}

#[test]
fn every_control_the_task_names_is_explained() {
    let asked = [
        "Coin",
        "Price",
        "24h",
        "Funding",
        "OI",
        "24h vol",
        "Feed status",
        "Replay",
        "Strategy",
        "Manual",
        "Auto (paper)",
        "Alerts",
        "Signal now",
        "Enter trade",
        "Range",
        "Range > All",
        "From",
        "To",
        "Method",
        "Method > Bootstrap",
        "Method > Blocks",
        "Method > Shuffle",
        "Paths",
        "Ruin at",
        "Missed trades",
        "Stress test > Out of sample",
        "Stress test > Cost stress",
        "Source",
        "Expiries",
        "Trades > Blocks",
        "Refresh",
        "Backtest",
        "Organize",
        "AI prompt",
        "Share",
        "Save",
        "All met?",
        "All met? > Needs",
        "Risk",
        "Entry",
        "Entry > Side",
    ];
    for k in asked.into_iter().chain(crate::data::INTERVALS) {
        assert!(control(k).is_some(), "control {k} has no explanation");
    }
}

#[test]
fn every_row_of_the_fixed_cards_is_explained() {
    let src = include_str!("graph_view.rs");
    let rows = between(src, "fn label(self)", "    }\n\n");
    let labels: Vec<String> = literals(rows).into_iter().map(|(_, s)| s).collect();
    assert_eq!(labels.len(), 8, "{labels:?}");
    for l in labels {
        let card = if l.ends_with("ATR") || l == "Max bars" {
            "Entry"
        } else {
            "Risk"
        };
        let key = format!("{card} > {l}");
        assert!(control(&key).is_some(), "{key} has no explanation");
    }
    for key in ["Entry > Side", "Entry > Market", "All met? > Needs"] {
        assert!(control(key).is_some(), "{key} has no explanation");
    }
}
