// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The Real orders window, its button in Bot settings, the strategy bar chips
//! while armed and the labels that change with real orders. Draw only: the
//! state lives in `trade_link`.

use eframe::egui::{
    self, Align, Button, Frame, Id, Layout, Margin, RichText, Stroke, TextEdit, Ui,
    text_edit::TextEditState,
};
use kronos_hyperliquid::Network;

use crate::app::Terminal;
use crate::guide::hover;
use crate::panels::chip;
use crate::theme::*;
use crate::trade_link::{MAX_ORDER_RANGE, TradeLink};

/// The id of the key box, whose undo history is cleared after use.
const KEY_FIELD: &str = "trade-key";
/// The network chips with their text.
const NETWORK_CHIPS: [(Network, &str); 2] =
    [(Network::Testnet, "Testnet"), (Network::Mainnet, "Mainnet")];
const STOP: &str = "Stop real orders";

/// The "Real orders" button in Bot settings. True when clicked.
pub fn open_button(ui: &mut Ui) -> bool {
    hover(ui.button("Real orders"), "Bot settings > Real orders").clicked()
}

/// "Auto (real)" while Auto would send real orders, else "Auto (paper)".
pub fn auto_label(t: &Terminal) -> &'static str {
    if t.real_route("auto") {
        "Auto (real)"
    } else {
        "Auto (paper)"
    }
}

/// "Enter real trade" while a click would send a real order, else "Enter trade".
pub fn enter_label(t: &Terminal) -> &'static str {
    if t.real_route("manual") {
        "Enter real trade"
    } else {
        "Enter trade"
    }
}

/// Strategy bar, while armed: the red network chip, a pause note and Stop.
pub fn bar_chips(ui: &mut Ui, t: &mut Terminal) {
    let Some(armed) = t.trade.armed() else {
        return;
    };
    let text = format!("REAL {}", armed.req.network.arm_word());
    let chip = Button::new(RichText::new(text).color(ON_GOLD).strong().size(12.5))
        .fill(RED)
        .stroke(Stroke::new(1.0, RED));
    hover(ui.add(chip), "REAL");
    if let Some(why) = t.real_block() {
        let note = format!("paused: {why}");
        ui.label(RichText::new(note).color(MUTED).size(12.0));
    }
    if stop_button(ui).clicked() {
        stop(t);
    }
}

fn stop_button(ui: &mut Ui) -> egui::Response {
    let b = Button::new(RichText::new(STOP).color(RED).strong().size(12.5))
        .fill(RAISED)
        .stroke(Stroke::new(1.0, RED));
    hover(ui.add(b), STOP)
}

fn stop(t: &mut Terminal) {
    if let Some(line) = t.trade.disarm("you pressed Stop real orders") {
        t.log.push(line);
    }
}

/// Clears egui's undo copies of the key box.
fn clear_key_undo(ctx: &egui::Context) {
    let id = Id::unique(KEY_FIELD);
    if let Some(mut s) = TextEditState::load(ctx, id) {
        s.clear_undoer();
        s.store(ctx, id);
    }
}

/// The Real orders window; draws nothing while closed. Closing it empties
/// the key box but never stops real orders.
pub fn window(t: &mut Terminal, ui: &mut Ui) {
    if !t.trade.window_open {
        return;
    }
    let mut open = true;
    let block = t.real_block();
    let mut logs = Vec::new();
    egui::Window::new("Real orders")
        .open(&mut open)
        .resizable(false)
        .default_width(420.0)
        .show(ui.ctx(), |ui| {
            ui.set_max_width(420.0);
            body(ui, &mut t.trade, block, &mut logs);
        });
    t.log.extend(logs);
    if !open {
        t.trade.window_open = false;
        zeroize::Zeroize::zeroize(&mut *t.trade.key_buf);
        clear_key_undo(ui.ctx());
    }
}

fn body(ui: &mut Ui, trade: &mut TradeLink, block: Option<&str>, logs: &mut Vec<String>) {
    ui.label(
        RichText::new(
            "KRONOS can send real orders to Hyperliquid, signed with an API wallet key you paste here. Real orders are off at every start, and Testnet, Hyperliquid's practice exchange with test money, is chosen first. Experimental: this release has not sent a real order yet, so start on Testnet.",
        )
        .color(TEXT)
        .size(12.5),
    );
    ui.add_space(6.0);
    status(ui, trade, block, logs);
    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "Hyperliquid's docs give API wallets no withdraw action. A leaked key can still lose your money through trades. KRONOS sends only the entry: no stop and no target, so you close positions yourself.",
        )
        .color(GOLD)
        .size(12.0),
    );
    ui.add_space(8.0);
    egui::Grid::new("real-orders")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            key_row(ui, trade, logs);
            network_row(ui, trade, logs);
            max_row(ui, trade);
            arm_row(ui, trade);
        });
    ui.add_space(4.0);
    let auto = ui.add_enabled(
        trade.armed().is_some(),
        egui::Checkbox::new(&mut trade.auto_real, "Auto may send real orders"),
    );
    hover(auto, "Auto may send real orders");
}

/// Off, or the red armed bar with Stop real orders.
fn status(ui: &mut Ui, trade: &mut TradeLink, block: Option<&str>, logs: &mut Vec<String>) {
    let Some(armed) = trade.armed() else {
        ui.label(
            RichText::new("Off. Every order is a paper trade.")
                .color(MUTED)
                .size(12.5),
        );
        return;
    };
    let text = format!(
        "On, {}, for account {}. Enter real trade sends signed orders of at most ${:.0} each.",
        armed.req.network.name(),
        armed.account.short(),
        armed.max_order_usd
    );
    let mut stop = false;
    Frame::new()
        .fill(RED.gamma_multiply(0.25))
        .stroke(Stroke::new(1.0, RED))
        .corner_radius(4)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(TEXT).size(12.5));
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                stop = stop_button(ui).clicked();
            });
        });
    if let Some(why) = block {
        let note = format!(
            "Paused while {why}. Entries stay on paper until the chart shows the market now."
        );
        ui.label(RichText::new(note).color(GOLD).size(12.0));
    }
    if stop {
        logs.extend(trade.disarm("you pressed Stop real orders"));
    }
}

fn label(ui: &mut Ui, text: &str) {
    hover(ui.label(RichText::new(text).color(MUTED)), text);
}

fn muted(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(MUTED).size(12.0));
}

fn red(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(RED).size(12.0));
}

/// The key box with Use key, or the loaded key with Forget key.
fn key_row(ui: &mut Ui, trade: &mut TradeLink, logs: &mut Vec<String>) {
    label(ui, "API wallet key");
    ui.vertical(|ui| {
        if let Some(agent) = trade.agent() {
            let loaded = format!(
                "API wallet {} is loaded, in memory only. It is gone when the app closes.",
                agent.short()
            );
            ui.label(RichText::new(loaded).color(TEXT).size(12.0));
            muted(
                ui,
                "Your clipboard may still hold the key if you pasted it.",
            );
            if hover(ui.button("Forget key"), "Forget key").clicked() {
                logs.extend(trade.forget_key());
                logs.push("API wallet key forgotten".to_string());
            }
        } else {
            key_field(ui, trade, logs);
        }
        if let Some(e) = &trade.key_error {
            red(ui, e);
        }
    });
    ui.end_row();
}

fn key_field(ui: &mut Ui, trade: &mut TradeLink, logs: &mut Vec<String>) {
    ui.horizontal(|ui| {
        let field = TextEdit::singleline(&mut *trade.key_buf)
            .password(true)
            .id(Id::unique(KEY_FIELD))
            .hint_text("64 characters from Hyperliquid's API page")
            .desired_width(300.0);
        let r = ui.add(field).accessible_name("API wallet key");
        hover(r, "API wallet key");
        if trade.guard_key_buf() {
            clear_key_undo(ui.ctx());
        }
        if hover(ui.button("Use key"), "Use key").clicked() {
            let res = trade.use_key();
            clear_key_undo(ui.ctx());
            if let Ok(a) = res {
                logs.push(format!("API wallet {} loaded", a.short()));
            }
        }
    });
}

fn network_row(ui: &mut Ui, trade: &mut TradeLink, logs: &mut Vec<String>) {
    label(ui, "Network");
    let locked = trade.armed().is_some();
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            for (n, name) in NETWORK_CHIPS {
                let key = format!("Network > {name}");
                let r = ui.add_enabled_ui(!locked, |ui| chip(ui, name, trade.network() == n));
                let r = if locked {
                    r.inner
                        .on_disabled_hover_text("Stop real orders to change the network.")
                } else {
                    hover(r.inner, &key)
                };
                if r.clicked() {
                    logs.extend(trade.set_network(n));
                }
            }
        });
        if trade.network() == Network::Mainnet {
            red(ui, "Mainnet uses real money.");
        }
    });
    ui.end_row();
}

fn max_row(ui: &mut Ui, trade: &mut TradeLink) {
    label(ui, "Max order $");
    let locked = trade.armed().is_some();
    ui.vertical(|ui| {
        let drag = egui::DragValue::new(&mut trade.max_order_usd)
            .range(MAX_ORDER_RANGE)
            .speed(1.0)
            .fixed_decimals(0);
        let r = ui.add_enabled(!locked, drag);
        if locked {
            r.on_disabled_hover_text("Stop real orders to change Max order.");
        } else {
            hover(r, "Max order $");
        }
        muted(
            ui,
            "Each real order is cut to this size. Hyperliquid's minimum is $10.",
        );
    });
    ui.end_row();
}

/// The word box and Arm real orders; hidden while armed.
fn arm_row(ui: &mut Ui, trade: &mut TradeLink) {
    if trade.armed().is_some() {
        return;
    }
    label(ui, "Type to arm");
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            let word = trade.network().arm_word();
            let field = TextEdit::singleline(&mut trade.word)
                .hint_text(format!("type {word}"))
                .desired_width(120.0);
            hover(ui.add(field).accessible_name("Type to arm"), "Type to arm");
            let blocker = trade.arm_blocker();
            let arm = Button::new(RichText::new("Arm real orders").color(ON_GOLD).strong())
                .fill(GOLD)
                .stroke(Stroke::NONE);
            let go = ui.add_enabled(blocker.is_none(), arm);
            if hover(go, "Arm real orders").clicked()
                && let Err(e) = trade.request_arm()
            {
                trade.error = Some(e);
            }
        });
        if trade.checking() {
            muted(ui, "Checking the API wallet with Hyperliquid.");
        } else if let Some(reason) = trade.arm_blocker().filter(|_| trade.armed().is_none()) {
            muted(ui, &reason);
        }
        if let Some(e) = &trade.error {
            red(ui, e);
        }
    });
    ui.end_row();
}

#[cfg(test)]
#[path = "trade_view_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "trade_shots_tests.rs"]
mod shots;
