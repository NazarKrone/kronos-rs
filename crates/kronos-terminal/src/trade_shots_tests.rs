// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Headless pictures of the Real orders window and the strategy bar, for a
//! person to look at. Ignored by default: it needs a GPU adapter. Run with
//! `KRONOS_SHOTS_DIR=<dir> cargo test -p kronos-terminal shots -- --ignored`.
//! A fake port answers; nothing reaches any network.

use std::sync::Arc;

use eframe::egui::{Role, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kronos_hyperliquid::{Network, Role as HlRole};

use crate::app::Terminal;
use crate::trade_link::account_of;
use crate::trade_link::tests::{FakePort, TEST_KEY};
use crate::trade_view::tests::live_terminal;

const SIZE: Vec2 = Vec2::new(1_440.0, 860.0);

fn harness(t: Terminal) -> Harness<'static, Terminal> {
    let mut h = Harness::builder()
        .with_size(SIZE)
        .with_pixels_per_point(2.0)
        .with_context_setup(crate::theme::install)
        .build_ui_state(|ui, t: &mut Terminal| crate::panels::draw(t, ui), t);
    h.run_steps(4);
    h
}

fn save(h: &mut Harness<'static, Terminal>, name: &str) {
    let Ok(dir) = std::env::var("KRONOS_SHOTS_DIR") else {
        return;
    };
    h.run_steps(4);
    let img = h.render().unwrap();
    img.save(format!("{dir}/{name}.png")).unwrap();
}

fn typed(h: &mut Harness<'static, Terminal>, name: &str, text: &str) {
    let field = |h: &Harness<'static, Terminal>| {
        h.query_all_by_label(name)
            .find(|n| {
                matches!(
                    n.accesskit_node().role(),
                    Role::TextInput | Role::PasswordInput
                )
            })
            .is_some()
    };
    assert!(field(h), "no text box {name}");
    let pick = |n: &egui_kittest::Node| {
        matches!(
            n.accesskit_node().role(),
            Role::TextInput | Role::PasswordInput
        )
    };
    h.query_all_by_label(name).find(pick).unwrap().focus();
    h.run_steps(1);
    h.query_all_by_label(name)
        .find(pick)
        .unwrap()
        .type_text(text);
    h.run_steps(2);
}

fn click(h: &mut Harness<'static, Terminal>, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    h.run_steps(3);
}

fn open(fake: &Arc<FakePort>) -> Harness<'static, Terminal> {
    let mut t = live_terminal(fake);
    t.trade.window_open = true;
    harness(t)
}

fn armed(fake: &Arc<FakePort>, network: Network) -> Harness<'static, Terminal> {
    let mut h = open(fake);
    if network == Network::Mainnet {
        click(&mut h, "Mainnet");
    }
    typed(&mut h, "API wallet key", TEST_KEY);
    click(&mut h, "Use key");
    typed(&mut h, "Type to arm", network.arm_word());
    click(&mut h, "Arm real orders");
    let ctx = h.ctx.clone();
    h.state_mut().trade_frame(&ctx);
    h
}

#[test]
#[ignore = "renders with wgpu; run by hand with KRONOS_SHOTS_DIR set"]
fn shots() {
    let fake = FakePort::new();
    let mut h = open(&fake);
    save(&mut h, "1-disarmed");

    typed(&mut h, "API wallet key", TEST_KEY);
    click(&mut h, "Use key");
    typed(&mut h, "Type to arm", "TESTNET");
    save(&mut h, "2-key-entered");

    let mut h = armed(&fake, Network::Testnet);
    assert!(h.state().trade.armed().is_some());
    save(&mut h, "3-armed-testnet");

    let fake = FakePort::new();
    let mut h = armed(&fake, Network::Mainnet);
    assert!(h.state().trade.armed().is_some());
    save(&mut h, "4-armed-mainnet");

    let fake = FakePort::new();
    let missing = account_of(HlRole::Missing, Network::Testnet).unwrap_err();
    fake.next_check(Err(missing));
    let mut h = armed(&fake, Network::Testnet);
    assert!(h.state().trade.armed().is_none());
    save(&mut h, "5-error-check");

    let fake = FakePort::new();
    let mut h = open(&fake);
    typed(&mut h, "API wallet key", "not a key");
    click(&mut h, "Use key");
    save(&mut h, "6-error-bad-key");

    let fake = FakePort::new();
    let mut h = armed(&fake, Network::Testnet);
    let n = h.state().bars().len();
    h.state_mut().trade.window_open = false;
    h.state_mut().replay = Some(n - 20);
    save(&mut h, "7-armed-bar-paused-in-replay");
}
