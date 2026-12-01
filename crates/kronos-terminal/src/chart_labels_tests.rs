// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use super::*;

#[test]
fn far_apart_levels_all_show() {
    let ys = [0.0, 30.0, 60.0, 90.0];
    assert_eq!(place_labels(&ys, &[0, 1, 2, 3], 12.0, 2.0), vec![true; 4]);
}

#[test]
fn identical_ys_show_one() {
    let ys = [50.0, 50.0, 50.0];
    let shown = place_labels(&ys, &[0, 1, 2], 12.0, 2.0);
    assert_eq!(shown.iter().filter(|s| **s).count(), 1);
    assert!(shown[0]);
}

#[test]
fn priority_order_decides() {
    let ys = [10.0, 14.0];
    assert_eq!(place_labels(&ys, &[1, 0], 12.0, 2.0), vec![false, true]);
    assert_eq!(place_labels(&ys, &[0, 1], 12.0, 2.0), vec![true, false]);
}

#[test]
fn shown_labels_keep_the_gap() {
    let ys = [0.0, 5.0, 9.0, 13.0, 14.0, 20.0, 27.0, 28.0, 41.0];
    let order: Vec<usize> = (0..ys.len()).rev().collect();
    let shown = place_labels(&ys, &order, 10.0, 2.0);
    let kept: Vec<f32> = ys
        .iter()
        .zip(&shown)
        .filter(|(_, s)| **s)
        .map(|(y, _)| *y)
        .collect();
    assert!(!kept.is_empty());
    for (i, a) in kept.iter().enumerate() {
        for b in &kept[i + 1..] {
            assert!((a - b).abs() >= 12.0, "{a} and {b} too close");
        }
    }
}

#[test]
fn empty_input_gives_empty_result() {
    assert!(place_labels(&[], &[], 12.0, 2.0).is_empty());
}

#[test]
fn bad_order_indexes_are_ignored() {
    let shown = place_labels(&[1.0, 40.0], &[7, 1], 12.0, 2.0);
    assert_eq!(shown, vec![false, true]);
}

#[test]
fn backing_rect_is_inset_around_the_text() {
    let r = backing_rect(Pos2::new(10.0, 20.0), Vec2::new(100.0, 12.0));
    assert_eq!(r.min, Pos2::new(7.0, 19.0));
    assert_eq!(r.max, Pos2::new(113.0, 33.0));
}

#[test]
fn poc_label_sits_above_its_line_at_the_right_edge() {
    let plot = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 500.0));
    let r = poc_label_rect(plot, 200.0, Vec2::new(50.0, 11.0), None, &[]);
    assert_eq!(r.right(), 1000.0 - POC_RIGHT_PAD);
    assert!(r.bottom() <= 200.0);
    assert!(r.top() > plot.top());
}

#[test]
fn poc_label_moves_below_when_the_last_price_line_crosses_it() {
    let plot = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 500.0));
    let r = poc_label_rect(plot, 200.0, Vec2::new(50.0, 11.0), Some(194.0), &[]);
    assert!(r.top() >= 200.0);
}

#[test]
fn poc_label_stays_inside_the_plot() {
    let plot = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 500.0));
    let top = poc_label_rect(plot, 2.0, Vec2::new(50.0, 11.0), None, &[]);
    assert!(top.top() >= plot.top() && top.bottom() <= plot.bottom());
    let bottom = poc_label_rect(plot, 499.0, Vec2::new(50.0, 11.0), Some(495.0), &[]);
    assert!(bottom.top() >= plot.top() && bottom.bottom() <= plot.bottom());
}

/// True when a horizontal line at `y` runs through the label or its backing.
fn crosses(r: Rect, y: f32) -> bool {
    let b = backing_rect(r.min, r.size());
    y >= b.top() && y <= b.bottom()
}

fn plot500() -> Rect {
    Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 500.0))
}

#[test]
fn poc_label_at_the_bottom_keeps_clear_of_both_lines() {
    let r = poc_label_rect(plot500(), 499.0, Vec2::new(50.0, 11.0), Some(495.0), &[]);
    assert!(r.top() >= 0.0 && r.bottom() <= 500.0, "{r:?}");
    assert!(!crosses(r, 499.0) && !crosses(r, 495.0), "{r:?}");
}

#[test]
fn poc_label_at_the_top_goes_below_its_line() {
    let r = poc_label_rect(plot500(), 2.0, Vec2::new(50.0, 11.0), None, &[]);
    assert!(r.top() >= 0.0 && r.bottom() <= 500.0, "{r:?}");
    assert!(!crosses(r, 2.0), "{r:?}");
}

#[test]
fn poc_label_never_covers_a_fib_label() {
    let size = Vec2::new(50.0, 11.0);
    let x = 1000.0 - POC_RIGHT_PAD - 70.0;
    // Fib labels right on both slots beside the POC line at 200.
    let fibs = [
        Rect::from_min_size(Pos2::new(x, 186.0), Vec2::new(70.0, 11.0)),
        Rect::from_min_size(Pos2::new(x, 203.0), Vec2::new(70.0, 11.0)),
    ];
    // With the last-price line at 150 a free slot is above both lines;
    // without it every slot is taken and the label moves left.
    for last in [Some(150.0), None] {
        let r = poc_label_rect(plot500(), 200.0, size, last, &fibs);
        let back = backing_rect(r.min, r.size());
        for f in fibs {
            assert!(
                !back.intersects(backing_rect(f.min, f.size())),
                "{r:?} on {f:?}"
            );
        }
        assert!(!crosses(r, 200.0), "{r:?}");
        assert!(last.is_none_or(|y| !crosses(r, y)), "{r:?}");
        assert!(r.left() >= 0.0, "{r:?}");
        assert_eq!(
            last.is_none(),
            r.right() < x,
            "moved left only without a free slot"
        );
    }
}

#[test]
fn poc_label_takes_a_free_slot_before_moving_left() {
    let size = Vec2::new(50.0, 11.0);
    let fib = Rect::from_min_size(Pos2::new(900.0, 186.0), Vec2::new(94.0, 11.0));
    let r = poc_label_rect(plot500(), 200.0, size, None, &[fib]);
    assert_eq!(r.right(), 1000.0 - POC_RIGHT_PAD);
    assert!(r.top() >= 200.0, "below the line, the slot above is taken");
}

#[test]
fn a_plot_lower_than_the_label_accepts_the_overlap() {
    let plot = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 8.0));
    let r = poc_label_rect(plot, 4.0, Vec2::new(50.0, 11.0), None, &[]);
    assert_eq!(r.top(), 0.0, "clamped to the top, over its line");
}
