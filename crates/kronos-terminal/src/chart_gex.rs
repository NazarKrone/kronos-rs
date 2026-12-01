// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The GEX switch on the chart: the gamma flip and the strikes with the most
//! call and put gamma, drawn as levels on the price. The numbers come from
//! the Options page's link. While the switch is on and replay is off, the
//! chart view fetches the chain (never the trades) with
//! `OptionsLink::frame_chain`. Pure helpers come first.

use eframe::egui::{Color32, FontId, Painter, Pos2, Rect, Shape, Stroke};
use kronos_options::Venue;

use crate::chart::Pane;
use crate::chart_flow::{self, EdgeNote};
use crate::chart_labels::paint_backing;
use crate::options_chart::strike;
use crate::options_link::{ChainData, OptionsLink};
use crate::options_view::venue_name;
use crate::theme::{DIM, GREEN, RED, TEXT};

/// Space between two stacked level labels, px; more than the two backing
/// margins, so the backings never overlap.
pub const LABEL_GAP: f32 = 3.0;
/// Distance of the level labels and the status line from the plot's left edge, px.
const LEFT_PAD: f32 = 6.0;
/// Distance of the status line from the bottom of the price pane, px.
const STATUS_BOTTOM_PAD: f32 = 2.0;
/// Room the status line leaves at the right for the fib lookback note, px.
const STATUS_RIGHT_ROOM: f32 = 140.0;
/// The status line wraps at this width at the least, px.
const STATUS_MIN_W: f32 = 160.0;

/// How soon the chart looks again while a fetch runs or a retry counts down, ms.
pub const POLL_MS: i64 = 1_000;

pub const REPLAY_TEXT: &str = "GEX levels are live data. They are hidden in replay.";
/// What the three lines mean, in the status line under them.
const KEY_TEXT: &str =
    "Estimates of where option hedging is heaviest. Hover the GEX switch for what each line means.";
const DERIBIT_TEXT: &str = " Open interest is 8 hours old.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelKind {
    /// The strike with the most call gamma.
    Call,
    /// The strike with the most put gamma.
    Put,
    /// The price where net gamma changes sign.
    Flip,
}

/// One gamma level, USD per coin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub kind: LevelKind,
    pub price: f64,
}

impl Level {
    /// "call gamma 60,000", "put gamma 58,000" or "gamma flip 59,041".
    pub fn label(&self) -> String {
        let name = match self.kind {
            LevelKind::Call => "call gamma",
            LevelKind::Put => "put gamma",
            LevelKind::Flip => "gamma flip",
        };
        format!("{name} {}", strike(self.price))
    }

    /// "gamma flip 63,563, above the view".
    pub fn edge_text(&self, above: bool) -> String {
        let side = if above { "above" } else { "below" };
        format!("{}, {side} the view", self.label())
    }

    pub fn color(&self) -> Color32 {
        match self.kind {
            LevelKind::Call => GREEN,
            LevelKind::Put => RED,
            LevelKind::Flip => TEXT,
        }
    }
}

/// The levels of a chain that have a finite price: the call strike, the put
/// strike, then the flip. A level the chain does not have is left out.
pub fn levels(c: &ChainData) -> Vec<Level> {
    [
        (LevelKind::Call, c.totals.top_call_gamma_strike),
        (LevelKind::Put, c.totals.top_put_gamma_strike),
        (LevelKind::Flip, c.flip),
    ]
    .into_iter()
    .filter_map(|(kind, p)| {
        p.filter(|p| p.is_finite())
            .map(|price| Level { kind, price })
    })
    .collect()
}

/// What the chart draws for the GEX switch in one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct GexView {
    pub levels: Vec<Level>,
    /// The status line at the bottom left of the price pane.
    pub status: String,
}

/// The GEX switch for one frame of the chart view. Off: `None`, and the link
/// is not touched. In replay: the replay note, no levels, nothing fetched.
/// Else one chain-only frame of the link, then the levels and the status.
pub fn frame(
    link: &mut OptionsLink,
    coin: &str,
    on: bool,
    replay: bool,
    now_ms: i64,
) -> Option<GexView> {
    if !on {
        return None;
    }
    if replay {
        let status = REPLAY_TEXT.to_string();
        return Some(GexView {
            levels: Vec::new(),
            status,
        });
    }
    link.frame_chain(coin, now_ms);
    Some(view(link, coin, now_ms))
}

/// The levels and the status line from the link as it stands.
pub fn view(link: &OptionsLink, coin: &str, now_ms: i64) -> GexView {
    let chain = link.data().chain.as_ref().filter(|_| !link.not_listed());
    GexView {
        levels: chain.map_or_else(Vec::new, levels),
        status: status_text(link, coin, now_ms),
    }
}

/// The status line outside replay. While a retry after an error runs it
/// reads as loading. With data and a failed refresh, it says so after the
/// data's time.
pub fn status_text(link: &OptionsLink, coin: &str, now_ms: i64) -> String {
    let venue = venue_name(link.venue());
    if link.not_listed() {
        return format!("GEX: no options are listed for {coin} on {venue}.");
    }
    let st = link.chain_status();
    let failed = st.last_error.is_some() && st.in_flight_since_ms.is_none();
    let next_s = || {
        let wait_ms = st
            .next_due_ms
            .map_or(0, |t| t.saturating_sub(now_ms).max(0));
        (wait_ms + 999) / 1_000
    };
    match (&link.data().chain, failed) {
        (Some(c), false) => ready_text(link.venue(), c.time_ms),
        (Some(c), true) => format!(
            "{} The last refresh failed. Next try in {} s.",
            ready_text(link.venue(), c.time_ms),
            next_s()
        ),
        (None, true) => format!(
            "GEX: could not load from {venue}. Next try in {} s.",
            next_s()
        ),
        (None, false) => format!("GEX: loading option data from {venue}."),
    }
}

/// How soon the chart should be drawn again for the GEX switch, ms, or
/// `None` when nothing will change without input: off, in replay, or loaded
/// with the next fetch far off. A running fetch or a retry countdown looks
/// again within `POLL_MS`; otherwise the chart wakes when the next fetch is due.
pub fn repaint_after_ms(link: &OptionsLink, on: bool, replay: bool, now_ms: i64) -> Option<i64> {
    if !on || replay {
        return None;
    }
    let st = link.chain_status();
    let countdown = st.last_error.is_some() && !link.not_listed();
    if st.in_flight_since_ms.is_some() || countdown {
        return Some(POLL_MS);
    }
    st.next_due_ms
        .map(|t| t.saturating_sub(now_ms).max(POLL_MS))
}

/// "GEX from Bybit options, 12:00 UTC. Call gamma and ..." with the Deribit
/// delay added.
pub fn ready_text(venue: Venue, time_ms: i64) -> String {
    let mut s = format!(
        "GEX from {} options, {} UTC. {KEY_TEXT}",
        venue_name(venue),
        crate::fmt::hm(time_ms)
    );
    if venue == Venue::Deribit {
        s.push_str(DERIBIT_TEXT);
    }
    s
}

/// Splits `levels` into those inside the pane, with their y, and edge notes
/// for those above or below it.
pub fn place(levels: &[Level], pp: &Pane) -> (Vec<(Level, f32)>, Vec<EdgeNote>) {
    let (top, bottom) = (pp.rect.top(), pp.rect.bottom());
    let mut lines = Vec::new();
    let mut notes = Vec::new();
    for l in levels {
        let y = pp.y(l.price);
        match chart_flow::outside_view(y, top, bottom) {
            Some(above) => notes.push(EdgeNote {
                text: l.edge_text(above),
                above,
                color: l.color(),
            }),
            None if y.is_finite() => lines.push((*l, y)),
            None => {}
        }
    }
    (lines, notes)
}

/// Tops of labels of height `h` centred on `ys`, in the order of `ys`. From
/// the top down, a label that would overlap the one above moves down, at
/// least `LABEL_GAP` below it. When that pushes the lowest past `bottom`,
/// the stack moves up from there instead.
pub fn stack_label_tops(ys: &[f32], h: f32, bottom: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..ys.len()).collect();
    order.sort_by(|&a, &b| ys[a].total_cmp(&ys[b]));
    let mut tops: Vec<f32> = ys.iter().map(|y| y - h / 2.0).collect();
    for w in order.windows(2) {
        tops[w[1]] = tops[w[1]].max(tops[w[0]] + h + LABEL_GAP);
    }
    if let Some(&low) = order.last() {
        tops[low] = tops[low].min(bottom - h);
    }
    for w in order.windows(2).rev() {
        tops[w[0]] = tops[w[0]].min(tops[w[1]] - h - LABEL_GAP);
    }
    tops
}

/// The 1 px dashed level lines across the price plot. Drawn before the
/// candles, so in footprint mode they run under the cells.
pub fn draw_lines(p: &Painter, pp: &Pane, gex: &GexView) {
    for (l, y) in place(&gex.levels, pp).0 {
        let ends = [Pos2::new(pp.rect.left(), y), Pos2::new(pp.rect.right(), y)];
        p.extend(Shape::dashed_line(
            &ends,
            Stroke::new(1.0, l.color()),
            4.0,
            4.0,
        ));
    }
}

/// Everything drawn over the candles: the level labels, the edge notes
/// (`extra` is the AVWAP one) and the status line. Without GEX only the
/// edge notes.
pub fn draw_over(p: &Painter, pp: &Pane, gex: Option<&GexView>, extra: Option<EdgeNote>) {
    let Some(gex) = gex else {
        let notes: Vec<EdgeNote> = extra.into_iter().collect();
        return chart_flow::draw_edge_notes(p, pp.rect, &notes);
    };
    let status_top = draw_status(p, pp.rect, &gex.status);
    let (lines, mut notes) = place(&gex.levels, pp);
    draw_labels(p, pp.rect, &lines, status_top - LABEL_GAP);
    notes.extend(extra);
    let room = Rect::from_min_max(pp.rect.min, Pos2::new(pp.rect.right(), status_top));
    chart_flow::draw_edge_notes(p, room, &notes);
}

/// The status line at the bottom left of `rect`, wrapped clear of the fib
/// note at the right. Returns the top of its text.
fn draw_status(p: &Painter, rect: Rect, text: &str) -> f32 {
    let wrap = (rect.width() - LEFT_PAD - STATUS_RIGHT_ROOM).max(STATUS_MIN_W);
    let g = p.layout(text.to_string(), FontId::monospace(10.0), DIM, wrap);
    let top = rect.bottom() - STATUS_BOTTOM_PAD - g.size().y;
    let at = Pos2::new(rect.left() + LEFT_PAD, top);
    paint_backing(p, Rect::from_min_size(at, g.size()));
    p.galley(at, g, DIM);
    top
}

/// The level labels at the left edge, on their lines, stacked so none
/// overlaps another and none runs below `bottom`.
fn draw_labels(p: &Painter, rect: Rect, lines: &[(Level, f32)], bottom: f32) {
    let galleys: Vec<_> = lines
        .iter()
        .map(|(l, _)| p.layout_no_wrap(l.label(), FontId::monospace(10.0), l.color()))
        .collect();
    let h = galleys.first().map_or(0.0, |g| g.size().y);
    let ys: Vec<f32> = lines.iter().map(|(_, y)| *y).collect();
    let tops = stack_label_tops(&ys, h, bottom);
    for (((l, _), g), top) in lines.iter().zip(galleys).zip(tops) {
        let at = Pos2::new(rect.left() + LEFT_PAD, top);
        paint_backing(p, Rect::from_min_size(at, g.size()));
        p.galley(at, g, l.color());
    }
}

#[cfg(test)]
#[path = "chart_gex_tests.rs"]
mod tests;
