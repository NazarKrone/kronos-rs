// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The footprint on the chart: inside each wide candle, the taker volume at each
//! price as "sell x buy" cells. Pure helpers come first so they test without a window.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{Align2, Color32, FontId, Galley, Painter, Pos2, Rect, Stroke, StrokeKind};
use kronos_core::Bar;

use crate::chart::{Pane, Scale, candle};
use crate::flow::Recorder;
use crate::flow_footprint::FpCell;
use crate::theme::*;

/// Candles narrower than this get no footprint.
pub const MIN_SLOT_W: f32 = 46.0;
/// A row is never shorter than this many pixels.
pub const MIN_ROW_H: f32 = 13.0;
/// The narrow candle takes this share of its slot, at the left.
pub const CANDLE_SHARE: f32 = 0.2;
/// The tint of a fully one-sided cell.
pub const MAX_TINT: f32 = 0.6;
pub const NARROW_TEXT: &str = "Zoom in to see the footprint.";
pub const TOO_NARROW_TEXT: &str = "The window is too narrow for the footprint.";
pub const EMPTY_TEXT: &str = "No recorded footprint in view. It records while the app is open.";
/// Most candles kept in the cache before it starts over.
const CACHE_CAP: usize = 512;
/// Space kept free beside the candle and before the next slot.
const GAP: f32 = 1.0;
/// Rows of a coarser view than this are not worth a cell each.
const MAX_MULTIPLE: f64 = 1e6;
/// Where the note sits under the top left readouts.
const NOTE_AT: (f32, f32) = (8.0, 40.0);
/// Fewest candles in view while the footprint is on: at the smallest window
/// (a plot of about 788 px) this still gives 98 px slots.
pub const FP_MIN_VISIBLE: usize = 8;

/// What the footprint is read from: the recorder and the candle length in ms.
#[derive(Clone, Copy)]
pub struct FlowSource<'a> {
    pub rec: &'a Recorder,
    pub step_ms: i64,
}

/// True when a candle slot of `slot_w` px is wide enough for cells.
pub fn fits(slot_w: f32) -> bool {
    slot_w >= MIN_SLOT_W
}

/// Fewest candles the chart may show: fewer while the footprint is on, so
/// its slots can be wide enough at the smallest window.
pub fn min_visible(footprint_on: bool) -> usize {
    if footprint_on {
        FP_MIN_VISIBLE
    } else {
        crate::chart::MIN_VISIBLE
    }
}

/// Smallest round number of footprint steps (1, 2, 5, 10, 20, 50, ...) that
/// makes a row at least `MIN_ROW_H` px tall when one price unit is
/// `px_per_unit` px. Round numbers change rarely, so panning keeps the rows.
pub fn row_multiple(step: f64, px_per_unit: f64) -> Option<u32> {
    let px_per_step = step * px_per_unit;
    if !(px_per_step.is_finite() && px_per_step > 0.0) {
        return None;
    }
    let want = f64::from(MIN_ROW_H);
    // Seven decades reach MAX_MULTIPLE.
    (0..7)
        .flat_map(|e| [1.0, 2.0, 5.0].map(|m| m * 10f64.powi(e)))
        .chain([MAX_MULTIPLE])
        .filter(|n| *n <= MAX_MULTIPLE)
        .find(|n| n * px_per_step >= want)
        .map(|n| n as u32)
}

/// The row height in price: a whole multiple of the footprint step.
pub fn row_step(step: f64, px_per_unit: f64) -> Option<f64> {
    row_multiple(step, px_per_unit).map(|n| step * f64::from(n))
}

/// Compact volume: 0.42, 12, 1.2K. Not a number or negative gives "-".
pub fn compact(v: f64) -> String {
    if !v.is_finite() || v < 0.0 {
        return "-".into();
    }
    match v {
        0.0 => "0".into(),
        v if v < 0.01 => "<0.01".into(),
        v if v >= 999_950.0 => format!("{:.1}M", v / 1e6),
        v if v >= 999.5 => format!("{:.1}K", v / 1e3),
        v if v >= 9.95 => format!("{v:.0}"),
        v if v >= 0.995 => format!("{v:.1}"),
        v => format!("{v:.2}"),
    }
}

/// "sell x buy" of one row.
pub fn cell_text(c: &FpCell) -> String {
    format!("{} x {}", compact(c.sell), compact(c.buy))
}

/// The two ways a row can be labelled, widest first: "sell x buy" and "sellxbuy".
pub fn cell_labels(c: &FpCell) -> [String; 2] {
    let tight = format!("{}x{}", compact(c.sell), compact(c.buy));
    [cell_text(c), tight]
}

/// The first (widest) label that fits whole, or None: a number is never shown cut.
pub fn pick_label<T>(forms: impl IntoIterator<Item = T>, fits: impl Fn(&T) -> bool) -> Option<T> {
    forms.into_iter().find(|f| fits(f))
}

/// Tint strength: 0 at balance, `MAX_TINT` when one side has everything, 0 without volume.
pub fn imbalance_alpha(buy: f64, sell: f64) -> f32 {
    let total = buy + sell;
    if !(buy.is_finite() && sell.is_finite() && buy >= 0.0 && sell >= 0.0 && total > 0.0) {
        return 0.0;
    }
    ((((buy - sell) / total).abs() as f32) * MAX_TINT).min(MAX_TINT)
}

/// Green when buyers lead, red otherwise, clear without volume.
pub fn cell_tint(buy: f64, sell: f64) -> Color32 {
    let a = imbalance_alpha(buy, sell);
    if a <= 0.0 {
        return Color32::TRANSPARENT;
    }
    if buy > sell { GREEN } else { RED }.gamma_multiply(a)
}

/// The line to show at the top left, if any: too narrow (and whether zooming
/// in can still help), or nothing recorded.
pub fn note_text(fits: bool, drawn: usize, at_min: bool) -> Option<&'static str> {
    match (fits, drawn, at_min) {
        (false, _, true) => Some(TOO_NARROW_TEXT),
        (false, _, false) => Some(NARROW_TEXT),
        (true, 0, _) => Some(EMPTY_TEXT),
        _ => None,
    }
}

/// Where a slot's parts sit on x.
#[derive(Clone, Copy, Debug)]
pub struct Zones {
    pub candle_x: f32,
    pub candle_w: f32,
    pub cells_left: f32,
    pub cells_right: f32,
}

/// The narrow candle at the left of the slot, the cells in the rest with a gap on both sides.
pub fn zones(slot_left: f32, slot_w: f32) -> Zones {
    let candle_w = slot_w * CANDLE_SHARE;
    Zones {
        candle_x: slot_left + candle_w / 2.0,
        candle_w,
        cells_left: slot_left + candle_w + GAP,
        cells_right: slot_left + slot_w - GAP,
    }
}

/// One drawn cell. Its label is in `FpCandle::labels`.
#[derive(Clone, Debug)]
pub struct CellBox {
    pub rect: Rect,
    pub tint: Color32,
    pub widest: bool,
}

/// Index of the row with the most volume; the highest price wins a tie.
pub fn widest_row(cells: &[FpCell]) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (k, c) in cells.iter().enumerate() {
        let v = c.buy + c.sell;
        if v.is_finite() && best.is_none_or(|(_, b)| v > b) {
            best = Some((k, v));
        }
    }
    best.map(|(k, _)| k)
}

/// Rectangles of the rows of one candle, from `price_hi` down to `price_lo`.
pub fn layout_cells(z: &Zones, pp: &Pane, cells: &[FpCell]) -> Vec<CellBox> {
    let widest = widest_row(cells);
    cells
        .iter()
        .enumerate()
        .map(|(k, c)| CellBox {
            rect: Rect::from_min_max(
                Pos2::new(z.cells_left, pp.y(c.price_hi)),
                Pos2::new(z.cells_right, pp.y(c.price_lo)),
            ),
            tint: cell_tint(c.buy, c.sell),
            widest: widest == Some(k),
        })
        .collect()
}

/// What a candle's cells are cached under: every input of
/// `Recorder::footprint`, so a hit is always what a fresh call would give.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FpKey {
    /// Which recorder (one per coin and launch).
    pub rec: u64,
    pub version: u64,
    /// Candle length.
    pub step_ms: i64,
    pub open_ms: i64,
    /// The candle's volume, which the 2% check reads.
    pub volume_bits: u64,
    pub row_bits: u64,
}

impl FpKey {
    pub fn of(src: &FlowSource, bar: &Bar, row_step: f64) -> Self {
        Self {
            rec: src.rec.id(),
            version: src.rec.version(),
            step_ms: src.step_ms,
            open_ms: bar.t_ms,
            volume_bits: bar.volume.to_bits(),
            row_bits: row_step.to_bits(),
        }
    }
}

/// The cells of one candle and their labels, built once.
#[derive(Clone, Debug)]
pub struct FpCandle {
    pub cells: Vec<FpCell>,
    /// `cell_labels` of each cell, in the same order.
    pub labels: Vec<[String; 2]>,
}

impl FpCandle {
    fn new(cells: Vec<FpCell>) -> Self {
        let labels = cells.iter().map(cell_labels).collect();
        Self { cells, labels }
    }
}

/// Cells per candle. A candle with no footprint is remembered as `None`.
#[derive(Default)]
pub struct FpCache {
    map: HashMap<FpKey, Option<FpCandle>>,
    /// (recorder, version) of the entries held.
    newest: (u64, u64),
    /// How many times a candle was built (for tests).
    pub builds: u32,
}

impl FpCache {
    /// Builds the entry for `key` unless it is there. Another recorder or a
    /// new version drops every old entry.
    pub fn ensure(&mut self, key: FpKey, build: impl FnOnce() -> Option<Vec<FpCell>>) {
        if (key.rec, key.version) != self.newest {
            self.map.clear();
            self.newest = (key.rec, key.version);
        }
        if self.map.contains_key(&key) {
            return;
        }
        if self.map.len() >= CACHE_CAP {
            self.map.clear();
        }
        self.builds += 1;
        self.map.insert(key, build().map(FpCandle::new));
    }

    pub fn candle(&self, key: &FpKey) -> Option<&FpCandle> {
        self.map.get(key)?.as_ref()
    }

    #[cfg(test)]
    pub fn cells(&self, key: &FpKey) -> Option<&[FpCell]> {
        self.candle(key).map(|c| c.cells.as_slice())
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }
}

/// The footprint of `bar` from the cache, built on a miss.
pub fn cached<'c>(
    cache: &'c mut FpCache,
    src: &FlowSource,
    bar: &Bar,
    row_step: f64,
) -> Option<&'c FpCandle> {
    let key = FpKey::of(src, bar, row_step);
    cache.ensure(key, || src.rec.footprint(bar, src.step_ms, row_step));
    cache.candle(&key)
}

/// A candle drawn the way a footprint candle is: narrow, at the left of its slot.
pub fn side_candle(p: &Painter, x: f32, slot_w: f32, pp: &Pane, b: &Bar, alpha: f32) {
    let z = zones(x - slot_w / 2.0, slot_w);
    candle(p, z.candle_x, z.candle_w, pp, b, alpha);
}

/// Pixels per price unit of the pane.
fn px_per_unit(pp: &Pane) -> f64 {
    f64::from(pp.rect.height()) / (pp.hi - pp.lo).max(f64::EPSILON)
}

/// Draws the candles of the window, each narrow at the left of its slot; a
/// candle with a footprint gets its cells beside it. Returns how many candles
/// had a footprint. Work is proportional to the candles in `bars`, which end
/// at the replay cursor.
pub fn draw_window(
    p: &Painter,
    (clip, src): (Rect, Option<&FlowSource>),
    sc: &Scale,
    pp: &Pane,
    cache: &mut FpCache,
    bars: &[Bar],
) -> usize {
    let row = src.and_then(|s| Some((s, row_step(s.rec.fp_step()?, px_per_unit(pp))?)));
    let mut drawn = 0;
    for (k, b) in bars.iter().enumerate() {
        let x = sc.x(sc.start + k);
        side_candle(p, x, sc.bar_w, pp, b, 1.0);
        let Some((s, rs)) = row else { continue };
        if let Some(fc) = cached(cache, s, b, rs) {
            draw_cells(&p.with_clip_rect(clip), sc, pp, x, fc);
            drawn += 1;
        }
    }
    drawn
}

fn draw_cells(p: &Painter, sc: &Scale, pp: &Pane, x: f32, fc: &FpCandle) {
    let z = zones(x - sc.bar_w / 2.0, sc.bar_w);
    let boxes = layout_cells(&z, pp, &fc.cells);
    let shown = |r: &Rect| r.bottom() >= pp.rect.top() && r.top() <= pp.rect.bottom();
    for (c, forms) in boxes.iter().zip(&fc.labels).filter(|(c, _)| shown(&c.rect)) {
        // A solid base first: grid, band and VWAP lines must not show through a number.
        p.rect_filled(c.rect, 0.0, BG);
        p.rect_filled(c.rect, 0.0, c.tint);
        draw_label(p, c.rect, forms);
    }
    if let Some(c) = boxes.iter().find(|c| c.widest) {
        p.rect_stroke(c.rect, 0.0, Stroke::new(1.0, TEXT), StrokeKind::Inside);
    }
}

/// The widest label that fits the cell whole, centred; none when none fits.
fn draw_label(p: &Painter, rect: Rect, forms: &[String; 2]) {
    let font = FontId::monospace(10.0);
    // egui keeps laid out text in its own cache; only the label is copied.
    let galleys = forms
        .iter()
        .map(|t| p.layout_no_wrap(t.clone(), font.clone(), TEXT));
    let fits = |g: &Arc<Galley>| g.size().x <= rect.width() && g.size().y <= rect.height() + 1.0;
    if let Some(g) = pick_label(galleys, fits) {
        let at = rect.center() - g.size() / 2.0;
        p.with_clip_rect(rect).galley(at, g, TEXT);
    }
}

/// The one dim line at the top left when the footprint is on but not shown.
/// `at_min`: the view already shows the fewest candles it can.
pub fn draw_note(p: &Painter, price: Rect, (slot_w, at_min): (f32, bool), drawn: usize) {
    if let Some(t) = note_text(fits(slot_w), drawn, at_min) {
        p.text(
            price.left_top() + eframe::egui::Vec2::new(NOTE_AT.0, NOTE_AT.1),
            Align2::LEFT_TOP,
            t,
            FontId::monospace(10.5),
            DIM,
        );
    }
}

#[cfg(test)]
#[path = "chart_footprint_tests.rs"]
mod tests;
