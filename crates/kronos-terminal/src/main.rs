// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! KRONOS terminal: a GPU-rendered perps chart with a node-graph strategy engine.

mod app;
mod builder;
mod builtin;
mod chart;
mod chart_flow;
mod chart_footprint;
mod chart_gex;
mod chart_labels;
mod data;
mod export;
mod flow;
mod flow_footprint;
mod flow_history;
mod flow_store;
mod fmt;
mod graph_edit;
mod graph_view;
mod guide;
mod guide_text;
mod help;
mod icons;
mod live;
mod mc_key;
mod nodes;
mod options_chart;
mod options_link;
mod options_source;
mod options_view;
mod panels;
mod range;
mod range_bt;
mod range_row;
mod results;
mod results_mc;
mod share;
mod snapshot;
mod theme;
mod trade_link;
mod trade_view;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("KRONOS")
            .with_inner_size([1440.0, 860.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "KRONOS",
        options,
        Box::new(|cc| Ok(Box::new(app::Terminal::new(cc)))),
    )
}
