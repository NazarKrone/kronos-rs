// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The Guide page, the tip bar and the hover help in a headless egui. The
//! whole app is drawn from `Terminal::for_test`: no data, no feed, no files,
//! and an option link whose jobs never run. No network.

use eframe::egui::{Rect, Role, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kronos_core::Bar;

use super::*;
use crate::app::Feed;
use crate::options_link::tests::FakeSource;
use crate::options_link::{Job, OptionsLink, Runner};

/// Starts jobs that never run, so nothing is fetched.
struct Silent;

impl Runner for Silent {
    fn run(&self, _job: Job) -> Result<(), String> {
        Ok(())
    }
}

const SMALL: Vec2 = Vec2::new(960.0, 600.0);
const LARGE: Vec2 = Vec2::new(1_440.0, 860.0);
/// Frames to wait after a hover, so the tooltip is up.
const HOVER_STEPS: usize = 8;

pub(crate) fn terminal() -> Terminal {
    Terminal::for_test(OptionsLink::new(FakeSource::new(), Box::new(Silent)))
}

/// 600 hourly candles that rise and fall, loaded as if from the cache, with
/// the backtest run on them.
pub(crate) fn with_bars(mut t: Terminal) -> Terminal {
    let bars = (0..600)
        .map(|k| {
            let p = 100.0 + (k as f64 * 0.37).sin() * 8.0 + k as f64 * 0.02;
            let t_ms = 1_764_000_000_000 + k as i64 * 3_600_000;
            Bar::ohlcv(t_ms, p, p + 1.5, p - 1.5, p + 0.4, 10.0)
        })
        .collect();
    t.snap = Some(crate::data::Snapshot {
        bars,
        forming: None,
        ctx: None,
        fetched_ms: 0,
        from_cache: true,
        warning: None,
    });
    t.feed = Feed::Ready;
    t.recompute();
    t
}

pub(crate) fn app_with(t: Terminal, size: Vec2) -> Harness<'static, Terminal> {
    let mut h = Harness::builder()
        .with_size(size)
        .with_context_setup(crate::theme::install)
        .build_ui_state(|ui, t: &mut Terminal| crate::panels::draw(t, ui), t);
    h.run_steps(3);
    h
}

fn app(size: Vec2) -> Harness<'static, Terminal> {
    app_with(terminal(), size)
}

/// Clicks the button labelled `label` that sits furthest left.
fn click_leftmost(h: &mut Harness<'static, Terminal>, label: &str) {
    let rect = |n: &egui_kittest::Node| n.rect().left();
    let node = h
        .query_all_by_role_and_label(Role::Button, label)
        .min_by(|a, b| rect(a).total_cmp(&rect(b)))
        .unwrap_or_else(|| panic!("no button {label}"));
    node.click();
    h.run_steps(3);
}

/// The rail's Guide entry: the "Guide" button at the far left.
fn open_guide(h: &mut Harness<'static, Terminal>) {
    click_leftmost(h, "Guide");
    assert!(h.state().view == View::Guide);
}

fn shows<S>(h: &Harness<'static, S>, text: &str) -> bool {
    h.query_by_label(text).is_some()
}

fn all_tips() -> [&'static str; 5] {
    [
        Screen::Chart,
        Screen::Builder,
        Screen::Presets,
        Screen::Results,
        Screen::Options,
    ]
    .map(help::tip)
}

// ------------------------------------------------------------------ pure

#[test]
fn each_view_has_its_screen_and_the_guide_none() {
    assert_eq!(screen_of(View::Chart, Side::Nodes), Some(Screen::Chart));
    assert_eq!(screen_of(View::Graph, Side::Nodes), Some(Screen::Builder));
    assert_eq!(screen_of(View::Graph, Side::Presets), Some(Screen::Presets));
    assert_eq!(
        screen_of(View::Results, Side::Presets),
        Some(Screen::Results)
    );
    assert_eq!(screen_of(View::Options, Side::Nodes), Some(Screen::Options));
    assert_eq!(screen_of(View::Guide, Side::Nodes), None);
    assert_eq!(screen_of(View::Guide, Side::Presets), None);
}

#[test]
fn table_columns_fill_the_text_column_with_a_narrower_first() {
    assert!(col_widths(700.0, 0).is_empty());
    assert_eq!(col_widths(700.0, 1), vec![700.0]);
    for n in [2, 3] {
        let w = col_widths(TEXT_W, n);
        assert_eq!(w.len(), n);
        let total: f32 = w.iter().sum::<f32>() + COL_GAP * (n - 1) as f32;
        assert!((total - TEXT_W).abs() < 0.01, "{n} columns: {w:?}");
        assert!(w[0] < w[1], "{w:?}");
        assert!(w[1..].iter().all(|x| *x == w[1]), "{w:?}");
    }
}

#[test]
fn a_help_key_without_text_keeps_the_fallback() {
    assert_eq!(
        text_or("Coin", "x"),
        help::control("Coin").unwrap_or("none")
    );
    assert_eq!(text_or("No such control", "fallback"), "fallback");
}

// ----------------------------------------------------------------- guide

#[test]
fn the_rail_entry_opens_the_guide() {
    let mut h = app(LARGE);
    assert!(h.state().view == View::Chart);
    open_guide(&mut h);
    h.get_by_role_and_label(Role::Label, "Guide");
    h.get_by_label(TIPS_CHECKBOX);
}

#[test]
fn the_guide_renders_every_section_title() {
    let mut h = app(LARGE);
    open_guide(&mut h);
    let titles: Vec<&str> = crate::guide_text::sections()
        .iter()
        .map(|s| s.title)
        .collect();
    assert_eq!(titles.len(), 12);
    for title in titles {
        assert!(shows(&h, title), "section {title} is not on the page");
    }
    for (text, _) in JUMPS {
        h.get_by_role_and_label(Role::Button, text);
    }
}

#[test]
fn each_jump_button_changes_the_view() {
    let want = [
        (View::Chart, Side::Nodes),
        (View::Graph, Side::Nodes),
        (View::Graph, Side::Nodes),
        (View::Results, Side::Nodes),
        (View::Options, Side::Nodes),
    ];
    for ((text, j), (view, side)) in JUMPS.into_iter().zip(want) {
        let mut t = terminal();
        // From the Presets list, so "Open the builder" has a side to change.
        t.builder.side = Side::Presets;
        let mut h = app_with(t, LARGE);
        open_guide(&mut h);
        let before = h.state().presets.len();
        h.get_by_role_and_label(Role::Button, text).click();
        h.run_steps(3);
        let st = h.state();
        assert!(st.view == view, "{text} did not open its screen");
        if view == View::Graph {
            assert!(st.builder.side == side, "{text} left the wrong side list");
        }
        let added = usize::from(j == Jump::NewStrategy);
        assert_eq!(st.presets.len(), before + added, "{text}");
        if added == 1 {
            assert_eq!(st.preset().name, crate::app::NEW_STRATEGY_NAME);
        }
    }
}

#[test]
fn the_checkbox_turns_the_tip_bar_off_and_on() {
    let mut h = app(LARGE);
    open_guide(&mut h);
    h.get_by_label(TIPS_CHECKBOX).click();
    h.run_steps(3);
    assert!(!h.state().tips);
    h.get_by_label(TIPS_CHECKBOX).click();
    h.run_steps(3);
    assert!(h.state().tips);
}

// --------------------------------------------------------------- tip bar

#[test]
fn the_tip_bar_shows_the_tip_of_the_screen_on_view() {
    let mut h = app(LARGE);
    assert!(shows(&h, help::tip(Screen::Chart)), "chart tip");
    for (rail, screen) in [
        ("Builder", Screen::Builder),
        ("Presets", Screen::Presets),
        ("Results", Screen::Results),
        ("Options", Screen::Options),
        ("Chart", Screen::Chart),
    ] {
        click_leftmost(&mut h, rail);
        let tip = help::tip(screen);
        assert!(shows(&h, tip), "{rail} shows no tip");
        let others = all_tips().into_iter().filter(|t| *t != tip);
        assert!(
            others.into_iter().all(|t| !shows(&h, t)),
            "{rail}: two tips"
        );
    }
}

#[test]
fn hide_tips_removes_the_bar_on_every_screen() {
    let mut h = app(LARGE);
    h.get_by_role_and_label(Role::Button, "Hide tips").click();
    h.run_steps(3);
    assert!(!h.state().tips);
    for rail in ["Chart", "Builder", "Presets", "Results", "Options"] {
        click_leftmost(&mut h, rail);
        assert!(all_tips().iter().all(|t| !shows(&h, t)), "{rail}");
        assert!(h.query_by_label("Hide tips").is_none(), "{rail}");
    }
}

#[test]
fn the_guide_has_no_tip_bar() {
    let mut h = app(LARGE);
    assert!(h.state().tips);
    open_guide(&mut h);
    assert!(all_tips().iter().all(|t| !shows(&h, t)));
    assert!(h.query_by_label("Hide tips").is_none());
    assert_eq!(
        h.query_all_by_role_and_label(Role::Button, "Guide").count(),
        1
    );
}

#[test]
fn the_tip_bar_guide_button_opens_the_guide() {
    let mut h = app(LARGE);
    let rightmost = h
        .query_all_by_role_and_label(Role::Button, "Guide")
        .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .map(|n| n.rect());
    let at = rightmost.unwrap_or(Rect::NOTHING);
    assert!(
        at.left() > 400.0,
        "the tip bar button sits at the right end"
    );
    h.query_all_by_role_and_label(Role::Button, "Guide")
        .find(|n| n.rect() == at)
        .unwrap_or_else(|| panic!("no tip bar Guide button"))
        .click();
    h.run_steps(3);
    assert!(h.state().view == View::Guide);
}

#[test]
fn at_the_smallest_window_the_tip_wraps_before_its_buttons() {
    for size in [SMALL, LARGE] {
        let h = app(size);
        let tip = h.get_by_label(help::tip(Screen::Chart)).rect();
        let hide = h.get_by_role_and_label(Role::Button, "Hide tips").rect();
        let guide = h
            .query_all_by_role_and_label(Role::Button, "Guide")
            .map(|n| n.rect())
            .fold(
                Rect::NOTHING,
                |a, r| if r.left() > a.left() { r } else { a },
            );
        assert!(
            tip.right() <= guide.left(),
            "{size:?}: {tip:?} runs under {guide:?}"
        );
        assert!(guide.right() <= hide.left(), "{size:?}");
        assert!(hide.right() <= size.x, "{size:?}: {hide:?}");
        if size == SMALL {
            assert!(
                tip.height() > 20.0,
                "the chart tip wraps at 960 px: {tip:?}"
            );
        }
    }
}

#[test]
fn the_tip_bar_leaves_the_bars_above_in_place() {
    for size in [SMALL, LARGE] {
        let place = |tips: bool| {
            let mut t = terminal();
            t.tips = tips;
            let h = app_with(t, size);
            [
                "Coin",
                "Strategy",
                "Manual",
                "Auto (paper)",
                "Enter trade",
                "Replay",
                "1h",
            ]
            .map(|l| h.get_by_label(l).rect())
        };
        assert_eq!(place(true), place(false), "{size:?}");
    }
}

// ----------------------------------------------------------------- hover

#[test]
fn hovering_a_results_card_shows_its_explanation() {
    let mut t = with_bars(terminal());
    assert!(t.report.is_some(), "{:?}", t.preset_error);
    t.view = View::Results;
    let mut h = app_with(t, LARGE);
    let text = help::card("TOTAL RETURN").unwrap_or_default();
    assert!(!shows(&h, text));
    h.get_by_label("TOTAL RETURN").hover();
    h.run_steps(HOVER_STEPS);
    assert!(shows(&h, text), "no explanation on hover");
}

#[test]
fn hovering_a_result_tab_shows_its_explanation() {
    let mut t = with_bars(terminal());
    t.view = View::Results;
    let mut h = app_with(t, LARGE);
    let text = help::tab("Stress test").unwrap_or_default();
    h.get_by_role_and_label(Role::Tab, "Stress test").hover();
    h.run_steps(HOVER_STEPS);
    assert!(shows(&h, text), "no explanation on hover");
}

#[test]
fn the_nine_switches_carry_their_help_text() {
    struct Chart(crate::chart::ChartState);
    let mut h = Harness::builder()
        .with_size(Vec2::new(300.0, 600.0))
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            |ui, s: &mut Chart| crate::chart_flow::toggle_column(ui, &mut s.0),
            Chart(crate::chart::ChartState::default()),
        );
    h.run_steps(2);
    let names = [
        "BB", "FIB", "SIG", "TRD", "DELTA", "PROF", "FP", "AVWAP", "GEX",
    ];
    assert!(
        names
            .iter()
            .all(|n| !shows(&h, crate::chart_flow::switch_hover(n)))
    );
    for name in names {
        let text = help::switch(name).unwrap_or_else(|| panic!("{name} has no help"));
        assert_eq!(crate::chart_flow::switch_hover(name), text);
        h.get_by_label(name).hover();
        h.run_steps(HOVER_STEPS);
        assert!(shows(&h, text), "{name} shows no explanation on hover");
    }
}

#[test]
fn a_hovered_control_shows_its_help_and_still_clicks_the_same() {
    let mut h = app(LARGE);
    let text = help::control("Auto (paper)").unwrap_or_default();
    h.get_by_label("Auto (paper)").hover();
    h.run_steps(HOVER_STEPS);
    assert!(shows(&h, text), "no explanation on hover");
    assert!(
        h.state().mode == crate::app::Mode::Manual,
        "a hover changes nothing"
    );
    h.get_by_label("Auto (paper)").click();
    h.run_steps(3);
    assert!(h.state().mode == crate::app::Mode::Auto);
}

// ----------------------------------------------------------------- sizes

#[test]
fn every_screen_renders_at_both_window_sizes() {
    let screens = [
        (View::Chart, Side::Nodes),
        (View::Graph, Side::Nodes),
        (View::Graph, Side::Presets),
        (View::Results, Side::Nodes),
        (View::Options, Side::Nodes),
        (View::Guide, Side::Nodes),
    ];
    for size in [SMALL, LARGE] {
        for loaded in [false, true] {
            for (view, side) in screens {
                let mut t = terminal();
                if loaded {
                    t = with_bars(t);
                }
                (t.view, t.builder.side) = (view, side);
                let mut h = app_with(t, size);
                h.run_steps(2);
                let tip = screen_of(view, side).map(help::tip);
                assert_eq!(tip.is_some_and(|t| shows(&h, t)), tip.is_some());
            }
        }
    }
}

#[test]
fn the_share_panel_opens_below_the_builder_bar_with_or_without_tips() {
    for tips in [false, true] {
        for size in [SMALL, LARGE] {
            let mut t = terminal();
            (t.view, t.tips) = (View::Graph, tips);
            let mut h = app_with(t, size);
            let bar_bottom = h.state().builder.top_bar_bottom;
            let organize = h.get_by_role_and_label(Role::Button, "Organize").rect();
            assert!(bar_bottom > organize.bottom(), "{tips} {size:?}");
            assert_eq!(
                crate::builder::share_top(bar_bottom) == 132.0,
                !tips,
                "{bar_bottom}"
            );
            h.state_mut().builder.share_open = true;
            h.run_steps(3);
            let copy = h
                .get_by_role_and_label(Role::Button, "Copy strategy")
                .rect();
            assert!(copy.top() > organize.bottom(), "{tips} {size:?}: {copy:?}");
            h.get_by_role_and_label(Role::Button, "Organize");
        }
    }
}

#[test]
fn a_table_row_with_long_text_never_runs_into_the_row_below() {
    const A: &str = "The first long cell wraps over several lines when its column is narrow, and it used to be drawn over the row below it.";
    const C: &str = "The third long cell wraps as well, so the test also covers a tall row that follows a short one in the same table.";
    let mut h = Harness::builder()
        .with_size(Vec2::new(420.0, 700.0))
        .build_ui(|ui| {
            let rows: &[&[&str]] = &[&["First", A], &["Second", "Short."], &["Third", C]];
            table(ui, &["Word", "Meaning"], rows);
        });
    h.run();
    let rect = |label: &str| h.get_by_label(label).rect();
    assert!(
        rect(A).height() > 40.0,
        "the long cell wrapped: {:?}",
        rect(A)
    );
    // Each row starts below everything in the row above it.
    assert!(rect("Word").bottom() <= rect("First").top());
    assert!(
        rect(A).bottom() <= rect("Second").top(),
        "row 1 runs into row 2"
    );
    assert!(rect(A).bottom() <= rect("Short.").top());
    assert!(rect("Short.").bottom() <= rect("Third").top());
    assert!(rect("Second").bottom() <= rect(C).top());
    // The cells of one row start on the same line.
    assert!((rect("First").top() - rect(A).top()).abs() < 1.0);
}
