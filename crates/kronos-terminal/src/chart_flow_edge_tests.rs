// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The notes at the pane edges about lines out of view: which side a value
//! is on, the AVWAP note text, and the stacker shared by AVWAP and GEX.

use super::*;

#[test]
fn a_value_outside_the_pane_is_above_or_below_and_inside_is_none() {
    // Screen y grows downward: a smaller y is higher on screen.
    assert_eq!(outside_view(90.0, 100.0, 400.0), Some(true));
    assert_eq!(outside_view(401.0, 100.0, 400.0), Some(false));
    assert_eq!(
        outside_view(100.0, 100.0, 400.0),
        None,
        "on the top edge is in view"
    );
    assert_eq!(
        outside_view(400.0, 100.0, 400.0),
        None,
        "on the bottom edge is in view"
    );
    assert_eq!(outside_view(250.0, 100.0, 400.0), None);
    assert_eq!(outside_view(f32::NAN, 100.0, 400.0), None);
    assert_eq!(outside_view(f32::INFINITY, 100.0, 400.0), None);
}

#[test]
fn the_off_screen_avwap_note_names_the_value_and_the_side() {
    assert_eq!(
        avwap_edge_text(59259.9, true),
        format!("AVWAP {}, above the view", crate::fmt::px(59259.9))
    );
    assert_eq!(
        avwap_edge_text(57100.0, false),
        format!("AVWAP {}, below the view", crate::fmt::px(57100.0))
    );
}

/// A pane 100 px to 400 px high showing prices 90 to 110.
fn pane() -> Pane {
    Pane {
        rect: Rect::from_min_max(Pos2::new(0.0, 100.0), Pos2::new(600.0, 400.0)),
        lo: 90.0,
        hi: 110.0,
    }
}

#[test]
fn the_avwap_note_uses_the_newest_value_and_only_when_it_is_out_of_view() {
    let p = pane();
    let note = avwap_edge_note(&p, &[100.0, 120.0, f64::NAN]).expect("above");
    assert_eq!(note.text, avwap_edge_text(120.0, true));
    assert!(note.above);
    assert_eq!(note.color, SIGNAL);
    let below = avwap_edge_note(&p, &[120.0, 80.0]).expect("below");
    assert!(!below.above);
    assert_eq!(avwap_edge_note(&p, &[120.0, 100.0]), None, "in view");
    assert_eq!(avwap_edge_note(&p, &[f64::NAN]), None);
    assert_eq!(avwap_edge_note(&p, &[]), None);
}

#[test]
fn one_note_sits_at_the_edge_pad() {
    let r = pane().rect;
    assert_eq!(edge_note_tops(r, &[(true, 12.0)]), [100.0 + EDGE_PAD]);
    assert_eq!(
        edge_note_tops(r, &[(false, 12.0)]),
        [400.0 - EDGE_PAD - 12.0]
    );
    assert!(edge_note_tops(r, &[]).is_empty());
}

#[test]
fn notes_stack_from_their_edge_inward_without_overlap() {
    let r = pane().rect;
    let notes = [
        (true, 12.0),
        (false, 12.0),
        (true, 14.0),
        (false, 10.0),
        (true, 12.0),
    ];
    let tops = edge_note_tops(r, &notes);
    // Above: from the top down, in the order given.
    assert_eq!(tops[0], 106.0);
    assert_eq!(tops[2], 106.0 + 12.0 + EDGE_GAP);
    assert_eq!(tops[4], tops[2] + 14.0 + EDGE_GAP);
    // Below: from the bottom up, in the order given.
    assert_eq!(tops[1], 394.0 - 12.0);
    assert_eq!(tops[3], tops[1] - EDGE_GAP - 10.0);
    let mut spans: Vec<(f32, f32)> = tops
        .iter()
        .zip(&notes)
        .map(|(t, (_, h))| (*t, t + h))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    for w in spans.windows(2) {
        assert!(w[1].0 - w[0].1 >= EDGE_GAP, "{spans:?}");
    }
    assert!(spans.iter().all(|(t, b)| *t >= r.top() && *b <= r.bottom()));
}
