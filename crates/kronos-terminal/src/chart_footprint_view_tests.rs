// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The cache key, the cell labels, the zoom limit and where candles sit.

use super::*;
use eframe::egui::epaint::TextShape;

fn src(rec: &Recorder, step_ms: i64) -> FlowSource<'_> {
    FlowSource { rec, step_ms }
}

fn cells_of(c: Option<&FpCandle>) -> Option<Vec<FpCell>> {
    c.map(|c| c.cells.clone())
}

// ------------------------------------------------------------ the cache key

#[test]
fn a_longer_candle_with_the_same_open_and_row_step_is_built_again() {
    let rec = recorder_for(4, &[]);
    let one = aligned(0);
    let two = Bar {
        volume: aligned(0).volume + aligned(1).volume,
        ..aligned(0)
    };
    let mut cache = FpCache::default();
    let first = cells_of(cached(&mut cache, &src(&rec, MIN), &one, 0.5));
    assert!(first.is_some());
    assert_eq!(first, rec.footprint(&one, MIN, 0.5));
    let second = cells_of(cached(&mut cache, &src(&rec, 2 * MIN), &two, 0.5));
    assert!(second.is_some());
    assert_eq!(second, rec.footprint(&two, 2 * MIN, 0.5));
    assert_ne!(first, second, "the 2m candle holds two minutes");
}

#[test]
fn another_recorder_at_the_same_version_is_built_again() {
    let a = recorder_for(4, &[]);
    let b = recorder_for(5, &[0]);
    assert_eq!(
        a.version(),
        b.version(),
        "the case the cache must not mix up"
    );
    let bar = aligned(0);
    let mut cache = FpCache::default();
    assert!(cached(&mut cache, &src(&a, MIN), &bar, 0.5).is_some());
    assert!(cached(&mut cache, &src(&b, MIN), &bar, 0.5).is_none());
}

#[test]
fn a_candle_whose_volume_changed_is_checked_again() {
    let rec = recorder_for(2, &[]);
    let good = aligned(0);
    let off = Bar {
        volume: good.volume * 1.5,
        ..good
    };
    let mut cache = FpCache::default();
    assert!(cached(&mut cache, &src(&rec, MIN), &good, 0.5).is_some());
    assert!(
        cached(&mut cache, &src(&rec, MIN), &off, 0.5).is_none(),
        "the 2% check runs again"
    );
}

#[test]
fn the_cell_labels_are_built_once_with_the_cells() {
    let rec = recorder_for(2, &[]);
    let mut cache = FpCache::default();
    let c = cached(&mut cache, &src(&rec, MIN), &aligned(1), 0.5).unwrap();
    assert_eq!(c.labels.len(), c.cells.len());
    for (l, cell) in c.labels.iter().zip(&c.cells) {
        assert_eq!(l, &cell_labels(cell));
    }
    cached(&mut cache, &src(&rec, MIN), &aligned(1), 0.5);
    assert_eq!(cache.builds, 1);
}

// ------------------------------------------------------------ the labels

#[test]
fn a_label_is_the_widest_form_that_fits_or_none() {
    let forms = cell_labels(&cell(0.0, 1.0, 340.0, 1200.0));
    assert_eq!(forms, ["1.2K x 340".to_string(), "1.2Kx340".to_string()]);
    let pick = |n: usize| {
        pick_label(forms.iter().map(String::as_str), |s: &&str| {
            s.chars().count() <= n
        })
    };
    assert_eq!(pick(10), Some("1.2K x 340"));
    assert_eq!(pick(9), Some("1.2Kx340"));
    assert_eq!(pick(7), None);
}

fn text_shapes(shapes: &[ClippedShape]) -> Vec<(TextShape, Rect)> {
    fn walk(s: &Shape, clip: Rect, out: &mut Vec<(TextShape, Rect)>) {
        match s {
            Shape::Text(t) => out.push((t.clone(), clip)),
            Shape::Vec(v) => v.iter().for_each(|x| walk(x, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes
        .iter()
        .for_each(|c| walk(&c.shape, c.clip_rect, &mut out));
    out
}

fn all_labels(n: usize) -> Vec<String> {
    (0..=n)
        .flat_map(|i| {
            i_rows(i)
                .into_iter()
                .flat_map(|(k, (b, s))| cell_labels(&cell(k as f64, k as f64 + 1.0, b, s)))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn no_cell_text_is_ever_cut_by_its_cell() {
    let labels = all_labels(60);
    let mut drawn = 0;
    for visible in [9, 12, 20, 24, 26, 30] {
        let (shapes, _) = chart_run(Run {
            visible,
            width: 1400.0,
            ..Run::default()
        });
        for (t, clip) in text_shapes(&shapes) {
            if !labels.contains(&t.galley.text().to_string()) {
                continue;
            }
            drawn += 1;
            let r = t.galley.rect.translate(t.pos.to_vec2());
            assert!(
                r.left() >= clip.left() - 0.5 && r.right() <= clip.right() + 0.5,
                "{visible}: '{}' is {} px wide in a {} px cell",
                t.galley.text(),
                r.width(),
                clip.width()
            );
        }
    }
    assert!(drawn > 0, "some labels fit");
}

// ------------------------------------------------------------ the zoom limit

#[test]
fn the_footprint_may_zoom_closer_than_plain_candles() {
    assert_eq!(min_visible(false), crate::chart::MIN_VISIBLE);
    assert_eq!(min_visible(true), FP_MIN_VISIBLE);
    // The smallest window leaves a plot of about 788 px.
    assert!(fits(788.0 / FP_MIN_VISIBLE as f32));
}

#[test]
fn at_the_smallest_window_the_footprint_shows_once_zoomed_in() {
    let (shapes, visible) = chart_run(Run {
        width: 862.0,
        visible: 3,
        ..Run::default()
    });
    assert_eq!(visible, FP_MIN_VISIBLE);
    let t = texts(&shapes);
    assert!(!t.iter().any(|x| x == NARROW_TEXT || x == TOO_NARROW_TEXT));
    let mine = all_labels(60);
    assert!(t.iter().any(|x| mine.contains(x)), "{t:?}");
}

#[test]
fn plain_candles_keep_their_zoom_limit() {
    let (_, visible) = chart_run(Run {
        on: false,
        visible: 3,
        ..Run::default()
    });
    assert_eq!(visible, crate::chart::MIN_VISIBLE);
}

#[test]
fn fully_zoomed_in_and_still_narrow_says_the_window_is_too_narrow() {
    assert_eq!(note_text(false, 0, true), Some(TOO_NARROW_TEXT));
    assert_eq!(note_text(false, 0, false), Some(NARROW_TEXT));
    assert_eq!(note_text(true, 0, true), Some(EMPTY_TEXT));
    assert_eq!(note_text(true, 2, true), None);
    let t = texts(
        &chart_run(Run {
            width: 300.0,
            visible: 3,
            ..Run::default()
        })
        .0,
    );
    assert!(t.iter().any(|x| x == TOO_NARROW_TEXT), "{t:?}");
    assert!(!t.iter().any(|x| x == NARROW_TEXT));
}

// ------------------------------------------------------------ candle places

/// x of every green wick, the closed candles and the forming one, left to right.
fn green_wicks(shapes: &[ClippedShape]) -> Vec<f32> {
    let colours = [GREEN, GREEN.gamma_multiply(0.35)];
    let mut xs: Vec<f32> = shapes
        .iter()
        .filter_map(|c| match &c.shape {
            Shape::LineSegment { points, stroke }
                if points[0].x == points[1].x && colours.contains(&stroke.color) =>
            {
                Some(points[0].x)
            }
            _ => None,
        })
        .collect();
    xs.sort_by(f32::total_cmp);
    xs
}

#[test]
fn candles_without_a_footprint_sit_where_the_footprint_candles_sit() {
    let (shapes, _) = chart_run(Run {
        n: 10,
        end: 10,
        visible: 12,
        skip: vec![8],
        forming: true,
        ..Run::default()
    });
    let xs = green_wicks(&shapes);
    assert_eq!(xs.len(), 11, "ten closed candles and the forming one");
    let gap = xs[1] - xs[0];
    for w in xs.windows(2) {
        assert!((w[1] - w[0] - gap).abs() < 0.01, "{xs:?}");
    }
}

// ------------------------------------------------------------ row height

fn is_round(n: u32) -> bool {
    let mut m = n;
    // At most ten rounds: u32 has ten digits.
    while m >= 10 && m.is_multiple_of(10) {
        m /= 10;
    }
    matches!(m, 1 | 2 | 5)
}

#[test]
fn the_row_multiple_is_a_round_number_that_holds_while_panning() {
    for (step, ppu) in [
        (0.01, 7.3),
        (0.5, 3.1),
        (10.0, 0.37),
        (1.0, 12.99),
        (0.1, 1.23),
    ] {
        let n = row_multiple(step, ppu).unwrap();
        assert!(is_round(n), "{n}");
        assert!(f64::from(n) * step * ppu >= f64::from(MIN_ROW_H));
    }
    // A 1% wider price range while panning keeps the rows.
    assert_eq!(row_multiple(0.1, 1.23), row_multiple(0.1, 1.23 / 1.01));
    assert_eq!(row_multiple(0.1, 1.23), Some(200));
}
