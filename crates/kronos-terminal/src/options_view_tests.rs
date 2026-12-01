// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The Options page in a headless egui: the rail entry, the chips, the three
//! states and the two window sizes. A scripted source answers; no network.

use std::sync::Arc;

use eframe::egui::{Pos2, Role, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kronos_options::Venue;

use super::*;
use crate::app::View;
use crate::builder::Side;
use crate::options_link::tests::{FakeSource, T0, inline_link, page, trade};
use crate::options_link::{Job, NOT_LISTED, Runner};

struct State {
    link: OptionsLink,
    coin: String,
    now: i64,
    view: View,
    side: Side,
    with_rail: bool,
}

/// Starts jobs that never answer, so the page stays on its first state.
struct SilentRunner;

impl Runner for SilentRunner {
    fn run(&self, _job: Job) -> Result<(), String> {
        Ok(())
    }
}

fn state(link: OptionsLink, with_rail: bool) -> State {
    State {
        link,
        coin: "BTC".into(),
        now: T0,
        view: if with_rail {
            View::Chart
        } else {
            View::Options
        },
        side: Side::Nodes,
        with_rail,
    }
}

/// Each frame moves the clock 1 ms, like a page that is open.
fn harness_of(s: State, size: Vec2) -> Harness<'static, State> {
    let mut h = Harness::builder()
        .with_size(size)
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            |ui, s: &mut State| {
                if s.with_rail {
                    crate::panels::rail_nav(ui, &mut s.view, &mut s.side);
                }
                if s.view == View::Options {
                    s.now += 1;
                    show_with(ui, &mut s.link, &s.coin, s.now);
                }
            },
            s,
        );
    h.run_steps(3);
    h
}

fn harness(src: &Arc<FakeSource>) -> Harness<'static, State> {
    harness_of(state(inline_link(src), false), Vec2::new(1_440.0, 860.0))
}

fn click(h: &mut Harness<'static, State>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

#[test]
fn clicking_the_rail_entry_opens_the_page() {
    let src = FakeSource::new();
    let mut h = harness_of(state(inline_link(&src), true), Vec2::new(1_440.0, 860.0));
    assert!(h.state().view == View::Chart);
    assert!(
        src.chain_calls().is_empty(),
        "nothing is fetched before the page opens"
    );
    h.get_by_role_and_label(Role::Button, "Options").click();
    h.run_steps(3);
    assert!(h.state().view == View::Options);
    assert_eq!(src.chain_calls().len(), 1);
    h.get_by_label("Strikes within 25% of spot. 10 options used, 2 skipped.");
    h.get_by_label("10 options, 12:00:00 UTC");
}

#[test]
fn the_source_expiries_and_blocks_chips_change_the_link() {
    let src = FakeSource::new();
    let mut h = harness(&src);
    click(&mut h, "Deribit");
    assert_eq!(h.state().link.venue(), Venue::Deribit);
    click(&mut h, "30 d");
    assert_eq!(h.state().link.max_days(), Some(30.0));
    click(&mut h, "7 d");
    assert_eq!(h.state().link.max_days(), Some(7.0));
    click(&mut h, "All");
    assert_eq!(h.state().link.max_days(), None);
    click(&mut h, "Blocks");
    assert!(!h.state().link.include_blocks());
    click(&mut h, "Bybit");
    assert_eq!(h.state().link.venue(), Venue::Bybit);
    h.get_by_role_and_label(Role::Button, "Refresh");
}

#[test]
fn the_page_says_loading_before_the_first_answer() {
    let link = OptionsLink::new(FakeSource::new(), Box::new(SilentRunner));
    let h = harness_of(state(link, false), Vec2::new(1_440.0, 860.0));
    h.get_by_label("Loading option data from Bybit.");
    h.get_by_label("Loading");
}

#[test]
fn the_page_says_when_no_options_are_listed() {
    let src = FakeSource::new();
    src.push_chain(Err(NOT_LISTED.into()));
    let h = harness(&src);
    h.get_by_label("No options are listed for BTC on Bybit.");
}

#[test]
fn a_bad_coin_name_reads_as_not_listed() {
    let mut s = state(inline_link(&FakeSource::new()), false);
    s.coin = "not/a coin".into();
    let h = harness_of(s, Vec2::new(1_440.0, 860.0));
    h.get_by_label("No options are listed for not/a coin on Bybit.");
}

#[test]
fn an_error_without_data_says_when_it_tries_again() {
    let src = FakeSource::new();
    src.push_chain(Err("timeout".into()));
    src.push_trades(Err("timeout".into()));
    let h = harness(&src);
    h.get_by_label("Could not load from Bybit: timeout. Next try in 60 s.");
}

#[test]
fn an_error_with_old_data_keeps_the_data_and_adds_one_red_line() {
    let src = FakeSource::new();
    let mut h = harness(&src);
    src.push_chain(Err("timeout".into()));
    h.state_mut().now = T0 + 60_000;
    h.run_steps(3);
    h.get_by_label("Could not load from Bybit: timeout. Next try in 60 s.");
    h.get_by_label("Strikes within 25% of spot. 10 options used, 2 skipped.");
}

#[test]
fn the_deribit_sentence_shows_only_for_deribit() {
    let src = FakeSource::new();
    let mut h = harness(&src);
    assert!(h.query_by_label_contains("8 hours late").is_none());
    h.get_by_label_contains("For crypto that is an assumption, not a measurement.");
    click(&mut h, "Deribit");
    h.get_by_label_contains("Deribit publishes open interest 8 hours late.");
    assert!(h.query_by_label_contains("only its latest 1,000").is_none());
}

fn with_trades() -> Arc<FakeSource> {
    let src = FakeSource::new();
    let trades = vec![
        trade("a", T0 - 3_600_000, true, true, false),
        trade("b", T0 - 1_800_000, false, false, false),
        trade("c", T0 - 60_000, true, true, true),
    ];
    src.push_trades(Ok(page(trades, true)));
    src
}

#[test]
fn the_page_renders_at_both_window_sizes() {
    for size in [Vec2::new(960.0, 600.0), Vec2::new(1_440.0, 860.0)] {
        let src = with_trades();
        let mut h = harness_of(state(inline_link(&src), true), size);
        h.get_by_role_and_label(Role::Button, "Options").click();
        h.run_steps(3);
        let flow = h.state().link.data().flow.clone().unwrap();
        assert_eq!(last_values(&flow), "calls +$2K, puts -$1K, 3 trades");
        assert_eq!(flow.from_ms, T0 - 3_600_000, "Bybit sent part of the day");
        assert_eq!(crate::fmt::hm(flow.from_ms), "11:00");
        // Point at the gamma chart and scroll the page, both without a panic.
        h.hover_at(Pos2::new(size.x * 0.3, 300.0));
        h.run_steps(2);
        h.state_mut().now = T0 + 600_000;
        h.run_steps(2);
    }
}

#[test]
fn deribit_says_when_only_part_of_the_day_is_loaded() {
    let src = FakeSource::new();
    let mut h = harness(&src);
    src.push_trades(Ok(page(
        vec![trade("a", T0 - 1_000, true, true, false)],
        true,
    )));
    click(&mut h, "Deribit");
    h.get_by_label("Only part of today's trades is loaded so far.");
}

#[test]
fn the_blocks_hover_counts_the_block_trades_held() {
    let src = with_trades();
    let h = harness(&src);
    let flow = h.state().link.data().flow.clone().unwrap();
    assert_eq!(
        blocks_tip(Some(&flow)),
        "Count block trades in the drift. Off leaves them out. 1 of 3 trades held today are blocks."
    );
    assert_eq!(
        blocks_tip(None),
        "Count block trades in the drift. Off leaves them out."
    );
}

/// Refuses the first two jobs (the first chain and trades), then holds every
/// later one without an answer.
struct RefuseTwiceRunner(std::cell::Cell<usize>);

impl Runner for RefuseTwiceRunner {
    fn run(&self, _job: Job) -> Result<(), String> {
        let n = self.0.get();
        self.0.set(n + 1);
        if n < 2 {
            Err("no thread".into())
        } else {
            Ok(())
        }
    }
}

#[test]
fn the_error_line_says_trying_again_while_the_retry_runs() {
    let runner = RefuseTwiceRunner(std::cell::Cell::new(0));
    let mut link = OptionsLink::new(FakeSource::new(), Box::new(runner));
    link.frame("BTC", T0);
    assert_eq!(
        error_text(&link, T0 + 1_000).as_deref(),
        Some("Could not load from Bybit: no thread. Next try in 59 s.")
    );
    link.frame("BTC", T0 + 60_000);
    assert!(link.chain_status().in_flight_since_ms.is_some());
    assert_eq!(
        error_text(&link, T0 + 90_000).as_deref(),
        Some("Could not load from Bybit: no thread. Trying again now.")
    );
}

#[test]
fn a_gap_in_the_trades_gets_its_own_caption() {
    let gap = FlowData {
        gap_before_ms: Some(T0),
        ..FlowData::default()
    };
    let texts: Vec<String> = flow_captions(Venue::Bybit, &gap)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(texts.contains(
        &"Some of today's trades before 12:00 UTC could not be loaded, so the line starts there."
            .to_string()
    ));
    let none: Vec<String> = flow_captions(Venue::Bybit, &FlowData::default())
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(!none.iter().any(|t| t.contains("could not be loaded")));
}

#[test]
fn the_status_never_overlaps_the_controls_on_a_narrow_page() {
    // 908 px is the page in a 960 px window beside the 52 px rail; at 700 px
    // the status has to drop to its own line.
    for width in [700.0, 908.0, 960.0, 1_100.0, 1_440.0] {
        let src = FakeSource::new();
        let h = harness_of(state(inline_link(&src), false), Vec2::new(width, 600.0));
        let refresh = h.get_by_role_and_label(Role::Button, "Refresh").rect();
        let status = h.get_by_label("10 options, 12:00:00 UTC").rect();
        assert!(
            !refresh.intersects(status) && status.right() <= width,
            "at {width} px: refresh {refresh:?}, status {status:?}"
        );
    }
}

#[test]
fn the_bybit_window_note_shows_only_when_the_day_is_cut() {
    let note = "Bybit serves only its latest 1,000 option trades, so the line starts at the oldest one it sent.";
    let texts = |v: Venue, full_day: bool| -> Vec<String> {
        let f = FlowData {
            full_day,
            ..FlowData::default()
        };
        flow_captions(v, &f).into_iter().map(|(t, _)| t).collect()
    };
    assert!(texts(Venue::Bybit, false).contains(&note.to_string()));
    assert!(
        !texts(Venue::Bybit, true).contains(&note.to_string()),
        "a whole day needs no note"
    );
    assert!(!texts(Venue::Deribit, false).contains(&note.to_string()));
}
