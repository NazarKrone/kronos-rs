// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The order flow source on screen, in a headless egui: the chips in Bot
//! settings and the chart with a filled delta strip. No network.

use eframe::egui::{Role, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;

const SMALL: Vec2 = Vec2::new(960.0, 600.0);
const LARGE: Vec2 = Vec2::new(1_440.0, 860.0);

/// Every text the last frame painted.
fn painted(h: &Harness<'static, Terminal>) -> Vec<String> {
    use eframe::egui::Shape;
    fn walk(s: &Shape, out: &mut Vec<String>) {
        match s {
            Shape::Text(t) => out.push(t.galley.text().to_string()),
            Shape::Vec(v) => v.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    h.output()
        .shapes
        .iter()
        .for_each(|c| walk(&c.shape, &mut out));
    out
}

fn click(h: &mut Harness<'static, Terminal>, label: &str) {
    h.query_by_role_and_label(Role::Button, label)
        .unwrap_or_else(|| panic!("no button {label}"))
        .click();
    h.run_steps(3);
}

#[test]
fn the_chips_in_bot_settings_flip_the_source() {
    let src: Arc<FakeSource> = Arc::default();
    let mut t = terminal_on(&src, "1h");
    t.settings_open = true;
    let mut h = crate::guide::tests::app_with(t, LARGE);
    assert!(h.query_by_label("Order flow from").is_some());
    assert!(h.query_by_label(BINANCE_ABOUT).is_some());
    click(&mut h, "Recorded here");
    assert_eq!(h.state().history.from, FlowFrom::Recorded);
    assert!(h.query_by_label(RECORDED_ABOUT).is_some());
    assert!(h.query_by_label(BINANCE_ABOUT).is_none());
    click(&mut h, "Binance futures");
    assert_eq!(h.state().history.from, FlowFrom::Binance);
    assert!(h.query_by_label(BINANCE_ABOUT).is_some());
    assert_eq!(src.calls(), 0, "drawing and clicking fetch nothing");
}

#[test]
fn the_chart_draws_a_filled_delta_strip_at_both_window_sizes() {
    for size in [SMALL, LARGE] {
        let src: Arc<FakeSource> = Arc::default();
        let mut t = crate::guide::tests::with_bars(terminal_on(&src, "1h"));
        let opens = opens(t.bars());
        src.set("BTC", "1h", flows(&opens, HOUR, 5.0));
        frames(&mut t, 2);
        assert!(splits(&t).iter().all(Option::is_some));
        let h = crate::guide::tests::app_with(t, size);
        let texts = painted(&h);
        assert!(
            texts.iter().any(|x| x == BINANCE_LABEL),
            "{size:?}: {texts:?}"
        );
        assert!(!texts.iter().any(|x| x == LOADING_TEXT || x == NONE_TEXT));
    }
}

#[test]
fn the_chart_says_it_is_loading_until_the_history_arrives() {
    let src: Arc<FakeSource> = Arc::default();
    let mut t = crate::guide::tests::with_bars(terminal_on(&src, "1h"));
    t.history = quiet_history();
    frames(&mut t, 1);
    let texts = painted(&crate::guide::tests::app_with(t, LARGE));
    assert!(texts.iter().any(|x| x == LOADING_TEXT), "{texts:?}");
    assert!(texts.iter().any(|x| x == BINANCE_LABEL), "{texts:?}");
}

#[test]
fn with_recorded_here_the_chart_keeps_its_old_texts() {
    let src: Arc<FakeSource> = Arc::default();
    let mut t = crate::guide::tests::with_bars(terminal_on(&src, "1h"));
    t.history.from = FlowFrom::Recorded;
    t.flow_apply();
    let texts = painted(&crate::guide::tests::app_with(t, LARGE));
    assert!(texts.iter().any(|x| x == RECORDED_LABEL), "{texts:?}");
    assert!(texts.iter().any(|x| x == EMPTY_TEXT), "{texts:?}");
}
