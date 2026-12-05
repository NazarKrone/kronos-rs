// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Window layout: market bar, strategy bar, replay bar, signal banner, tool
//! strip, the main view, the signals footer and the settings window.

use eframe::egui::{
    self, Align, Button, Color32, Frame, Key, Layout, Margin, Panel, RichText, Role, Stroke, Ui,
    Vec2, WidgetInfo,
};

use crate::app::{Feed, Mode, Terminal, View};
use crate::chart::{self, ChartInput};
use crate::chart_flow;
use crate::chart_footprint::FlowSource;
use crate::flow_history::{self, FlowFrom};
use crate::guide::{hover, hover_or};
use crate::{data, fmt, results, theme::*};

const COINS: [&str; 6] = ["BTC", "ETH", "SOL", "HYPE", "XRP", "DOGE"];
/// The chips of "Order flow from" in Bot settings, with their text.
const FLOW_CHIPS: [(FlowFrom, &str); 2] = [
    (FlowFrom::Binance, "Binance futures"),
    (FlowFrom::Recorded, "Recorded here"),
];

pub(crate) fn bar_frame(fill: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(12, 6))
        .stroke(Stroke::new(1.0, LINE))
}

pub(crate) fn gold_button(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(
        Button::new(RichText::new(text).color(ON_GOLD).strong())
            .fill(GOLD)
            .stroke(Stroke::NONE),
    )
}

pub(crate) fn chip(ui: &mut Ui, text: &str, on: bool) -> egui::Response {
    let (fill, color) = if on { (GOLD, ON_GOLD) } else { (RAISED, MUTED) };
    ui.add(
        Button::new(RichText::new(text).color(color).size(12.5))
            .fill(fill)
            .stroke(Stroke::new(1.0, if on { GOLD } else { LINE })),
    )
}

pub fn draw(t: &mut Terminal, ui: &mut Ui) {
    handle_keys(t, ui);
    market_bar(t, ui);
    strategy_bar(t, ui);
    crate::guide::tip_bar(t, ui);
    if t.replay.is_some() {
        replay_bar(t, ui);
    }
    signal_banner(t, ui);
    rail(t, ui);
    if t.view == View::Chart {
        footer(t, ui);
        tool_strip(t, ui);
    }
    egui::CentralPanel::no_frame().show(ui, |ui| main_view(t, ui));
    settings_window(t, ui);
    crate::trade_view::window(t, ui);
}

fn handle_keys(t: &mut Terminal, ui: &Ui) {
    let Some(c) = t.replay else { return };
    // Arrow keys belong to a focused text box, or to the open Range calendar.
    if ui.memory(|m| m.focused().is_some()) || crate::range_row::calendar_open(ui.ctx()) {
        return;
    }
    let n = t.bars().len();
    let (l, r) = ui.input(|i| {
        (
            i.key_pressed(Key::ArrowLeft),
            i.key_pressed(Key::ArrowRight),
        )
    });
    if l {
        t.replay = Some(c.saturating_sub(1));
    }
    if r {
        t.replay = Some((c + 1).min(n.saturating_sub(1)));
    }
}

fn market_bar(t: &mut Terminal, ui: &mut Ui) {
    Panel::top("market").frame(bar_frame(PANEL)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let mut pick = None;
            let coin_resp = egui::ComboBox::from_id_salt("coin")
                .selected_text(RichText::new(&t.coin).strong().size(15.0))
                .width(80.0)
                .show_ui(ui, |ui| {
                    for c in COINS {
                        if ui.selectable_label(t.coin == c, c).clicked() {
                            pick = Some(c.to_string());
                        }
                    }
                    ui.separator();
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut t.coin_edit)
                            .hint_text("other coin")
                            .desired_width(90.0),
                    );
                    if edit.lost_focus()
                        && ui.input(|i| i.key_pressed(Key::Enter))
                        && !t.coin_edit.trim().is_empty()
                    {
                        pick = Some(std::mem::take(&mut t.coin_edit));
                    }
                })
                .response
                .accessible_name("Coin");
            hover(coin_resp, "Coin");
            if let Some(c) = pick {
                t.set_market(ui.ctx(), Some(c), None);
            }

            let bars = t.bars();
            let end = t.end();
            // Live: last trade from the WebSocket. Replay or offline: last closed candle.
            let live_px = t
                .tape
                .last_px
                .filter(|_| t.replay.is_none() && t.tape.connected);
            let shown = live_px.or_else(|| (end > 0).then(|| bars[end - 1].close));
            if let Some(px) = shown {
                let r = ui.label(
                    RichText::new(fmt::px(px))
                        .color(GOLD)
                        .monospace()
                        .size(15.0),
                );
                hover(r, "Price");
            }
            if let Some(c) = t.snap.as_ref().and_then(|s| s.ctx.as_ref()) {
                let chg = c.mark_px / c.prev_day_px - 1.0;
                let r = ui.label(
                    RichText::new(format!("{} 24h", fmt::pct(chg)))
                        .color(if chg >= 0.0 { GREEN } else { RED })
                        .monospace(),
                );
                hover(r, "24h");
                stat(
                    ui,
                    "Funding",
                    &format!("{:.4}%/h", c.funding_hourly * 100.0),
                );
                stat(ui, "OI", &fmt::usd(c.open_interest * c.mark_px));
                stat(ui, "24h vol", &fmt::usd(c.day_notional_volume));
            }
            // The buttons on the right keep their place: the status text gets the room
            // that is left (their width is known from the frame before) and is cut
            // short with an ellipsis when the window is narrow.
            let right_id = ui.scope_id().with("market-right-w");
            let right_w = ui
                .data(|d| d.get_temp::<f32>(right_id))
                .unwrap_or(RIGHT_GROUP_GUESS_W);
            feed_status(t, ui, ui.available_width() - right_w - STATUS_GAP);

            let right = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for iv in data::INTERVALS.iter().rev() {
                    if hover(chip(ui, iv, t.interval == *iv), iv).clicked() && t.interval != *iv {
                        t.set_market(ui.ctx(), None, Some(iv.to_string()));
                    }
                }
                ui.add_space(8.0);
                let on = t.replay.is_some();
                if hover(chip(ui, "Replay", on), "Replay").clicked() {
                    let n = t.bars().len();
                    t.replay = if on || n < 2 { None } else { Some(n * 3 / 5) };
                    t.chart.offset = 0;
                }
                ui.min_rect().width()
            });
            ui.data_mut(|d| d.insert_temp(right_id, right.inner));
        });
    });
}

/// Width of the Replay and candle-size buttons before they were first laid out, px.
const RIGHT_GROUP_GUESS_W: f32 = 500.0;
/// Width of the footer's legend before it was first laid out, px.
const LEGEND_GUESS_W: f32 = 260.0;
/// Space kept between the status text and those buttons, px.
const STATUS_GAP: f32 = 12.0;
/// The status dot with its gap, px.
const STATUS_DOT_W: f32 = 20.0;
/// Below this much room the status text is left out and only the dot shows, px.
const MIN_STATUS_W: f32 = 28.0;

/// A label and its value, both with the label's help text on hover.
fn stat(ui: &mut Ui, label: &str, value: &str) {
    ui.add_space(6.0);
    hover(
        ui.label(RichText::new(label).color(MUTED).size(12.0)),
        label,
    );
    hover(ui.label(RichText::new(value).monospace().size(12.5)), label);
}

/// The feed dot and its text. `room` is the width left for both, px.
fn feed_status(t: &Terminal, ui: &mut Ui, room: f32) {
    let tape = &t.tape;
    let (color, text) = match (&t.feed, t.replay, t.snap.as_ref()) {
        (_, Some(_), _) => (GOLD, "Replay, not live".to_string()),
        (Feed::Loading, _, None) => (MUTED, "Loading".to_string()),
        (Feed::Failed(e), _, _) => (RED, format!("Offline: {e}")),
        _ if tape.connected => {
            let mut s = "Live".to_string();
            if let (Some(b), Some(a)) = (tape.bid, tape.ask) {
                s += &format!("  bid {}  ask {}", fmt::px(b), fmt::px(a));
            }
            if let Some(l) = tape.median_lag() {
                s += &format!("  feed lag {l} ms");
            }
            if let Some(c) = tape.close_to_signal_ms {
                s += &format!("  close to signal {c} ms");
            }
            (GREEN, s)
        }
        (_, _, Some(s)) if s.from_cache => (MUTED, format!("Cached {} UTC", fmt::hm(s.fetched_ms))),
        (_, _, Some(s)) => (
            GOLD,
            format!(
                "Polling, updated {} UTC (live feed connecting)",
                fmt::hm(s.fetched_ms)
            ),
        ),
        _ => (MUTED, String::new()),
    };
    ui.add_space(8.0);
    let (r, p) = ui.allocate_painter(Vec2::splat(8.0), egui::Sense::hover());
    p.circle_filled(r.rect.center(), 3.5, color);
    let room = room - STATUS_DOT_W;
    let resp = if room >= MIN_STATUS_W {
        let label = egui::Label::new(RichText::new(text).color(MUTED).size(12.0)).truncate();
        let size = Vec2::new(room, ui.available_height());
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.add(label)
        })
        .inner
    } else {
        r
    };
    resp.on_hover_text(feed_hover(t));
}

/// The feed status hover: its help, where the order flow comes from, and
/// with the feed connected the live numbers and this app's own recording.
pub(crate) fn feed_hover(t: &Terminal) -> String {
    let help = crate::help::control("Feed status").unwrap_or_default();
    let source = flow_history::hover_line(
        t.history.from,
        &t.coin,
        &t.interval,
        &t.history.link.status(),
    );
    let tape = &t.tape;
    if !tape.connected {
        return format!("{help}\n\n{source}");
    }
    format!(
        "{help}\n\n{source}\nWebSocket wss://api.hyperliquid.xyz/ws\nfeed lag = exchange trade time to arrival here (median of last {} trades; includes clock offset)\nclose to signal = candle close to strategy evaluated\nlast re-evaluation took {}\n{} trades received\n{}",
        tape.lags.len(),
        tape.eval_ms.map_or("n/a".into(), |m| format!("{m:.2} ms")),
        tape.ticks,
        flow_status_text(&tape.flow),
    )
}

/// One line on this app's own recording of order flow for the tape hover.
/// It feeds the footprint, and the delta bars with Recorded here chosen.
fn flow_status_text(f: &crate::flow::FlowStatus) -> String {
    let since = f
        .recording_since_ms
        .map_or("not recording now".to_string(), |t| {
            format!("recording since {} UTC", fmt::hm(t))
        });
    format!(
        "Recorded here, for the footprint: {} minutes stored, {since}, {} candles left out, {} late trades, {} minutes with a footprint",
        f.minutes, f.rejected, f.late_trades, f.footprint_minutes
    )
}

fn strategy_bar(t: &mut Terminal, ui: &mut Ui) {
    Panel::top("strategy")
        .frame(bar_frame(PANEL))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let mut chosen = t.active;
                let mut start_new = false;
                let picker = egui::ComboBox::from_id_salt("preset")
                    .selected_text(t.preset().name.clone())
                    .width(210.0)
                    .show_ui(ui, |ui| {
                        for (k, p) in t.presets.iter().enumerate() {
                            ui.selectable_value(&mut chosen, k, &p.name);
                        }
                        ui.separator();
                        let r = ui.selectable_label(false, "+ New strategy");
                        start_new = hover(r, "+ New strategy").clicked();
                    })
                    .response
                    .accessible_name("Strategy");
                hover(picker, "Strategy");
                if start_new {
                    t.new_preset(ui.ctx());
                } else if chosen != t.active {
                    t.select_preset(ui.ctx(), chosen);
                }
                ui.add_space(4.0);
                if hover(chip(ui, "Manual", t.mode == Mode::Manual), "Manual").clicked() {
                    t.mode = Mode::Manual;
                }
                let auto_text = crate::trade_view::auto_label(t);
                let auto = chip(ui, auto_text, t.mode == Mode::Auto);
                if hover(auto, auto_text).clicked() {
                    t.mode = Mode::Auto;
                }
                ui.add_space(6.0);
                hover(
                    ui.label(RichText::new("Alerts").color(MUTED).size(12.5)),
                    "Alerts",
                );
                let r = ui.add(egui::Checkbox::without_text(&mut t.alerts));
                hover(r.accessible_name("Alerts"), "Alerts");

                let end = t.end();
                if let (Some(ev), true) = (&t.eval, end > 0) {
                    let (m, n) = (ev.met[end - 1] as usize, t.preset().conditions.len());
                    let (txt, all_met) = signal_label(m, n);
                    let color = if all_met { GOLD } else { MUTED };
                    let r = Frame::new()
                        .stroke(Stroke::new(1.0, color))
                        .corner_radius(4)
                        .inner_margin(Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            hover(
                                ui.label(RichText::new(txt).color(color).size(12.5)),
                                "Signal now",
                            );
                        });
                    hover(r.response, "Signal now");
                }
                let label = crate::trade_view::enter_label(t);
                if hover(gold_button(ui, label), label).clicked() && end > 0 {
                    let px = t.bars()[end - 1].close;
                    t.paper_entry(end - 1, px, "manual");
                }
                crate::trade_view::bar_chips(ui, t);
                if let Some(e) = &t.preset_error {
                    let color = if t.needs_condition() { GOLD } else { RED };
                    ui.label(RichText::new(e).color(color).size(12.0));
                }
            });
        });
}

/// The signal chip's text and whether every condition is met. A strategy with
/// no condition has nothing to meet, so it never counts as met.
fn signal_label(met: usize, conditions: usize) -> (String, bool) {
    if conditions == 0 {
        ("No condition yet".to_string(), false)
    } else {
        (
            format!("Signal now, {met} of {conditions} met"),
            met == conditions,
        )
    }
}

/// Left icon rail: builder, presets, chart, results, options, the Guide, and
/// bot settings at the bottom.
fn rail(t: &mut Terminal, ui: &mut Ui) {
    use crate::icons::{self, Icon};
    Panel::left("rail")
        .exact_size(52.0)
        .resizable(false)
        .frame(bar_frame(PANEL).inner_margin(Margin::symmetric(8, 10)))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            rail_nav(ui, &mut t.view, &mut t.builder.side);
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                let on = t.settings_open;
                let resp = icons::button(ui, Icon::Sliders, 34.0, on, "Bot settings");
                named(&resp, on, "Bot settings");
                if resp.clicked() {
                    t.settings_open = !t.settings_open;
                }
            });
        });
}

/// Accessible name and on state of an icon button, which has no text of its own.
fn named(resp: &egui::Response, on: bool, name: &str) {
    let enabled = resp.enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, name));
}

/// The view entries of the rail. Apart from `Terminal` so a test can click them.
pub(crate) fn rail_nav(ui: &mut Ui, view: &mut View, side: &mut crate::builder::Side) {
    use crate::builder::Side;
    use crate::icons::{self, Icon};
    let graph = *view == View::Graph;
    let items = [
        (Icon::Builder, "Builder", graph && *side == Side::Nodes),
        (Icon::Folder, "Presets", graph && *side == Side::Presets),
        (Icon::Candles, "Chart", *view == View::Chart),
        (Icon::Bars, "Results", *view == View::Results),
        (Icon::Columns, "Options", *view == View::Options),
        (Icon::Info, "Guide", *view == View::Guide),
    ];
    for (k, (icon, tip, on)) in items.into_iter().enumerate() {
        let resp = icons::button(ui, icon, 34.0, on, tip);
        named(&resp, on, tip);
        if resp.clicked() {
            match k {
                0 => (*view, *side) = (View::Graph, Side::Nodes),
                1 => (*view, *side) = (View::Graph, Side::Presets),
                2 => *view = View::Chart,
                3 => *view = View::Results,
                4 => *view = View::Options,
                _ => *view = View::Guide,
            }
        }
    }
}

fn replay_bar(t: &mut Terminal, ui: &mut Ui) {
    let n = t.bars().len();
    let Some(c) = t.replay else { return };
    Panel::top("replay").frame(bar_frame(BG)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let time = t.bars().get(c).map_or(String::new(), |b| fmt::hm(b.t_ms));
            ui.label(RichText::new("Replay").strong());
            ui.label(
                RichText::new(format!("candle {} of {}, {time}", c + 1, n))
                    .color(MUTED)
                    .monospace(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if hover(chip(ui, "Exit replay", false), "Exit replay").clicked() {
                    t.replay = None;
                }
                if hover(chip(ui, "Forward 10", false), "Forward 10").clicked() {
                    t.replay = Some((c + 10).min(n - 1));
                }
                if hover(gold_button(ui, "Forward"), "Forward").clicked() {
                    t.replay = Some((c + 1).min(n - 1));
                }
                if hover(chip(ui, "Back", false), "Back").clicked() {
                    t.replay = Some(c.saturating_sub(1));
                }
                ui.label(RichText::new("arrow keys step").color(DIM).size(12.0));
            });
        });
    });
}

fn signal_banner(t: &mut Terminal, ui: &mut Ui) {
    let end = t.end();
    let fired = end > 0
        && t.alerts
        && t.eval.as_ref().is_some_and(|e| e.signal[end - 1])
        && t.skipped_t != Some(t.bars()[end - 1].t_ms);
    if !fired {
        return;
    }
    let i = end - 1;
    let px = t.bars()[i].close;
    let msg = format!(
        "{} signal now. All {} conditions met at {}",
        t.preset().name,
        t.preset().conditions.len(),
        fmt::px(px)
    );
    Panel::top("banner")
        .frame(
            Frame::new()
                .fill(gold_dim())
                .stroke(Stroke::new(1.0, GOLD))
                .inner_margin(Margin::symmetric(12, 6)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, p) = ui.allocate_painter(Vec2::splat(8.0), egui::Sense::hover());
                p.circle_filled(r.rect.center(), 3.5, GOLD);
                ui.label(RichText::new(msg).color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if hover(chip(ui, "Skip", false), "Skip").clicked() {
                        t.skipped_t = Some(t.bars()[i].t_ms);
                    }
                    let label = crate::trade_view::enter_label(t);
                    if hover(gold_button(ui, label), label).clicked() {
                        t.paper_entry(i, px, "manual");
                        t.skipped_t = Some(t.bars()[i].t_ms);
                    }
                });
            });
        });
}

fn tool_strip(t: &mut Terminal, ui: &mut Ui) {
    Panel::left("tools")
        .exact_size(46.0)
        .resizable(false)
        .frame(bar_frame(PANEL).inner_margin(Margin::symmetric(4, 8)))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                let c = &mut t.chart;
                chart_flow::toggle_column(ui, c);
                ui.separator();
                let plus = ui.add(Button::new(RichText::new("+").monospace()).frame(false));
                if hover(plus, "+").clicked() {
                    let least = crate::chart_footprint::min_visible(c.show_footprint);
                    c.visible = (c.visible * 4 / 5).max(least);
                }
                let minus = ui.add(Button::new(RichText::new("-").monospace()).frame(false));
                if hover(minus, "-").clicked() {
                    c.visible = (c.visible * 5 / 4).min(crate::chart::MAX_VISIBLE);
                }
                let end =
                    ui.add(Button::new(RichText::new("END").monospace().size(10.5)).frame(false));
                if hover_or(end, "END", "jump to newest").clicked() {
                    c.offset = 0;
                }
            });
        });
}

fn footer(t: &mut Terminal, ui: &mut Ui) {
    Panel::bottom("signals")
        .frame(bar_frame(PANEL))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                hover(
                    ui.label(RichText::new("Signals").color(MUTED).size(12.5)),
                    "Signals",
                );
                let p = t.preset();
                for (k, id) in p.conditions.iter().enumerate() {
                    let label =
                        p.graph
                            .nodes
                            .iter()
                            .find(|n| &n.id == id)
                            .map_or(id.as_str(), |n| {
                                if n.label.is_empty() { &n.id } else { &n.label }
                            });
                    Frame::new()
                        .fill(RAISED)
                        .stroke(Stroke::new(1.0, LINE))
                        .corner_radius(10)
                        .inner_margin(Margin::symmetric(8, 1))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("{} {label}", k + 1))
                                    .size(12.0)
                                    .color(SIGNAL),
                            );
                        });
                }
                // The legend on the right keeps its place: the newest log line gets the
                // room that is left (the legend's width is known from the frame before)
                // and is cut short with an ellipsis on a narrow window.
                let legend_id = ui.scope_id().with("footer-legend-w");
                let legend_w = ui
                    .data(|d| d.get_temp::<f32>(legend_id))
                    .unwrap_or(LEGEND_GUESS_W);
                let room = ui.available_width() - legend_w - STATUS_GAP - 10.0;
                if let (Some(last), true) = (t.log.last(), room >= MIN_STATUS_W) {
                    ui.add_space(10.0);
                    let text = RichText::new(last).color(MUTED).size(11.5).monospace();
                    let size = Vec2::new(room, ui.available_height());
                    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(text).truncate())
                    })
                    .inner
                    .on_hover_text(last);
                }
                let legend = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (name, color) in [
                        ("you traded", TEXT),
                        ("bot traded", GOLD),
                        ("signal", SIGNAL),
                    ] {
                        ui.label(RichText::new(name).color(MUTED).size(12.0));
                        let (r, p) =
                            ui.allocate_painter(Vec2::new(10.0, 10.0), egui::Sense::hover());
                        let c = r.rect.center();
                        p.add(egui::Shape::convex_polygon(
                            vec![
                                c + Vec2::new(0.0, -4.0),
                                c + Vec2::new(-4.0, 3.5),
                                c + Vec2::new(4.0, 3.5),
                            ],
                            color,
                            Stroke::NONE,
                        ));
                        ui.add_space(6.0);
                    }
                    ui.min_rect().width()
                });
                ui.data_mut(|d| d.insert_temp(legend_id, legend.inner));
            });
        });
}

fn main_view(t: &mut Terminal, ui: &mut Ui) {
    match t.view {
        View::Graph => return crate::builder::show(ui, t),
        View::Results => return results::show_full(ui, t),
        View::Options => return crate::options_view::show(ui, t),
        View::Guide => return crate::guide::show(ui, t),
        View::Chart => {}
    }
    if t.snap.is_none() {
        let msg = match &t.feed {
            Feed::Failed(e) => format!("Could not load {} {}.\n{e}", t.coin, t.interval),
            _ => format!("Loading {} {} from Hyperliquid", t.coin, t.interval),
        };
        ui.centered_and_justified(|ui| ui.label(RichText::new(msg).color(MUTED)));
        return;
    }
    if t.eval.is_none() {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("Preset has errors; open the Builder to fix it.").color(RED))
        });
        return;
    }
    let gex = gex_frame(t, ui);
    draw_chart(t, ui, gex.as_ref());
}

/// One frame of the GEX switch: the chain is fetched here too (never in
/// replay), and the chart wakes again when its answer or the next fetch is due.
fn gex_frame(t: &mut Terminal, ui: &Ui) -> Option<crate::chart_gex::GexView> {
    let (on, replay, now) = (t.chart.show_gex, t.replay.is_some(), data::now_ms());
    let gex = crate::chart_gex::frame(&mut t.options, &t.coin, on, replay, now);
    if let Some(ms) = crate::chart_gex::repaint_after_ms(&t.options, on, replay, now) {
        let wait = std::time::Duration::from_millis(u64::try_from(ms).unwrap_or(0));
        ui.ctx().request_repaint_after(wait);
    }
    gex
}

/// The chart with the strategy's marks, the trades and the GEX levels.
fn draw_chart(t: &mut Terminal, ui: &mut Ui, gex: Option<&crate::chart_gex::GexView>) {
    let from = t.history.from;
    let status = t.history.link.status();
    t.chart.delta_text =
        flow_history::delta_text(from, &t.coin, &t.interval, &status, data::now_ms());
    let end = t.end();
    let range_edges = t
        .report
        .as_ref()
        .and_then(|_| crate::range::edge_indices(&t.range, t.bt_from, t.bt_bars().len()));
    let (Some(snap), Some(ev), Some(overlays)) =
        (t.snap.as_ref(), t.eval.as_ref(), t.overlays.as_ref())
    else {
        return;
    };
    let empty = Vec::new();
    let trades = t.report.as_ref().map_or(&empty, |r| &r.trades);
    // Binance has no split for a candle still forming.
    let recorded = snap.forming.as_ref().filter(|_| from == FlowFrom::Recorded);
    let forming_delta = recorded.and_then(|f| {
        let step = crate::data::interval_ms(&t.interval)?;
        t.flow.rec.forming_delta(f.t_ms, step)
    });
    let input = ChartInput {
        bars: &snap.bars,
        end,
        forming: snap.forming.as_ref(),
        forming_delta,
        eval: ev,
        preset: &t.presets[t.active],
        overlays,
        trades,
        trade_offset: t.bt_from,
        range_edges,
        manual: &t.manual,
        flow: data::interval_ms(&t.interval).map(|step_ms| FlowSource {
            rec: &t.flow.rec,
            step_ms,
        }),
    };
    chart::show_with(ui, &mut t.chart, &input, gex);
}

fn settings_window(t: &mut Terminal, ui: &mut Ui) {
    let mut open = t.settings_open;
    let mut changed = false;
    let mut save = false;
    let mut pick = None;
    let mut real = false;
    egui::Window::new("Bot settings").open(&mut open).resizable(false).default_width(300.0).show(ui.ctx(), |ui| {
        let p = &mut t.presets[t.active];
        egui::Grid::new("settings").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            let mut row = |ui: &mut Ui, label: &str, w: egui::DragValue| {
                let key = format!("Bot settings > {label}");
                hover(ui.label(RichText::new(label).color(MUTED)), &key);
                changed |= hover(ui.add(w), &key).changed();
                ui.end_row();
            };
            row(ui, "Risk per trade", egui::DragValue::new(&mut p.risk.risk_per_trade).range(0.0005..=0.05).speed(0.0005).fixed_decimals(4));
            row(ui, "Max leverage", egui::DragValue::new(&mut p.risk.max_leverage).range(1.0..=50.0).speed(0.1));
            row(ui, "Max notional $", egui::DragValue::new(&mut p.risk.max_notional_usd).range(10.0..=1e7).speed(50.0));
            row(ui, "Daily loss stop", egui::DragValue::new(&mut p.risk.daily_loss_stop).range(0.005..=1.0).speed(0.005).fixed_decimals(3));
            row(ui, "Stop (ATR)", egui::DragValue::new(&mut p.exit.stop_atr).range(0.1..=10.0).speed(0.05));
            row(ui, "Target (ATR)", egui::DragValue::new(&mut p.exit.target_atr).range(0.1..=20.0).speed(0.05));
            row(ui, "Max bars held", egui::DragValue::new(&mut p.exit.max_bars).range(1..=5_000));
            row(ui, "Slippage bps", egui::DragValue::new(&mut t.cfg.slippage_bps).range(0.0..=100.0).speed(0.5));
        });
        pick = flow_source_rows(ui, t.history.from);
        ui.add_space(6.0);
        ui.label(RichText::new("Fees 0.045% taker, 0.015% maker (Hyperliquid base tier). Paper unless real orders are armed.").color(DIM).size(11.5));
        if hover(ui.button("Save preset to presets/"), "Save preset to presets/").clicked() {
            save = true;
        }
        real |= crate::trade_view::open_button(ui);
        ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).color(DIM).monospace().size(10.0));
    });
    t.settings_open = open;
    if real {
        t.trade.window_open = true;
    }
    if let Some(from) = pick {
        t.set_flow_from(ui.ctx(), from);
    }
    if changed {
        t.builder.dirty = true;
        t.recompute();
    }
    if save {
        t.save_preset();
    }
}

/// "Order flow from" in Bot settings: the label, a chip per source and a
/// sentence on the chosen one. Returns the source clicked, if any.
fn flow_source_rows(ui: &mut Ui, from: FlowFrom) -> Option<FlowFrom> {
    ui.add_space(6.0);
    let label = ui.label(RichText::new("Order flow from").color(MUTED));
    hover(label, "Bot settings > Order flow from");
    let mut pick = None;
    ui.horizontal(|ui| {
        for (each, name) in FLOW_CHIPS {
            let key = format!("Bot settings > {name}");
            if hover(chip(ui, name, from == each), &key).clicked() {
                pick = Some(each);
            }
        }
    });
    ui.label(RichText::new(from.about()).color(MUTED).size(11.5));
    pick
}

#[cfg(test)]
#[path = "panels_tests.rs"]
mod layout_tests;

#[cfg(test)]
mod tests {
    use super::signal_label;

    #[test]
    fn a_strategy_without_a_condition_never_reads_as_met() {
        assert_eq!(signal_label(0, 0), ("No condition yet".to_string(), false));
    }

    #[test]
    fn the_signal_chip_counts_conditions_and_lights_only_when_all_are_met() {
        assert_eq!(
            signal_label(0, 2),
            ("Signal now, 0 of 2 met".to_string(), false)
        );
        assert_eq!(
            signal_label(1, 2),
            ("Signal now, 1 of 2 met".to_string(), false)
        );
        assert_eq!(
            signal_label(2, 2),
            ("Signal now, 2 of 2 met".to_string(), true)
        );
    }
}
