// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use super::*;

fn slice(trades: usize, r: f64) -> Slice {
    Slice {
        trades,
        expectancy_r: r,
        ..Slice::default()
    }
}

#[test]
fn verdict_branches() {
    let v = |i: f64, o: f64, n: usize| split_verdict(&slice(20, i), &slice(n, o));
    let (t, c) = v(1.0, 1.0, 4);
    assert!(t.contains("too few to judge") && c == DIM);
    let (t, c) = v(1.0, -0.1, 10);
    assert!(t.starts_with("Edge disappears") && c == RED);
    let (t, c) = v(1.0, 0.0, 10);
    assert!(t.starts_with("Edge disappears") && c == RED);
    let (t, c) = v(1.0, 0.5, 10);
    assert_eq!((t.as_str(), c), ("Positive in both parts.", GREEN));
    let (t, c) = v(-0.2, 0.5, 10);
    assert!(t.starts_with("Positive only in the later part") && c == GOLD);
    let (t, c) = v(0.0, 0.0, 10);
    assert_eq!((t.as_str(), c), ("No edge in either part.", MUTED));
}

#[test]
fn split_percentages_come_from_the_constant() {
    let (a, b) = split_pcts();
    assert_eq!(a as f64 / 100.0, DEFAULT_IN_SAMPLE);
    assert_eq!(a + b, 100);
}

#[test]
fn shuffle_caption_by_case() {
    let s = |per, total, skip| method_caption(Method::Shuffle, per, total, skip, 0);
    assert!(s(10, 10, 0.0).contains("every path ends at the same return"));
    assert!(s(5, 10, 0.0).contains("random sample of N of the M trades"));
    assert!(s(10, 10, 0.2).contains("missed trades make the final returns vary"));
    assert!(method_caption(Method::Bootstrap, 10, 10, 0.0, 0).starts_with("Bootstrap"));
}

#[test]
fn pending_config_commits_only_when_idle_and_changed() {
    let live = McConfig::default();
    let mut st = PendingMc::new(&live);
    let (same, none) = st.clone().committed_if_idle(false);
    assert!(none.is_none() && same == st);
    st.pending.ruin_dd = 0.7;
    let (held, none) = st.clone().committed_if_idle(true);
    assert!(none.is_none() && held.pending.ruin_dd == 0.7);
    let (done, some) = st.committed_if_idle(false);
    assert_eq!(some.map(|c| c.ruin_dd), Some(0.7));
    assert_eq!(done.pending, done.committed);
}

#[test]
fn stale_pending_is_dropped_when_live_config_changes() {
    let live = McConfig::default();
    let mut st = PendingMc::new(&live);
    st.pending.sims = 50_000;
    let mut other = live.clone();
    other.seed = 99;
    let st = st.reconciled(&other);
    assert_eq!(st.pending, other);
    // Unchanged live config keeps the in-progress edit.
    let mut st = PendingMc::new(&live);
    st.pending.sims = 50_000;
    assert_eq!(st.reconciled(&live).pending.sims, 50_000);
}

#[test]
fn band_mesh_has_two_vertices_and_two_triangles_per_step() {
    let edges = (0..5).map(|i| (Pos2::new(i as f32, 0.0), Pos2::new(i as f32, 1.0)));
    let m = band_mesh(edges, Color32::WHITE);
    assert_eq!(m.vertices.len(), 10);
    assert_eq!(m.indices.len(), 4 * 6);
    assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
}

#[test]
fn fan_range_ignores_unplotted_actual_points() {
    let mc = McResult {
        method: Method::Bootstrap,
        sims: 1,
        trades_per_path: 2,
        final_return: Default::default(),
        max_drawdown: Default::default(),
        loss_streak: Default::default(),
        prob_loss: 0.0,
        prob_ruin: 0.0,
        ruin_dd: 0.5,
        actual_return: 0.0,
        actual_max_dd: 0.0,
        actual_dd_rank: 0.0,
        bands: vec![[1.0; 5], [1.1; 5], [1.2; 5]],
        actual_path: vec![1.0, 1.1, 1.2, 9.0],
        final_hist: Vec::new(),
        dd_hist: Vec::new(),
        worst_drawdown: 0.0,
        block_len: 0,
    };
    let (lo, hi) = fan_range(&mc, 3);
    assert_eq!(lo, 0.0);
    assert!((hi - 20.0).abs() < 1e-9, "{hi}");
}

const MIXED: [f64; 8] = [0.02, -0.01, 0.03, -0.015, 0.01, -0.01, 0.025, -0.02];

fn sim(method: Method) -> McResult {
    let cfg = kronos_backtest::montecarlo::McConfig {
        method,
        sims: 1_000,
        ..Default::default()
    };
    kronos_backtest::montecarlo::simulate(&MIXED, &cfg).unwrap()
}

fn labels(mc: &McResult) -> Vec<&'static str> {
    card_cells(mc).into_iter().map(|c| c.0).collect()
}

/// Shuffle of every trade ends each path at the same return, so three cards
/// repeating that number and a one-bar histogram tell the user nothing.
#[test]
fn shuffle_cards_show_what_varies() {
    let mc = sim(Method::Shuffle);
    let l = labels(&mc);
    assert_eq!(l.len(), 10);
    assert!(l.contains(&"FINAL RETURN, EVERY PATH"));
    for gone in [
        "MEDIAN RETURN",
        "BAD CASE (5%)",
        "GOOD CASE (95%)",
        "CHANCE OF LOSS",
    ] {
        assert!(!l.contains(&gone), "{gone} repeats one number in this mode");
    }
    for want in [
        "MILD MAX DD (5%)",
        "MEDIAN MAX DD",
        "BAD MAX DD (95%)",
        "WORST MAX DD",
    ] {
        assert!(l.contains(&want), "{want}");
    }
    let cells = card_cells(&mc);
    let val = |name: &str| cells.iter().find(|c| c.0 == name).unwrap().1.0.clone();
    assert_ne!(val("MILD MAX DD (5%)"), val("WORST MAX DD"));
}

#[test]
fn blocks_caption_says_streaks_stay_together() {
    let c = method_caption(Method::Blocks, 60, 60, 0.0, 8);
    assert!(c.starts_with("Blocks"), "{c}");
    assert!(c.contains("streaks up to the block length"), "{c}");
}

/// A block as long as the whole trade list makes every path a rotation of
/// the same trades, so every path ends at the same return. The screen must say so.
#[test]
fn blocks_caption_flags_the_whole_list_block() {
    let whole = method_caption(Method::Blocks, 60, 60, 0.0, 60);
    assert!(
        whole.contains("every path ends at the same return"),
        "{whole}"
    );
    // Shorter block, more trades per path, or missed trades: finals vary again.
    for (per, skip, block) in [(60, 0.0, 59), (120, 0.0, 60), (60, 0.2, 60)] {
        let c = method_caption(Method::Blocks, per, 60, skip, block);
        assert!(!c.contains("same return"), "{per} {skip} {block}: {c}");
    }
}

#[test]
fn block_note_reads_naturally() {
    assert_eq!(block_note(0), "");
    assert_eq!(block_note(1), " Block length: 1 trade.");
    assert_eq!(block_note(8), " Block length: 8 trades.");
}

#[test]
fn a_block_length_edit_commits_once_the_pointer_is_up() {
    let live = McConfig::default();
    let mut st = PendingMc::new(&live);
    st.pending.block_len = Some(12);
    let (held, none) = st.clone().committed_if_idle(true);
    assert!(none.is_none() && held.pending.block_len == Some(12));
    let (_, some) = st.committed_if_idle(false);
    assert_eq!(some.and_then(|c| c.block_len), Some(12));
}

#[test]
fn blocks_use_the_return_spread_cards() {
    let l = labels(&sim(Method::Blocks));
    assert!(l.contains(&"MEDIAN RETURN") && l.contains(&"BAD MAX DD (95%)"));
    assert_eq!(
        side_chart(&sim(Method::Blocks)).title,
        "Final return, all paths"
    );
}

#[test]
fn block_box_reads_auto_or_a_count() {
    assert_eq!(block_text(0.0), "auto");
    assert_eq!(block_text(6.0), "6");
}

#[test]
fn bootstrap_cards_keep_the_return_spread() {
    let l = labels(&sim(Method::Bootstrap));
    assert_eq!(l.len(), 10);
    for want in [
        "MEDIAN RETURN",
        "BAD CASE (5%)",
        "GOOD CASE (95%)",
        "CHANCE OF LOSS",
    ] {
        assert!(l.contains(&want), "{want}");
    }
    assert!(!l.contains(&"FINAL RETURN, EVERY PATH"));
}

#[test]
fn side_chart_shows_drawdowns_when_finals_are_identical() {
    let shuffle = sim(Method::Shuffle);
    let chart = side_chart(&shuffle);
    assert_eq!(chart.title, "Max drawdown, all paths");
    assert_eq!(chart.bins.iter().map(|b| b.2).sum::<usize>(), 1_000);
    assert!((chart.marker - shuffle.actual_max_dd).abs() < 1e-12);
    let boot = sim(Method::Bootstrap);
    let chart = side_chart(&boot);
    assert_eq!(chart.title, "Final return, all paths");
    assert!((chart.marker - boot.actual_return).abs() < 1e-12);
}
