// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The full-screen Options page for the coin on the chart: controls and
//! status, a note on what the model assumes, exposure cards, gamma and delta
//! exposure by strike, and the net drift of taker option premium.

use std::time::Duration;

use eframe::egui::{Align, Color32, FontFamily, FontId, Layout, RichText, ScrollArea, Ui, Vec2};
use kronos_options::Venue;

use crate::app::Terminal;
use crate::guide::{hover, hover_or};
use crate::options_chart::{self as oc, DriftChart, StrikeChart};
use crate::options_link::{ChainData, FlowData, OptionsLink};
use crate::results::{card_grid, full_page, signed};
use crate::theme::{DIM, MUTED, RED, TEXT};

/// Below this page width the cards wrap to 3 columns and the charts stack, px.
const WIDE_PX: f32 = 1_100.0;
const CHART_H: f32 = 260.0;
const DRIFT_H: f32 = 230.0;
const GAP: f32 = 8.0;
/// Width the cards of `results::card_grid` give their value, beside its margins, px.
const CARD_PAD: f32 = 24.0;

const VENUES: [(Venue, &str); 2] = [
    (
        Venue::Bybit,
        "Open interest with no stated delay. Trades: only the latest 1,000.",
    ),
    (
        Venue::Deribit,
        "Open interest published 8 hours late. Trades: the whole UTC day.",
    ),
];

const EXPIRIES: [(&str, Option<f64>, &str); 3] = [
    ("All", None, "Every expiry"),
    (
        "30 d",
        Some(30.0),
        "Expiries within 30 days of the snapshot",
    ),
    ("7 d", Some(7.0), "Expiries within 7 days of the snapshot"),
];

/// Draws the page for the coin on the chart. Fetching runs only while this
/// is called.
pub fn show(ui: &mut Ui, t: &mut Terminal) {
    show_with(ui, &mut t.options, &t.coin, crate::data::now_ms());
}

/// The page with the clock given, so tests can drive it.
pub(crate) fn show_with(ui: &mut Ui, link: &mut OptionsLink, coin: &str, now_ms: i64) {
    link.frame(coin, now_ms);
    // Answers arrive on other threads: look again within a second.
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    full_page(ui, |ui| {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| page(ui, link, coin, now_ms));
    });
}

pub(crate) fn venue_name(v: Venue) -> &'static str {
    match v {
        Venue::Bybit => "Bybit",
        Venue::Deribit => "Deribit",
    }
}

fn page(ui: &mut Ui, link: &mut OptionsLink, coin: &str, now_ms: i64) {
    header(ui, link, coin, now_ms);
    let venue = venue_name(link.venue());
    let has_data = link.data().chain.is_some() || link.data().flow.is_some();
    let error = error_text(link, now_ms);
    if let (true, Some(e)) = (has_data && !link.not_listed(), &error) {
        ui.label(RichText::new(e).color(RED).size(12.0));
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new(model_note(link.venue()))
            .color(MUTED)
            .size(12.0),
    );
    if link.not_listed() {
        return centred(
            ui,
            &format!("No options are listed for {coin} on {venue}."),
            MUTED,
        );
    }
    match (has_data, error) {
        (false, Some(e)) => return centred(ui, &e, RED),
        (false, None) => return centred(ui, &format!("Loading option data from {venue}."), MUTED),
        _ => {}
    }
    ui.add_space(10.0);
    exposure(ui, link, coin);
    ui.add_space(16.0);
    flow(ui, link);
}

fn centred(ui: &mut Ui, text: &str, color: Color32) {
    ui.add_space(48.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(text).color(color)));
}

/// "Modeled from open interest on Bybit. ..." with the Deribit delay added.
pub(crate) fn model_note(v: Venue) -> String {
    let mut s = format!(
        "Modeled from open interest on {}. It assumes dealers are long calls and short puts. For crypto that is an assumption, not a measurement.",
        venue_name(v)
    );
    if v == Venue::Deribit {
        s.push_str(" Deribit publishes open interest 8 hours late.");
    }
    s
}

/// The chain's error, else the trades' error, with the wait until the next
/// try, or "Trying again now." while that try runs.
pub(crate) fn error_text(link: &OptionsLink, now_ms: i64) -> Option<String> {
    let st = [link.chain_status(), link.trades_status()]
        .into_iter()
        .find(|s| s.last_error.is_some())?;
    let error = st.last_error.as_deref()?;
    let next = if st.in_flight_since_ms.is_some() {
        "Trying again now.".to_string()
    } else {
        let wait_ms = st
            .next_due_ms
            .map_or(0, |t| t.saturating_sub(now_ms).max(0));
        format!("Next try in {} s.", (wait_ms + 999) / 1_000)
    };
    Some(format!(
        "Could not load from {}: {error}. {next}",
        venue_name(link.venue())
    ))
}

/// Row 1: title, coin, the chip groups, Refresh, and the snapshot status.
fn header(ui: &mut Ui, link: &mut OptionsLink, coin: &str, now_ms: i64) {
    let mut below = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let title = FontId::new(16.0, FontFamily::Name("medium".into()));
        ui.label(RichText::new("Options").font(title));
        ui.label(RichText::new(coin).color(TEXT).strong().size(15.0));
        ui.add_space(10.0);
        controls(ui, link, now_ms);
        let status = status_text(link);
        let font = FontId::proportional(12.0);
        let fits = status.as_ref().is_none_or(|s| {
            let w = ui.painter().layout_no_wrap(s.clone(), font, MUTED).size().x;
            w + 12.0 <= ui.available_width()
        });
        if fits {
            status_label(ui, status);
        } else {
            below = status;
        }
    });
    // Too narrow for the status beside the controls: it gets its own line.
    if below.is_some() {
        ui.horizontal(|ui| status_label(ui, below));
    }
}

/// The status, right-aligned.
fn status_label(ui: &mut Ui, status: Option<String>) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if let Some(s) = status {
            hover(
                ui.label(RichText::new(s).color(MUTED).size(12.0)),
                "Snapshot status",
            );
        }
    });
}

/// A group label with its explanation on hover.
fn group(ui: &mut Ui, s: &str) {
    ui.add_space(8.0);
    hover(ui.label(RichText::new(s).color(MUTED).size(11.5)), s);
}

/// A chip of the group `group`: its explanation from `help` on hover, or
/// `tip` when help has none. True when clicked.
fn chip(ui: &mut Ui, on: bool, group: &str, text: &str, tip: &str) -> bool {
    let r = ui.selectable_label(on, text);
    hover_or(r, &format!("{group} > {text}"), tip).clicked()
}

fn controls(ui: &mut Ui, link: &mut OptionsLink, now_ms: i64) {
    group(ui, "Source");
    for (v, tip) in VENUES {
        if chip(ui, link.venue() == v, "Source", venue_name(v), tip) {
            link.set_venue(v);
        }
    }
    group(ui, "Expiries");
    for (text, days, tip) in EXPIRIES {
        if chip(ui, link.max_days() == days, "Expiries", text, tip) {
            link.set_expiries(days);
        }
    }
    group(ui, "Trades");
    let blocks = link.include_blocks();
    let flow = link.data().flow.as_ref();
    let tip = blocks_help(flow).unwrap_or_else(|| blocks_tip(flow));
    if chip(ui, blocks, "Trades", "Blocks", &tip) {
        link.set_blocks(!blocks);
    }
    ui.add_space(8.0);
    let tip = "Fetch both now. Waits while a fetch runs, and for 5 s after one began.";
    if hover_or(ui.button("Refresh"), "Refresh", tip).clicked() {
        link.refresh(now_ms);
    }
}

/// The help text of the Blocks chip, with today's block count once trades
/// are in. None when help has no text for it.
pub(crate) fn blocks_help(flow: Option<&FlowData>) -> Option<String> {
    let base = crate::help::control("Trades > Blocks")?;
    Some(flow.map_or_else(
        || base.to_string(),
        |f| {
            let (b, n) = (f.block_trades as u64, f.trades as u64);
            format!(
                "{base} {} of {} trades held today are blocks.",
                oc::thousands(b),
                oc::thousands(n)
            )
        },
    ))
}

/// Hover text of the Blocks chip, with today's counts once trades are in.
pub(crate) fn blocks_tip(flow: Option<&FlowData>) -> String {
    let base = "Count block trades in the drift. Off leaves them out.";
    flow.map_or_else(
        || base.to_string(),
        |f| {
            let (b, n) = (f.block_trades as u64, f.trades as u64);
            format!(
                "{base} {} of {} trades held today are blocks.",
                oc::thousands(b),
                oc::thousands(n)
            )
        },
    )
}

/// "1,234 options, 12:00:07 UTC" from the snapshot's exchange time, or
/// "Loading" while the first one is on its way.
fn status_text(link: &OptionsLink) -> Option<String> {
    if let Some(c) = &link.data().chain {
        let n = oc::thousands(c.options as u64);
        return Some(format!("{n} options, {} UTC", oc::hms(c.time_ms)));
    }
    let waiting = !link.not_listed() && link.chain_status().last_error.is_none();
    waiting.then(|| "Loading".to_string())
}

fn exposure(ui: &mut Ui, link: &OptionsLink, coin: &str) {
    let Some(c) = &link.data().chain else {
        if link.chain_status().last_error.is_none() {
            let venue = venue_name(link.venue());
            ui.label(RichText::new(format!("Loading option data from {venue}.")).color(MUTED));
        }
        return;
    };
    let coin = link.chain().map_or(coin, |ch| ch.coin.as_str());
    let cells = card_cells(c, coin);
    let cols = card_columns(ui, &cells);
    card_grid(ui, "options-cards", cells, cols);
    ui.add_space(10.0);
    charts(ui, c);
    ui.add_space(6.0);
    let t = &c.totals;
    let skipped = (t.rows_skipped + c.chain_skipped) as u64;
    let text = format!(
        "Strikes within 25% of spot. {} options used, {} skipped.",
        oc::thousands(t.rows_used as u64),
        oc::thousands(skipped)
    );
    ui.label(RichText::new(text).color(DIM).size(11.5));
}

type Cell = (&'static str, (String, Color32));

pub(crate) fn card_cells(c: &ChainData, coin: &str) -> Vec<Cell> {
    let t = &c.totals;
    let usd = |v: f64| (oc::money(v), signed(v));
    let flip = c.flip.map_or_else(
        || ("none in range".to_string(), MUTED),
        |f| (oc::price(f), TEXT),
    );
    let side = |s: Option<f64>, name: &str| {
        s.map_or_else(
            || format!("no {name}"),
            |s| format!("{} {name}", oc::strike(s)),
        )
    };
    let top = format!(
        "{} / {}",
        side(t.top_call_gamma_strike, "call"),
        side(t.top_put_gamma_strike, "put")
    );
    vec![
        ("NET GEX PER 1% MOVE", usd(t.net_gex_usd_per_1pct)),
        ("GAMMA FLIP", flip),
        ("NET DEX", usd(t.net_dex_usd)),
        (
            "CALL OPEN INTEREST",
            (oc::coins(t.call_oi_coins, coin), TEXT),
        ),
        ("PUT OPEN INTEREST", (oc::coins(t.put_oi_coins, coin), TEXT)),
        ("TOP GAMMA STRIKES", (top, TEXT)),
    ]
}

/// 6 columns on a wide page when every value fits its card, else 3.
fn card_columns(ui: &Ui, cells: &[Cell]) -> usize {
    let w = ui.available_width();
    let card = (w - GAP * 5.0) / 6.0;
    let widest = cells
        .iter()
        .map(|(_, (v, _))| {
            let g = ui
                .painter()
                .layout_no_wrap(v.clone(), FontId::monospace(15.0), TEXT);
            g.size().x
        })
        .fold(0.0_f32, f32::max);
    if w >= WIDE_PX && widest + CARD_PAD <= card {
        6
    } else {
        3
    }
}

fn charts(ui: &mut Ui, c: &ChainData) {
    let gex = oc::window(&c.strikes, c.spot, oc::gex_pair);
    let dex = oc::window(&c.strikes, c.spot, oc::dex_pair);
    let g = StrikeChart {
        title: "Gamma exposure by strike, USD per 1% move",
        slots: &gex,
        spot: c.spot,
        flip: c.flip,
    };
    let d = StrikeChart {
        title: "Delta exposure by strike, USD",
        slots: &dex,
        spot: c.spot,
        flip: None,
    };
    let w = ui.available_width();
    if w >= WIDE_PX {
        let half = ((w - GAP) / 2.0).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            oc::strike_chart(ui, &g, Vec2::new(half, CHART_H));
            oc::strike_chart(ui, &d, Vec2::new(half, CHART_H));
        });
    } else {
        oc::strike_chart(ui, &g, Vec2::new(w, CHART_H));
        ui.add_space(GAP);
        oc::strike_chart(ui, &d, Vec2::new(w, CHART_H));
    }
}

fn flow(ui: &mut Ui, link: &OptionsLink) {
    let Some(f) = &link.data().flow else {
        if link.trades_status().last_error.is_none() {
            let venue = venue_name(link.venue());
            ui.label(RichText::new(format!("Loading option trades from {venue}.")).color(MUTED));
        }
        return;
    };
    let title = format!(
        "Net drift: taker option premium since {} UTC",
        crate::fmt::hm(f.from_ms)
    );
    let last = last_values(f);
    let chart = DriftChart {
        title: &title,
        points: &f.drift,
        from_ms: f.from_ms,
        newest_ms: f.newest_ms,
        last_line: &last,
    };
    oc::drift_chart(ui, &chart, Vec2::new(ui.available_width(), DRIFT_H));
    ui.add_space(6.0);
    for (text, color) in flow_captions(link.venue(), f) {
        ui.label(RichText::new(text).color(color).size(11.5));
    }
}

/// "calls +$335.8K, puts -$256.7K, 1,204 trades".
pub(crate) fn last_values(f: &FlowData) -> String {
    let n = f.net.trades_used;
    format!(
        "calls {}, puts {}, {} {}",
        oc::money(f.net.call_net_usd),
        oc::money(f.net.put_net_usd),
        oc::thousands(n as u64),
        if n == 1 { "trade" } else { "trades" }
    )
}

/// The lines under the drift chart, in order.
pub(crate) fn flow_captions(v: Venue, f: &FlowData) -> Vec<(String, Color32)> {
    let mut out: Vec<(String, Color32)> = vec![(
        "A trade adds its premium when the taker bought and subtracts it when the taker sold. One exchange only. This is flow, not who holds what.".into(),
        MUTED,
    )];
    match v {
        // A quiet coin's whole day fits in Bybit's window; then nothing is cut.
        Venue::Bybit if !f.full_day => out.push((
            "Bybit serves only its latest 1,000 option trades, so the line starts at the oldest one it sent.".into(),
            DIM,
        )),
        Venue::Bybit => {}
        Venue::Deribit if f.partial => {
            out.push(("Only part of today's trades is loaded so far.".into(), MUTED));
        }
        Venue::Deribit => {}
    }
    if let Some(g) = f.gap_before_ms {
        let hm = crate::fmt::hm(g);
        let text = format!(
            "Some of today's trades before {hm} UTC could not be loaded, so the line starts there."
        );
        out.push((text, MUTED));
    }
    out
}

#[cfg(test)]
#[path = "options_view_tests.rs"]
mod tests;
