// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The Real orders window, the strategy bar while armed and the entry seam,
//! in a headless egui with a fake port. Nothing here reaches any network:
//! the only port is `FakePort`, which records what would have been sent.

use std::sync::Arc;

use eframe::egui::{self, Key, Modifiers, Role, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use crate::app::{Mode, Terminal};
use crate::guide::tests::{app_with, terminal, with_bars};
use crate::options_link::tests::InlineRunner;
use crate::trade_link::tests::{FakePort, TEST_KEY, arm};
use crate::trade_link::{CheckError, MAIN_WALLET, TradeLink};

const LARGE: Vec2 = Vec2::new(1_440.0, 860.0);

/// The app on 600 candles that count as the market now, with a fake port.
pub(crate) fn live_terminal(fake: &Arc<FakePort>) -> Terminal {
    let mut t = with_bars(terminal());
    if let Some(s) = t.snap.as_mut() {
        s.from_cache = false;
    }
    t.trade = TradeLink::new(fake.clone(), Box::new(InlineRunner));
    t
}

fn harness(fake: &Arc<FakePort>) -> Harness<'static, Terminal> {
    app_with(live_terminal(fake), LARGE)
}

/// Clicks the button labelled `label` that sits furthest left.
fn click(h: &mut Harness<'static, Terminal>, label: &str) {
    let left = |n: &egui_kittest::Node| n.rect().left();
    let node = h
        .query_all_by_role_and_label(Role::Button, label)
        .min_by(|a, b| left(a).total_cmp(&left(b)))
        .unwrap_or_else(|| panic!("no button {label}"));
    node.click();
    h.run_steps(3);
}

fn buttons(h: &Harness<'static, Terminal>, label: &str) -> usize {
    h.query_all_by_role_and_label(Role::Button, label).count()
}

/// True when some node's label or value contains `part`.
fn shows(h: &Harness<'static, Terminal>, part: &str) -> bool {
    h.query_all_by(|_| true).any(|n| {
        let a = n.accesskit_node();
        [a.label(), a.value()]
            .into_iter()
            .flatten()
            .any(|l| l.contains(part))
    })
}

fn open(h: &mut Harness<'static, Terminal>) {
    h.state_mut().trade.window_open = true;
    h.run_steps(3);
}

/// Reads the port's answers, as `tick` does every frame.
fn drain(h: &mut Harness<'static, Terminal>) {
    let ctx = h.ctx.clone();
    h.state_mut().trade_frame(&ctx);
    h.run_steps(3);
}

/// The text box whose accessible name is `name`.
fn type_into(h: &mut Harness<'static, Terminal>, name: &str, text: &str) {
    let field = h
        .query_all_by_label(name)
        .find(|n| {
            matches!(
                n.accesskit_node().role(),
                Role::TextInput | Role::PasswordInput
            )
        })
        .unwrap_or_else(|| panic!("no text box {name}"));
    field.focus();
    h.run_steps(1);
    h.query_all_by_label(name)
        .find(|n| {
            matches!(
                n.accesskit_node().role(),
                Role::TextInput | Role::PasswordInput
            )
        })
        .unwrap()
        .type_text(text);
    h.run_steps(2);
}

/// Pastes the test key, clicks Use key, types the word and arms.
fn arm_in_window(h: &mut Harness<'static, Terminal>) {
    open(h);
    type_into(h, "API wallet key", TEST_KEY);
    click(h, "Use key");
    let word = h.state().trade.network().arm_word();
    type_into(h, "Type to arm", word);
    click(h, "Arm real orders");
    drain(h);
}

/// Every 8 character window of the test key's digits.
fn key_windows() -> Vec<&'static str> {
    let d = &TEST_KEY[2..];
    (0..=d.len() - 8).map(|i| &d[i..i + 8]).collect()
}

/// Every label and value on screen and every log line, as one text.
fn everything(h: &Harness<'static, Terminal>) -> String {
    let mut out: Vec<String> = h
        .query_all_by(|_| true)
        .flat_map(|n| {
            let a = n.accesskit_node();
            [a.label(), a.value()]
        })
        .flatten()
        .collect();
    out.extend(h.state().log.iter().cloned());
    out.join("\n")
}

fn assert_no_key(h: &Harness<'static, Terminal>) {
    let text = everything(h);
    for w in key_windows() {
        assert!(!text.contains(w), "the screen or log shows {w}");
    }
}

#[test]
fn bot_settings_opens_the_window_off_and_on_testnet() {
    let fake = FakePort::new();
    let mut h = harness(&fake);
    click(&mut h, "Bot settings");
    click(&mut h, "Real orders");
    assert!(h.state().trade.window_open);
    assert!(shows(&h, "Off. Every order is a paper trade."));
    assert_eq!(buttons(&h, "Testnet"), 1);
    assert_eq!(
        h.state().trade.network(),
        kronos_hyperliquid::Network::Testnet
    );
    assert_eq!(buttons(&h, "Enter trade"), 1);
    assert_eq!(buttons(&h, "Enter real trade"), 0);
}

fn arm_button_enabled(h: &Harness<'static, Terminal>) -> bool {
    let b = h.get_by_role_and_label(Role::Button, "Arm real orders");
    !b.accesskit_node().is_disabled()
}

#[test]
fn arm_stays_disabled_until_a_key_is_used_and_the_word_typed() {
    let fake = FakePort::new();
    let mut h = harness(&fake);
    open(&mut h);
    assert!(!arm_button_enabled(&h));
    type_into(&mut h, "Type to arm", "TESTNET");
    assert!(!arm_button_enabled(&h), "no key yet");
    type_into(&mut h, "API wallet key", TEST_KEY);
    click(&mut h, "Use key");
    assert!(!arm_button_enabled(&h), "the word was typed before the key");
    type_into(&mut h, "Type to arm", "TESTNET");
    assert!(arm_button_enabled(&h));
    assert!(fake.checks.lock().unwrap().is_empty());
}

#[test]
fn armed_the_window_names_the_account_and_enter_sends_one_capped_order() {
    let fake = FakePort::new();
    let mut h = harness(&fake);
    arm_in_window(&mut h);
    assert!(h.state().trade.armed().is_some());
    assert!(shows(&h, "for account 0xdfc2...f303"));
    assert_eq!(buttons(&h, "REAL TESTNET"), 1);
    assert!(buttons(&h, "Stop real orders") >= 1);
    assert_eq!(buttons(&h, "Enter real trade"), 1);
    assert_eq!(buttons(&h, "Enter trade"), 0);
    let drag = h
        .query_all_by(|n| n.role() == Role::SpinButton)
        .find(|n| n.accesskit_node().value().as_deref() == Some("25"));
    assert!(
        drag.unwrap().accesskit_node().is_disabled(),
        "Max order $ is locked"
    );
    click(&mut h, "Enter real trade");
    assert_eq!(fake.place_count(), 1);
    assert_eq!(fake.places.lock().unwrap()[0].max_order_usd, 25.0);
    assert!(
        h.state()
            .log
            .iter()
            .any(|l| l.starts_with("real order going out"))
    );
    drain(&mut h);
    assert!(h.state().log.iter().any(|l| l.starts_with("real buy ")));
    assert!(
        h.state().manual.is_empty(),
        "no chart mark for a testnet fill"
    );
}

#[test]
fn stop_in_the_strategy_bar_disarms_and_entries_go_back_to_paper() {
    let fake = FakePort::new();
    let mut h = harness(&fake);
    arm_in_window(&mut h);
    h.state_mut().trade.window_open = false;
    h.run_steps(3);
    click(&mut h, "Stop real orders");
    assert!(h.state().trade.armed().is_none());
    assert_eq!(buttons(&h, "Enter trade"), 1);
    assert_eq!(buttons(&h, "REAL TESTNET"), 0);
    let log = &h.state().log;
    assert!(log.contains(&"real orders stopped: you pressed Stop real orders".to_string()));
}

#[test]
fn in_replay_an_armed_entry_is_a_paper_trade() {
    let fake = FakePort::new();
    let mut h = harness(&fake);
    arm_in_window(&mut h);
    let n = h.state().bars().len();
    h.state_mut().replay = Some(n - 20);
    h.run_steps(3);
    assert_eq!(buttons(&h, "Enter real trade"), 0);
    assert!(shows(&h, "paused: replay is open"));
    let enters = buttons(&h, "Enter trade");
    assert!(enters >= 1);
    for _ in 0..enters {
        click(&mut h, "Enter trade");
    }
    assert_eq!(fake.place_count(), 0);
    assert!(h.state().log.iter().any(|l| l.starts_with("paper ")));
}

#[test]
fn on_cached_candles_an_armed_entry_is_a_paper_trade() {
    let fake = FakePort::new();
    let mut h = harness(&fake);
    arm_in_window(&mut h);
    if let Some(s) = h.state_mut().snap.as_mut() {
        s.from_cache = true;
    }
    h.run_steps(3);
    assert_eq!(buttons(&h, "Enter real trade"), 0);
    click(&mut h, "Enter trade");
    assert_eq!(fake.place_count(), 0);
}

#[test]
fn the_key_never_shows_and_undo_cannot_bring_it_back() {
    let fake = FakePort::new();
    let mut h = harness(&fake);
    open(&mut h);
    type_into(&mut h, "API wallet key", TEST_KEY);
    assert_no_key(&h);
    click(&mut h, "Use key");
    assert!(h.state().trade.key_buf.is_empty());
    assert!(h.state().trade.agent().is_some());
    assert!(shows(&h, "is loaded, in memory only"));
    assert_no_key(&h);
    click(&mut h, "Forget key");
    type_into(&mut h, "API wallet key", "");
    for _ in 0..3 {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
    }
    assert!(h.state().trade.key_buf.is_empty(), "undo brought text back");
    assert_no_key(&h);
    type_into(&mut h, "API wallet key", TEST_KEY);
    click(&mut h, "Close window");
    assert!(!h.state().trade.window_open);
    assert!(h.state().trade.key_buf.is_empty());
    open(&mut h);
    assert_no_key(&h);
}

#[test]
fn a_main_wallet_key_is_wiped_and_never_arms() {
    let fake = FakePort::new();
    fake.next_check(Err(CheckError {
        wipe_key: true,
        text: MAIN_WALLET.into(),
    }));
    let mut h = harness(&fake);
    arm_in_window(&mut h);
    assert!(h.state().trade.armed().is_none());
    assert!(shows(&h, "That key belongs to a main wallet"));
    assert!(!shows(&h, "is loaded, in memory only"));
}

#[test]
fn nothing_real_reaches_a_saved_preset_or_a_share() {
    let fake = FakePort::new();
    let mut h = harness(&fake);
    arm_in_window(&mut h);
    let t = h.state();
    let texts = [
        crate::share::strategy_text(t.preset()),
        t.preset().to_json(),
    ];
    for text in texts {
        assert!(!text.contains("dfc24b07"), "the account is in {text}");
        assert!(key_windows().iter().all(|w| !text.contains(w)));
    }
}

#[test]
fn a_fresh_terminal_is_off_with_no_key_and_the_window_closed() {
    let t = terminal();
    assert!(t.trade.armed().is_none());
    assert!(t.trade.agent().is_none());
    assert!(!t.trade.window_open && !t.trade.auto_real);
    assert_eq!(t.trade.network(), kronos_hyperliquid::Network::Testnet);
    assert!(!t.real_route("manual") && !t.real_route("auto"));
}

/// A flow strategy with a fresh signal, armed with a fake port.
fn armed_auto(fake: &Arc<FakePort>, tick: bool) -> Terminal {
    use crate::flow_history::tests::{FakeSource, recent_flow_terminal};
    let src: Arc<FakeSource> = Arc::default();
    let mut t = recent_flow_terminal(&src);
    t.trade = TradeLink::new(fake.clone(), Box::new(InlineRunner));
    arm(&mut t.trade);
    assert!(t.trade.armed().is_some());
    t.trade.auto_real = tick;
    t.mode = Mode::Auto;
    t.recompute();
    t
}

#[test]
fn auto_stays_on_paper_until_its_own_tick() {
    use crate::flow_history::tests::{frames, paper_lines};
    let ctx = egui::Context::default();
    let fake = FakePort::new();
    let mut t = armed_auto(&fake, false);
    assert_eq!(crate::trade_view::auto_label(&t), "Auto (paper)");
    frames(&mut t, 2);
    assert_eq!(paper_lines(&t), 1, "{:?}", t.log);
    assert_eq!(fake.place_count(), 0);

    let fake = FakePort::new();
    let mut t = armed_auto(&fake, true);
    assert_eq!(crate::trade_view::auto_label(&t), "Auto (real)");
    frames(&mut t, 2);
    t.trade_frame(&ctx);
    assert_eq!(paper_lines(&t), 0, "{:?}", t.log);
    assert_eq!(fake.place_count(), 1);
    assert!(
        t.log
            .iter()
            .any(|l| l.ends_with("(auto)") && l.starts_with("real order going out"))
    );
}

#[test]
fn auto_never_sends_a_real_order_on_a_stale_candle() {
    let fake = FakePort::new();
    let mut t = live_terminal(&fake);
    arm(&mut t.trade);
    let now = crate::data::now_ms();
    assert_eq!(
        t.real_signal_late(now - 5_000, now),
        None,
        "auto is not ticked"
    );
    t.trade.auto_real = true;
    assert_eq!(t.real_signal_late(now - 5_000, now), None, "5 s is in time");
    assert_eq!(
        t.real_signal_late(now - 7_200_000, now).as_deref(),
        Some(
            "Auto mode skipped a real order. Its candle closed 7200 s ago, more than 60 s, too late to send."
        )
    );
    t.replay = Some(10);
    assert_eq!(
        t.real_signal_late(now - 7_200_000, now),
        None,
        "replay is paper"
    );
    assert_eq!(fake.place_count(), 0);
}
