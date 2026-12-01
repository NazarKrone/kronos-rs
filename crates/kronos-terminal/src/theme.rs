// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Colors, fonts and widget style. Palette sampled from a dark exchange terminal:
//! charcoal-navy ground, one gold action color, green/red only for direction.

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x0E, 0x11, 0x16);
pub const PANEL: Color32 = Color32::from_rgb(0x12, 0x16, 0x1D);
pub const RAISED: Color32 = Color32::from_rgb(0x19, 0x1E, 0x27);
pub const LINE: Color32 = Color32::from_rgb(0x23, 0x29, 0x33);
pub const GRID: Color32 = Color32::from_rgb(0x18, 0x1C, 0x23);
pub const TEXT: Color32 = Color32::from_rgb(0xD6, 0xDB, 0xE3);
pub const MUTED: Color32 = Color32::from_rgb(0x7C, 0x85, 0x94);
pub const DIM: Color32 = Color32::from_rgb(0x4D, 0x55, 0x63);
pub const GOLD: Color32 = Color32::from_rgb(0xE8, 0xB3, 0x41);
pub const ON_GOLD: Color32 = Color32::from_rgb(0x1A, 0x14, 0x05);
pub const GREEN: Color32 = Color32::from_rgb(0x2D, 0xBE, 0x8C);
pub const RED: Color32 = Color32::from_rgb(0xEF, 0x5C, 0x6A);
pub const SIGNAL: Color32 = Color32::from_rgb(0x63, 0xB4, 0xC9);
pub const BAND: Color32 = Color32::from_rgb(0x9A, 0xA2, 0xB0);
pub const FIB: Color32 = Color32::from_rgb(0x3E, 0x9C, 0x74);

pub fn gold_dim() -> Color32 {
    Color32::from_rgba_unmultiplied(0xE8, 0xB3, 0x41, 28)
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let add = |f: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        f.font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add(
        &mut fonts,
        "plex-sans",
        include_bytes!("../assets/IBMPlexSans-Regular.ttf"),
    );
    add(
        &mut fonts,
        "plex-sans-medium",
        include_bytes!("../assets/IBMPlexSans-Medium.ttf"),
    );
    add(
        &mut fonts,
        "plex-mono",
        include_bytes!("../assets/IBMPlexMono-Regular.ttf"),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "plex-sans".to_owned());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "plex-mono".to_owned());
    fonts.families.insert(
        FontFamily::Name("medium".into()),
        vec!["plex-sans-medium".to_owned(), "plex-sans".to_owned()],
    );
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = RAISED;
        v.extreme_bg_color = BG;
        v.faint_bg_color = RAISED;
        v.override_text_color = Some(TEXT);
        v.window_stroke = Stroke::new(1.0, LINE);
        v.selection.bg_fill = gold_dim();
        v.selection.stroke = Stroke::new(1.0, GOLD);
        let r = CornerRadius::same(4);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = r;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x20, 0x26, 0x31);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, DIM);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(0x26, 0x2D, 0x3A);
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(9.0, 3.0);
    });
}
