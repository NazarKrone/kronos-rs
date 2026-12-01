// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Developer aid: `KRONOS_SNAPSHOT=out.ppm` saves one frame after data loads and
//! exits. `KRONOS_VIEW=graph|results` picks the view, `KRONOS_REPLAY=1` opens replay,
//! `KRONOS_TAB`, `KRONOS_SIDE=presets`, `KRONOS_PRESET=<index>` and `KRONOS_INTERVAL` set the builder tab,
//! sidebar, strategy and candles.

use std::io::Write;
use std::sync::Arc;

use eframe::egui::{self, ColorImage, ScreenshotCallback, ViewportCommand};

use crate::app::{Feed, Terminal, View};

pub struct Snapshot {
    path: String,
    ready_at: Option<f64>,
    sent: bool,
}

impl Snapshot {
    pub fn from_env() -> Option<Self> {
        std::env::var("KRONOS_SNAPSHOT").ok().map(|path| Self {
            path,
            ready_at: None,
            sent: false,
        })
    }

    pub fn configure(t: &mut Terminal) {
        t.view = match std::env::var("KRONOS_VIEW").as_deref() {
            Ok("graph") => View::Graph,
            Ok("results") => View::Results,
            _ => View::Chart,
        };
        use crate::results::Tab;
        t.builder.tab = match std::env::var("KRONOS_TAB").as_deref() {
            Ok("equity") => Tab::Equity,
            Ok("drawdown") => Tab::Drawdown,
            Ok("pnl") => Tab::PnlDist,
            Ok("monthly") => Tab::Monthly,
            Ok("trades") => Tab::Trades,
            Ok("mc") => Tab::MonteCarlo,
            Ok("robust") => Tab::Robust,
            _ => Tab::Results,
        };
        if std::env::var("KRONOS_SIDE").as_deref() == Ok("presets") {
            t.builder.side = crate::builder::Side::Presets;
        }
        if std::env::var("KRONOS_SHARE").is_ok() {
            t.builder.share_open = true;
        }
        // KRONOS_PRESET=<index> opens that strategy on its own market.
        if let Some(k) = std::env::var("KRONOS_PRESET")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            && let Some(p) = t.presets.get(k)
        {
            t.active = k;
            t.coin = p.coin.clone();
            t.interval = p.interval.clone();
        }
        if let Ok(i) = std::env::var("KRONOS_INTERVAL") {
            t.interval = i;
        }
    }

    pub fn tick(&mut self, t: &mut Terminal, ctx: &egui::Context) {
        if self.sent || !matches!(t.feed, Feed::Ready) {
            ctx.request_repaint();
            return;
        }
        let now = ctx.input(|i| i.time);
        let ready = *self.ready_at.get_or_insert(now);
        if std::env::var("KRONOS_REPLAY").is_ok() && t.replay.is_none() {
            let n = t.bars().len();
            t.replay = Some(n * 3 / 5);
        }
        if now - ready < 1.5 {
            ctx.request_repaint();
            return;
        }
        self.sent = true;
        // KRONOS_PROMPT_OUT=<file> also saves the AI prompt for the strategy on screen.
        if let Ok(out) = std::env::var("KRONOS_PROMPT_OUT")
            && let Err(e) = std::fs::write(&out, crate::builder::prompt_text(t))
        {
            eprintln!("prompt not saved: {e}");
        }
        let path = self.path.clone();
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(ScreenshotCallback::new(
            move |img: Arc<ColorImage>| {
                if let Err(e) = write_ppm(&path, &img) {
                    eprintln!("snapshot failed: {e}");
                }
                std::process::exit(0);
            },
        )));
        ctx.request_repaint();
    }
}

fn write_ppm(path: &str, img: &ColorImage) -> std::io::Result<()> {
    let [w, h] = img.size;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(f, "P6\n{w} {h}\n255\n")?;
    for px in &img.pixels {
        f.write_all(&[px.r(), px.g(), px.b()])?;
    }
    f.flush()
}
