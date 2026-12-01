// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The "Range" row at the top of the results panel: chips, two date buttons that open a
//! small calendar, and a one-line summary. It takes the loaded bars and returns the new
//! selection, so it can be tested without a `Terminal`. Nothing here is typed.

use eframe::egui::{
    self, Area, Button, Frame, Id, Key, Order, Rect, RichText, Role, Stroke, TextFormat, Ui, Vec2,
    WidgetInfo, text::LayoutJob,
};
use kronos_core::Bar;

use crate::guide::{hover, hover_or};
use crate::range::{self, Bound, RangeSel};
use crate::theme::{DIM, LINE, MUTED, PANEL, RAISED, TEXT};

/// Chips: label, days, hover text.
const CHIPS: [(&str, u32, &str); 4] = [
    ("1Y", 365, "Last 365 days"),
    ("6M", 182, "Last 182 days"),
    ("3M", 91, "Last 91 days"),
    ("1M", 30, "Last 30 days"),
];

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

/// Width of the popup content; the frame adds its margin on top.
const POPUP_WIDTH: f32 = 228.0;

/// What the row remembers between frames: which popup is open and the month it shows.
#[derive(Default)]
pub struct RangeUi {
    open: Option<Bound>,
    /// Year and month the open popup shows.
    view: (i64, u32),
}

/// First and last day (day starts) of the candles inside `sel`; for an empty custom
/// range, its own days. `None` for All or Last without candles.
fn resolved(bars: &[Bar], sel: &RangeSel) -> Option<(i64, i64)> {
    let r = range::range_indices(bars, sel);
    let day = |ms: i64| ms.div_euclid(86_400_000) * 86_400_000;
    match (
        bars.get(r.start),
        r.end.checked_sub(1).and_then(|i| bars.get(i)),
    ) {
        (Some(a), Some(b)) if !r.is_empty() => Some((day(a.t_ms), day(b.t_ms))),
        _ => match *sel {
            RangeSel::Custom { from_ms, to_ms } => Some((day(from_ms), day(to_ms))),
            _ => None,
        },
    }
}

/// 1080 -> "1,080".
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn summary(bars: &[Bar], sel: &RangeSel) -> String {
    if bars.is_empty() {
        return "No candles loaded".into();
    }
    let n = range::range_indices(bars, sel).len();
    let total = thousands(bars.len());
    match resolved(bars, sel) {
        Some((a, b)) if n > 0 => format!(
            "{} of {total} candles, {} to {}",
            thousands(n),
            range::format_ymd(a),
            range::format_ymd(b)
        ),
        _ => format!("0 of {total} candles"),
    }
}

fn label(ui: &mut Ui, s: &str) -> egui::Response {
    ui.label(RichText::new(s).color(MUTED).size(11.5))
}

fn bound_name(bound: Bound) -> &'static str {
    match bound {
        Bound::From => "From",
        Bound::To => "To",
    }
}

/// "From" in muted text, then the day in monospace; "-" when there is no day.
fn caption(bound: Bound, day: Option<i64>) -> LayoutJob {
    let mut job = LayoutJob::default();
    let small = egui::FontId::proportional(11.5);
    job.append(
        &format!("{} ", bound_name(bound)),
        0.0,
        TextFormat::simple(small, MUTED),
    );
    let text = day.map_or_else(|| "-".to_owned(), range::format_ymd);
    job.append(
        &text,
        0.0,
        TextFormat::simple(egui::FontId::monospace(13.0), TEXT),
    );
    job
}

/// One date button. Its accessible label stays "From" or "To".
fn date_button(ui: &mut Ui, bound: Bound, day: Option<i64>) -> egui::Response {
    let button = Button::new(caption(bound, day))
        .fill(RAISED)
        .stroke(Stroke::new(1.0, LINE))
        .min_size(Vec2::new(0.0, 24.0));
    let resp = ui.add_enabled(day.is_some(), button);
    let enabled = ui.is_enabled() && day.is_some();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, bound_name(bound)));
    resp
}

/// A chip of equal width: selected is gold-marked, a disabled one is DIM and inert.
/// Returns true only for a click on an enabled chip.
fn cell(ui: &mut Ui, size: Vec2, on: bool, enabled: bool, text: &str) -> bool {
    let rich = if enabled {
        RichText::new(text).size(12.0)
    } else {
        RichText::new(text).size(12.0).color(DIM)
    };
    let clicked = ui.add_sized(size, Button::selectable(on, rich)).clicked();
    clicked && enabled
}

fn year_chips(ui: &mut Ui, view: &mut (i64, u32), span: (i64, i64), bars: &[Bar]) {
    let (first, last) = (range::ymd(span.0).0, range::ymd(span.1).0);
    ui.horizontal_wrapped(|ui| {
        for y in first..=last {
            if ui.selectable_label(view.0 == y, y.to_string()).clicked() {
                view.0 = y;
                // Land on a month that has candles, so the grid is never all dim.
                if !range::month_has_candle(bars, y, view.1) {
                    view.1 = (1..=12)
                        .find(|&m| range::month_has_candle(bars, y, m))
                        .unwrap_or(view.1);
                }
            }
        }
    });
}

fn month_chips(ui: &mut Ui, view: &mut (i64, u32), bars: &[Bar]) {
    for row in MONTHS.chunks(6).enumerate() {
        ui.horizontal(|ui| {
            for (i, name) in row.1.iter().enumerate() {
                let m = (row.0 * 6 + i) as u32 + 1;
                let ok = range::month_has_candle(bars, view.0, m);
                if cell(ui, Vec2::new(34.0, 22.0), view.1 == m, ok, name) {
                    view.1 = m;
                }
            }
        });
    }
}

/// The day grid; returns the picked day start.
fn day_grid(ui: &mut Ui, view: (i64, u32), bars: &[Bar], cur: i64) -> Option<i64> {
    let size = Vec2::new(30.0, 22.0);
    ui.horizontal(|ui| {
        for w in WEEKDAYS {
            ui.add_sized(
                size,
                egui::Label::new(RichText::new(w).color(MUTED).size(11.5)),
            );
        }
    });
    let mut picked = None;
    for week in range::month_grid(view.0, view.1).chunks(7) {
        ui.horizontal(|ui| {
            for slot in week {
                let Some(d) = *slot else {
                    ui.add_space(size.x);
                    continue;
                };
                let start = range::day_start_ms(view.0, view.1, d);
                let ok = range::day_has_candle(bars, start);
                if cell(ui, size, start == cur, ok, &d.to_string()) {
                    picked = Some(start);
                }
            }
        });
    }
    picked
}

/// Year chips, month chips, then the day grid. Returns the picked day start.
fn popup_body(ui: &mut Ui, st: &mut RangeUi, cal: &Cal) -> Option<i64> {
    ui.set_width(POPUP_WIDTH);
    ui.spacing_mut().item_spacing = Vec2::new(3.0, 5.0);
    // New candles or another market can move the span under an open popup.
    st.view = range::clamp_month(cal.span, st.view);
    year_chips(ui, &mut st.view, cal.span, cal.bars);
    month_chips(ui, &mut st.view, cal.bars);
    day_grid(ui, st.view, cal.bars, cal.cur)
}

/// What the open calendar needs: the loaded candles, their first and last day,
/// and the day its button currently holds.
struct Cal<'a> {
    bars: &'a [Bar],
    span: (i64, i64),
    cur: i64,
}

fn open_flag() -> Id {
    Id::unique("kronos-range-calendar-open")
}

/// True while a calendar popup is open. Key handlers elsewhere (replay arrows,
/// Delete, undo) check it, so keys pressed over the calendar do not reach them.
pub fn calendar_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(open_flag()).unwrap_or(false))
}

/// Shows the calendar under `anchor` and closes it on Escape, a click outside, or a pick.
fn popup(ctx: &egui::Context, id: Id, st: &mut RangeUi, anchor: Rect, cal: &Cal) -> Option<i64> {
    let area = Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(anchor.left_bottom() + Vec2::new(0.0, 2.0))
        .show(ctx, |ui| {
            Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0, LINE))
                .inner_margin(8)
                .show(ui, |ui| popup_body(ui, st, cal))
                .inner
        });
    // Consumed, so Escape closes only the calendar and nothing behind it.
    let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    let outside = ctx.input(|i| i.pointer.any_pressed())
        && ctx
            .pointer_interact_pos()
            .is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p));
    if area.inner.is_some() || escape || outside {
        st.open = None;
    }
    area.inner
}

/// Opens the popup for `bound` on the month of `day`, or closes it when it is already open.
fn toggle(st: &mut RangeUi, bound: Bound, day: i64, span: Option<(i64, i64)>) {
    let Some(span) = span.filter(|_| st.open != Some(bound)) else {
        st.open = None;
        return;
    };
    let (y, m, _) = range::ymd(day);
    (st.open, st.view) = (Some(bound), range::clamp_month(span, (y, m)));
}

/// Draws the row. Returns the new selection when the user changed it this frame.
pub fn range_row(ui: &mut Ui, st: &mut RangeUi, bars: &[Bar], sel: &RangeSel) -> Option<RangeSel> {
    let days = resolved(bars, sel);
    let span = range::loaded_span(bars);
    let cal_id = ui.make_persistent_id("range_calendar");
    let mut picked = None;
    let mut anchor = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        hover(label(ui, "Range"), "Range");
        let chip = |ui: &mut Ui, on: bool, text: &str, tip: &str| {
            let r = ui.selectable_label(on, text);
            hover_or(r, &format!("Range > {text}"), tip).clicked()
        };
        picked =
            chip(ui, *sel == RangeSel::All, "All", "Every loaded candle").then_some(RangeSel::All);
        for (text, n, tip) in CHIPS {
            let want = RangeSel::Last { days: n };
            if chip(ui, *sel == want, text, tip) {
                picked = Some(want);
            }
        }
        ui.add_space(12.0);
        for (bound, day) in [
            (Bound::From, days.map(|d| d.0)),
            (Bound::To, days.map(|d| d.1)),
        ] {
            let resp = hover(date_button(ui, bound, day), bound_name(bound));
            if let (true, Some(day)) = (resp.clicked(), day) {
                toggle(st, bound, day, span);
            }
            if st.open == Some(bound) {
                anchor = Some((bound, resp.rect));
            }
        }
        ui.add_space(12.0);
        label(ui, &summary(bars, picked.as_ref().unwrap_or(sel)));
    });
    if picked.is_some() {
        st.open = None;
    } else if let (Some((bound, rect)), Some((from, to)), Some(span)) = (anchor, days, span) {
        let cur = if bound == Bound::From { from } else { to };
        let cal = Cal { bars, span, cur };
        picked = popup(ui.ctx(), cal_id, st, rect, &cal).map(|day| {
            let (a, b) = range::cross_bounds(bound, day, from, to);
            RangeSel::custom(a, b)
        });
    } else {
        // No candles or nothing to anchor to: close it, so it cannot come back by itself.
        st.open = None;
    }
    let open = st.open.is_some();
    ui.ctx().data_mut(|d| d.insert_temp(open_flag(), open));
    picked.filter(|p| p != sel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton, Pos2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    const JUN1: i64 = 1_780_272_000_000;

    struct State {
        ui: RangeUi,
        sel: RangeSel,
        bars: Vec<Bar>,
        changes: Vec<RangeSel>,
    }

    fn day(y: i64, m: u32, d: u32) -> i64 {
        range::day_start_ms(y, m, d)
    }

    fn harness_with(n: usize, sel: RangeSel) -> Harness<'static, State> {
        harness_bars(spaced(n, 3_600_000), sel)
    }

    /// `n` candles from 2026-06-01 (a Monday), `step_ms` apart.
    fn spaced(n: usize, step_ms: i64) -> Vec<Bar> {
        (0..n)
            .map(|i| Bar::ohlcv(JUN1 + i as i64 * step_ms, 1.0, 2.0, 0.5, 1.5, 1.0))
            .collect()
    }

    fn harness_bars(bars: Vec<Bar>, sel: RangeSel) -> Harness<'static, State> {
        let state = State {
            ui: RangeUi::default(),
            sel,
            bars,
            changes: Vec::new(),
        };
        let mut h = Harness::builder()
            .with_size(Vec2::new(900.0, 420.0))
            .with_context_setup(crate::theme::install)
            .build_ui_state(
                |ui, s: &mut State| {
                    if let Some(n) = range_row(ui, &mut s.ui, &s.bars, &s.sel) {
                        s.sel = n;
                        s.changes.push(n);
                    }
                },
                state,
            );
        h.run_steps(3);
        h
    }

    fn harness(n: usize) -> Harness<'static, State> {
        harness_with(n, RangeSel::All)
    }

    /// 720 hourly candles with From 2026-06-10 and To 2026-06-20 chosen.
    fn mid_june() -> Harness<'static, State> {
        harness_with(720, RangeSel::custom(day(2026, 6, 10), day(2026, 6, 20)))
    }

    fn open(h: &mut Harness<'static, State>, which: &str) {
        h.get_by_label(which).click();
        h.run_steps(3);
    }

    fn pick(h: &mut Harness<'static, State>, text: &str) {
        h.get_by_label(text).click();
        h.run_steps(3);
    }

    fn popup_is_open(h: &Harness<'static, State>) -> bool {
        h.query_by_label("Mo").is_some()
    }

    #[test]
    fn row_starts_on_all_and_shows_the_resolved_days() {
        let h = harness(720);
        assert!(h.state().changes.is_empty());
        assert_eq!(
            resolved(&h.state().bars, &RangeSel::All),
            Some((day(2026, 6, 1), day(2026, 6, 30)))
        );
        assert_eq!(
            range::format_ymd(day(2026, 6, 1)),
            "2026-06-01",
            "button text uses this format"
        );
        h.get_by_label("720 of 720 candles, 2026-06-01 to 2026-06-30");
    }

    #[test]
    fn the_row_has_two_buttons_and_no_text_box() {
        let h = harness(720);
        assert_eq!(h.query_all_by_role(Role::TextInput).count(), 0);
        h.get_by_role_and_label(Role::Button, "From");
        h.get_by_role_and_label(Role::Button, "To");
        assert!(!popup_is_open(&h));
    }

    #[test]
    fn the_button_caption_holds_the_day_in_ymd() {
        let job = caption(Bound::From, Some(day(2026, 6, 1)));
        assert_eq!(job.text, "From 2026-06-01");
        assert_eq!(caption(Bound::To, None).text, "To -");
    }

    #[test]
    fn clicking_from_opens_the_popup_on_the_month_of_the_current_from() {
        let mut h = harness_with(2_000, RangeSel::custom(day(2026, 7, 4), day(2026, 8, 1)));
        open(&mut h, "From");
        assert!(popup_is_open(&h));
        assert_eq!(h.state().ui.open, Some(Bound::From));
        assert_eq!(h.state().ui.view, (2026, 7));
        // July has a 31st, June does not.
        h.get_by_label("31");
        assert!(h.state().changes.is_empty());
    }

    #[test]
    fn clicking_a_day_sets_from_and_keeps_the_old_to() {
        let mut h = mid_june();
        open(&mut h, "From");
        pick(&mut h, "12");
        let want = RangeSel::custom(day(2026, 6, 12), day(2026, 6, 20));
        assert_eq!(h.state().changes, vec![want]);
        assert!(!popup_is_open(&h));
        h.get_by_label("216 of 720 candles, 2026-06-12 to 2026-06-20");
    }

    #[test]
    fn a_to_before_from_moves_from_to_the_same_day() {
        let mut h = mid_june();
        open(&mut h, "To");
        pick(&mut h, "5");
        let want = RangeSel::custom(day(2026, 6, 5), day(2026, 6, 5));
        assert_eq!(h.state().changes, vec![want]);
    }

    #[test]
    fn a_from_after_to_moves_to_to_the_same_day() {
        let mut h = mid_june();
        open(&mut h, "From");
        pick(&mut h, "25");
        let want = RangeSel::custom(day(2026, 6, 25), day(2026, 6, 25));
        assert_eq!(h.state().changes, vec![want]);
    }

    #[test]
    fn year_and_month_chips_change_the_view_not_the_range() {
        // 9,600 hourly candles run from 2026-06-01 into July 2027.
        let mut h = harness_with(9_600, RangeSel::All);
        open(&mut h, "From");
        assert_eq!(h.state().ui.view, (2026, 6));
        pick(&mut h, "2027");
        assert_eq!(h.state().ui.view, (2027, 6));
        pick(&mut h, "Mar");
        assert_eq!(h.state().ui.view, (2027, 3));
        assert!(h.state().changes.is_empty());
        assert!(popup_is_open(&h));
        // Back in 2026 only June onward has candles: January does nothing.
        pick(&mut h, "2026");
        assert_eq!(h.state().ui.view, (2026, 6));
        pick(&mut h, "Jan");
        assert_eq!(h.state().ui.view, (2026, 6));
        pick(&mut h, "Aug");
        assert_eq!(h.state().ui.view, (2026, 8));
        assert!(h.state().changes.is_empty());
    }

    #[test]
    fn a_day_without_candles_does_nothing_and_the_popup_stays() {
        // 100 candles end on 2026-06-05.
        let mut h = harness(100);
        open(&mut h, "From");
        pick(&mut h, "20");
        assert!(h.state().changes.is_empty());
        assert!(popup_is_open(&h));
        pick(&mut h, "3");
        assert_eq!(
            h.state().changes,
            vec![RangeSel::custom(day(2026, 6, 3), day(2026, 6, 5))]
        );
        assert!(!popup_is_open(&h));
    }

    #[test]
    fn escape_and_a_second_click_close_the_popup() {
        let mut h = mid_june();
        open(&mut h, "From");
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(!popup_is_open(&h));
        open(&mut h, "From");
        assert!(popup_is_open(&h));
        open(&mut h, "From");
        assert!(!popup_is_open(&h));
        assert!(h.state().changes.is_empty());
    }

    #[test]
    fn opening_the_other_button_swaps_the_popup() {
        let mut h = mid_june();
        open(&mut h, "From");
        open(&mut h, "To");
        assert_eq!(h.state().ui.open, Some(Bound::To));
        assert!(popup_is_open(&h));
    }

    #[test]
    fn a_press_outside_the_popup_closes_it() {
        let mut h = mid_june();
        open(&mut h, "From");
        let pos = Pos2::new(700.0, 380.0);
        h.event(Event::PointerMoved(pos));
        h.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(3);
        assert!(!popup_is_open(&h));
        assert!(h.state().changes.is_empty());
    }

    #[test]
    fn clicking_3m_selects_the_last_91_days() {
        let mut h = harness(720);
        h.get_by_label("3M").click();
        h.run_steps(3);
        assert_eq!(h.state().changes, vec![RangeSel::Last { days: 91 }]);
        assert_eq!(h.state().sel, RangeSel::Last { days: 91 });
    }

    #[test]
    fn chips_set_the_right_day_counts() {
        for (text, days) in [("1Y", 365), ("6M", 182), ("1M", 30)] {
            let mut h = harness(720);
            h.get_by_label(text).click();
            h.run_steps(3);
            assert_eq!(h.state().changes, vec![RangeSel::Last { days }]);
        }
        let mut h = mid_june();
        h.get_by_label("All").click();
        h.run_steps(3);
        assert_eq!(h.state().changes, vec![RangeSel::All]);
    }

    #[test]
    fn a_chip_closes_the_popup() {
        let mut h = mid_june();
        open(&mut h, "From");
        pick(&mut h, "1M");
        assert!(!popup_is_open(&h));
        assert_eq!(h.state().changes, vec![RangeSel::Last { days: 30 }]);
    }

    #[test]
    fn a_chip_refreshes_the_summary() {
        let mut h = harness(720);
        h.get_by_label("1M").click();
        h.run_steps(4);
        // 30 days back from the last candle (2026-06-30 23:00) still includes the first one.
        h.get_by_label("720 of 720 candles, 2026-06-01 to 2026-06-30");
        let mut h = harness(720);
        h.get_by_label("1M").click();
        h.state_mut().bars.truncate(100);
        h.run_steps(4);
        h.get_by_label("100 of 100 candles, 2026-06-01 to 2026-06-05");
    }

    #[test]
    fn the_row_stays_visible_when_the_range_is_empty() {
        let mut h = harness(720);
        h.state_mut().sel = RangeSel::custom(day(2027, 1, 1), day(2027, 1, 5));
        h.run_steps(3);
        h.get_by_label("Range");
        h.get_by_label("All");
        h.get_by_label("0 of 720 candles");
        h.get_by_label("All").click();
        h.run_steps(3);
        assert_eq!(h.state().changes, vec![RangeSel::All]);
    }

    #[test]
    fn thousands_separators() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_080), "1,080");
        assert_eq!(thousands(4_999), "4,999");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    const WEEK_MS: i64 = 7 * 86_400_000;

    /// Weekly candles open on Mondays only. A Wednesday must be dim: picking it
    /// would give a backtest with no candles.
    #[test]
    fn on_weekly_candles_only_the_days_with_a_candle_can_be_picked() {
        let mut h = harness_bars(spaced(8, WEEK_MS), RangeSel::All);
        open(&mut h, "From");
        pick(&mut h, "3");
        assert!(
            h.state().changes.is_empty(),
            "Wed 3 June holds no weekly candle"
        );
        assert!(popup_is_open(&h));
        pick(&mut h, "8");
        let want = RangeSel::custom(day(2026, 6, 8), day(2026, 7, 20));
        assert_eq!(h.state().changes, vec![want]);
        assert!(!range::range_indices(&h.state().bars, &want).is_empty());
    }

    /// A custom range that lies outside the loaded candles must still open the
    /// calendar on a month that has candles, or every cell would be dim.
    #[test]
    fn the_popup_opens_inside_the_loaded_months() {
        let far = RangeSel::custom(day(2027, 1, 1), day(2027, 1, 5));
        let mut h = harness_with(720, far);
        open(&mut h, "From");
        assert!(popup_is_open(&h));
        pick(&mut h, "10");
        assert_eq!(
            h.state().changes.len(),
            1,
            "June 2026 is shown, so day 10 can be picked"
        );
        let RangeSel::Custom { from_ms, .. } = h.state().changes[0] else {
            panic!("expected a custom range");
        };
        assert_eq!(from_ms, day(2026, 6, 10));
    }

    /// A market switch empties the candles for a moment. The popup must close
    /// for good, not come back by itself when candles return.
    #[test]
    fn the_popup_closes_when_the_candles_go_away() {
        let mut h = mid_june();
        open(&mut h, "From");
        assert!(popup_is_open(&h));
        let kept = std::mem::take(&mut h.state_mut().bars);
        h.run_steps(3);
        h.state_mut().bars = kept;
        h.run_steps(3);
        assert!(!popup_is_open(&h));
    }

    /// Other key handlers (replay arrows, Delete, undo) ask this flag so they stay
    /// quiet while the calendar is up.
    #[test]
    fn the_open_flag_follows_the_popup() {
        let mut h = mid_june();
        assert!(!calendar_open(&h.ctx));
        open(&mut h, "To");
        assert!(calendar_open(&h.ctx));
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(!calendar_open(&h.ctx));
    }
}
