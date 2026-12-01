// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Terminal state and the data / evaluation lifecycle. Drawing lives in `panels`.

use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui;
use kronos_backtest::{
    Config, Report,
    montecarlo::{self, McConfig, McResult},
    stats::Stats,
};
use kronos_core::{
    Compiled, Evaluation, OrderIntent, Preset, Side, Tif,
    exchange::{Executor, PaperExecutor},
};

use crate::chart::{ChartState, ManualMark, Overlays};
use crate::data::{self, Snapshot};
use crate::flow::FlowStatus;
use crate::graph_view::GraphView;
use crate::live::LiveFeed;
use crate::mc_key::{McKey, trades_fingerprint};
use crate::range::RangeSel;
use crate::range_bt::Robust;
use crate::range_row::RangeUi;

const POLL_SECS: f64 = 30.0;
/// With the WebSocket up, REST only re-syncs candles and funding / OI.
const POLL_SECS_LIVE: f64 = 120.0;

/// Live tape state from the WebSocket feed.
#[derive(Default)]
pub struct Tape {
    pub connected: bool,
    pub last_px: Option<f64>,
    pub bid: Option<f64>,
    pub ask: Option<f64>,
    /// Exchange trade time to our receive time, last 300 trades (ms).
    pub lags: std::collections::VecDeque<i64>,
    /// Candle close (exchange time) to signal evaluated, last close (ms).
    pub close_to_signal_ms: Option<i64>,
    /// Time spent re-evaluating graph, backtest and stats on the last close (ms).
    pub eval_ms: Option<f64>,
    pub ticks: u64,
    /// Recorded order flow for the coin on screen.
    pub flow: FlowStatus,
}

impl Tape {
    pub fn median_lag(&self) -> Option<i64> {
        let mut v: Vec<i64> = self.lags.iter().copied().collect();
        v.sort_unstable();
        v.get(v.len() / 2).copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Manual,
    Auto,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Chart,
    Graph,
    Results,
    Options,
    /// The Guide page: how every screen works, for a reader who never traded.
    Guide,
}

/// Where a preset wants the chart to be.
#[derive(Debug, PartialEq)]
enum MarketPlan {
    Stay,
    Switch { coin: String, interval: String },
    UnknownInterval,
}

fn plan_market(coin: &str, interval: &str, cur_coin: &str, cur_interval: &str) -> MarketPlan {
    let coin = data::coin_name(coin, false);
    if data::interval_ms(interval).is_none() {
        return MarketPlan::UnknownInterval;
    }
    if coin.is_empty() || (coin == cur_coin && interval == cur_interval) {
        return MarketPlan::Stay;
    }
    MarketPlan::Switch {
        coin,
        interval: interval.to_string(),
    }
}

pub enum Feed {
    Loading,
    Ready,
    Failed(String),
}

pub struct Terminal {
    pub coin: String,
    pub coin_edit: String,
    pub interval: String,
    pub snap: Option<Snapshot>,
    pub feed: Feed,
    rx: Option<Receiver<Result<Snapshot, String>>>,
    last_poll: f64,
    pub presets: Vec<Preset>,
    pub active: usize,
    pub preset_error: Option<String>,
    pub compiled: Option<Compiled>,
    pub eval: Option<Evaluation>,
    pub overlays: Option<Overlays>,
    pub report: Option<Report>,
    pub stats: Option<Stats>,
    pub robust: Option<Robust>,
    /// Which candles the backtest runs on. Kept across market and strategy changes.
    pub range: RangeSel,
    /// State of the Range row in the results panel.
    pub range_ui: RangeUi,
    /// Index in the full bars of the first backtested candle.
    pub bt_from: usize,
    /// How many candles the current report was run on.
    bt_len: usize,
    /// Why the range has no backtest, when it is empty.
    pub range_error: Option<String>,
    pub mc_cfg: McConfig,
    pub mc: Option<McResult>,
    mc_key: Option<McKey>,
    /// Result line of the last CSV export.
    pub export_note: Option<String>,
    pub cfg: Config,
    pub mode: Mode,
    pub alerts: bool,
    pub view: View,
    pub replay: Option<usize>,
    pub chart: ChartState,
    pub graph: GraphView,
    pub builder: crate::builder::BuilderState,
    pub manual: Vec<ManualMark>,
    /// Open time of the candle whose banner was dismissed.
    pub skipped_t: Option<i64>,
    /// (coin, interval, candle open time) already auto-traded.
    auto_done: std::collections::HashSet<(String, String, i64)>,
    pub settings_open: bool,
    pub log: Vec<String>,
    snapshot: Option<crate::snapshot::Snapshot>,
    live: Option<LiveFeed>,
    pub tape: Tape,
    pub flow: FlowLink,
    /// Where the candles' buy and sell split comes from, and the Binance history.
    pub history: crate::flow_history::FlowHistory,
    /// Option data of the Options page. Idle until that page is opened.
    pub options: crate::options_link::OptionsLink,
    /// The tip bar shows a short explanation at the top of every screen.
    pub tips: bool,
}

#[path = "app_flow.rs"]
mod flow_link;
pub use flow_link::FlowLink;
#[cfg(test)]
pub(crate) use flow_link::recomputes;

impl Terminal {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::theme::install(&cc.egui_ctx);
        let (mut presets, coin, interval, mut log) = first_market();
        for (name, res) in load_preset_dir("presets") {
            match res {
                Ok(p) => presets = with_saved(presets, p),
                Err(e) => log.push(format!("skipped preset {name}: {e}")),
            }
        }
        let flow = FlowLink::open(&coin, data::cache_dir().as_deref(), &mut log);
        let options = crate::options_link::OptionsLink::live();
        let history = crate::flow_history::FlowHistory::live();
        let mut t = Self::assemble(coin, interval, presets, log, (flow, history), options);
        t.snapshot = crate::snapshot::Snapshot::from_env();
        if t.snapshot.is_some() {
            crate::snapshot::Snapshot::configure(&mut t);
        }
        t.reload(&cc.egui_ctx);
        t
    }

    /// A terminal on the built-in strategies with no data, no feed, no files,
    /// the given option link and a history link whose fetches never run. For
    /// headless tests: nothing reaches the network.
    #[cfg(test)]
    pub(crate) fn for_test(options: crate::options_link::OptionsLink) -> Self {
        let (presets, coin, interval, mut log) = first_market();
        let flow = FlowLink::open(&coin, None, &mut log);
        let history = crate::flow_history::tests::quiet_history();
        Self::assemble(coin, interval, presets, log, (flow, history), options)
    }

    /// The state before any data has loaded.
    fn assemble(
        coin: String,
        interval: String,
        presets: Vec<Preset>,
        log: Vec<String>,
        (flow, history): (FlowLink, crate::flow_history::FlowHistory),
        options: crate::options_link::OptionsLink,
    ) -> Self {
        Self {
            coin,
            coin_edit: String::new(),
            interval,
            snap: None,
            feed: Feed::Loading,
            rx: None,
            last_poll: 0.0,
            presets,
            active: 0,
            preset_error: None,
            compiled: None,
            eval: None,
            overlays: None,
            report: None,
            stats: None,
            robust: None,
            range: RangeSel::All,
            range_ui: RangeUi::default(),
            bt_from: 0,
            bt_len: 0,
            range_error: None,
            mc_cfg: McConfig::default(),
            mc: None,
            mc_key: None,
            export_note: None,
            cfg: Config::default(),
            mode: Mode::Manual,
            alerts: true,
            view: View::Chart,
            replay: None,
            chart: ChartState::default(),
            graph: GraphView::default(),
            builder: Default::default(),
            manual: Vec::new(),
            skipped_t: None,
            auto_done: Default::default(),
            settings_open: false,
            log,
            snapshot: None,
            live: None,
            tape: Tape::default(),
            flow,
            history,
            options,
            tips: true,
        }
    }

    pub fn preset(&self) -> &Preset {
        &self.presets[self.active]
    }

    pub fn bars(&self) -> &[kronos_core::Bar] {
        self.snap.as_ref().map_or(&[], |s| s.bars.as_slice())
    }

    /// Exactly the candles the current report was run on; all candles when there is no report.
    pub fn bt_bars(&self) -> &[kronos_core::Bar] {
        let all = self.bars();
        if self.report.is_none() {
            return all;
        }
        crate::range::window(all, self.bt_from, self.bt_len)
    }

    /// Exclusive end index of what is visible (replay hides the future).
    pub fn end(&self) -> usize {
        let n = self.bars().len();
        self.replay.map_or(n, |c| (c + 1).min(n))
    }

    pub fn reload(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        self.feed = Feed::Loading;
        self.rx = Some(data::spawn_load(
            self.coin.clone(),
            self.interval.clone(),
            move || ctx.request_repaint(),
        ));
    }

    /// Routine refresh: extends the history in memory when possible, else a full load.
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(prior) = data::prior_history(self.snap.as_ref()) else {
            return self.reload(ctx);
        };
        let ctx = ctx.clone();
        self.feed = Feed::Loading;
        self.rx = Some(data::spawn_poll(
            self.coin.clone(),
            self.interval.clone(),
            prior,
            move || ctx.request_repaint(),
        ));
    }

    pub fn set_market(
        &mut self,
        ctx: &egui::Context,
        coin: Option<String>,
        interval: Option<String>,
    ) {
        self.switch_market(ctx, coin.map(|c| data::coin_name(&c, true)), interval);
    }

    /// Moves to a market. The coin is taken as given (already normalised).
    fn switch_market(
        &mut self,
        ctx: &egui::Context,
        coin: Option<String>,
        interval: Option<String>,
    ) {
        if let Some(c) = coin {
            self.coin = c;
        }
        if let Some(i) = interval {
            self.interval = i;
        }
        self.chart.offset = 0;
        self.replay = None;
        self.manual.clear();
        self.snap = None;
        self.live = None;
        self.tape = Tape::default();
        self.flow_market_changed();
        self.reload(ctx);
    }

    /// Makes preset `k` the active one and moves the chart to the market it was
    /// built for, so a 4h strategy is not judged on 1m candles.
    pub fn select_preset(&mut self, ctx: &egui::Context, k: usize) {
        let Some(p) = self.presets.get(k) else {
            return;
        };
        let name = p.name.clone();
        let interval = p.interval.clone();
        let plan = plan_market(&p.coin, &interval, &self.coin, &self.interval);
        self.active = k;
        match plan {
            MarketPlan::Switch { coin, interval } => {
                self.switch_market(ctx, Some(coin), Some(interval));
            }
            MarketPlan::UnknownInterval => self.log.push(format!(
                "{name} wants {interval} candles, which this app cannot load; staying on {}",
                self.interval
            )),
            MarketPlan::Stay => {}
        }
        self.recompute();
    }

    /// Adds a strategy that came in from a share (renamed if the name is taken),
    /// selects it and returns the name it got.
    pub fn import_preset(&mut self, ctx: &egui::Context, p: Preset) -> String {
        let name = self.add_preset(ctx, p);
        self.log.push(format!("imported strategy {name}"));
        name
    }

    /// Starts an empty strategy on the market on screen, opens it in the
    /// builder with the node list at hand and returns the name it got.
    pub fn new_preset(&mut self, ctx: &egui::Context) -> String {
        let blank = Preset::blank(NEW_STRATEGY_NAME, &self.coin, &self.interval);
        let name = self.add_preset(ctx, blank);
        self.view = View::Graph;
        self.builder.side = crate::builder::Side::Nodes;
        self.builder.dirty = true;
        self.log.push(format!(
            "new strategy {name}: wire a true or false card into All met? to make it run"
        ));
        name
    }

    /// True while the active strategy has no condition wired: unfinished, not broken.
    pub fn needs_condition(&self) -> bool {
        self.preset_error.as_deref() == Some(NO_CONDITION_HINT)
    }

    /// Adds `p` under a free name, selects it and returns that name.
    fn add_preset(&mut self, ctx: &egui::Context, mut p: Preset) -> String {
        p.name = free_name(&p.name, self.presets.iter().map(|q| q.name.as_str()));
        let name = p.name.clone();
        self.presets.push(p);
        self.select_preset(ctx, self.presets.len() - 1);
        name
    }

    /// Recompiles the active preset and re-runs evaluation and the backtest.
    /// Half-wired cards are left out so every complete card keeps a live value;
    /// if a condition is among them, nothing fires and the backtest is skipped.
    pub fn recompute(&mut self) {
        #[cfg(test)]
        flow_link::recomputes::add();
        let preset = self.presets[self.active].clone();
        let bars = self.snap.as_ref().map_or(Vec::new(), |s| s.bars.clone());
        if let Some(ctx) = self.snap.as_ref().and_then(|s| s.ctx.as_ref()) {
            self.cfg.sz_decimals = ctx.sz_decimals;
        }
        self.overlays = Some(Overlays::new(&bars));
        self.report = None;
        self.stats = None;
        self.robust = None;
        self.range_error = None;
        (self.bt_from, self.bt_len) = (0, 0);
        let (run, cut) = crate::graph_edit::runnable(&preset);
        let full = if cut.is_empty() {
            run.check()
        } else {
            Err(kronos_core::CoreError::BadPreset(format!(
                "wire every input of: {}",
                cut.join(", ")
            )))
        };
        match full {
            Ok(compiled) => {
                self.preset_error = None;
                // Every candle is evaluated, so an EMA 200 is warm when the range starts.
                let ev = run.evaluate(&compiled, &bars);
                let bar_ms = data::interval_ms(&self.interval).unwrap_or(60_000);
                match crate::range_bt::backtest_range(
                    &run,
                    &ev,
                    &bars,
                    &self.range,
                    &self.cfg,
                    bar_ms,
                ) {
                    Ok(x) => {
                        self.stats = Some(x.stats);
                        self.robust = Some(x.robust);
                        self.report = Some(x.report);
                        (self.bt_from, self.bt_len) = (x.from, x.len);
                    }
                    Err(why) => self.range_error = Some(why),
                }
                self.eval = Some(ev);
                self.compiled = Some(compiled);
            }
            Err(e) => {
                // A strategy with no condition yet is not broken, only unfinished.
                let unfinished = cut.is_empty() && run.conditions.is_empty();
                self.preset_error = Some(if unfinished {
                    NO_CONDITION_HINT.to_string()
                } else {
                    e.to_string()
                });
                // Still show live values for every card that is fully wired.
                self.eval = run.graph.compile().ok().map(|c| Evaluation {
                    outputs: c.run(&bars),
                    met: vec![0; bars.len()],
                    signal: vec![false; bars.len()],
                    atr: kronos_core::indicators::atr(&bars, preset.exit.atr_len),
                });
                self.compiled = None;
            }
        }
    }

    /// Runs the Monte Carlo again only when the trades or its settings changed.
    pub fn ensure_mc(&mut self) {
        let Some(r) = self.report.as_ref() else {
            self.mc = None;
            self.mc_key = None;
            return;
        };
        let key = McKey {
            trades: r.trades.len(),
            net_pnl: r.metrics.net_pnl.to_bits(),
            start_equity: self.cfg.start_equity.to_bits(),
            cfg: self.mc_cfg.clone(),
            fingerprint: trades_fingerprint(&r.trades),
            bt_from: self.bt_from,
            coin: self.coin.clone(),
            interval: self.interval.clone(),
        };
        if self.mc_key.as_ref() == Some(&key) {
            return;
        }
        let rets = montecarlo::trade_returns(r, self.cfg.start_equity);
        self.mc = montecarlo::simulate(&rets, &self.mc_cfg);
        self.mc_key = Some(key);
    }

    /// Writes the trades and equity curve as CSV files into ./exports.
    pub fn export_csv(&mut self) {
        let Some(r) = self.report.as_ref() else {
            self.export_note = Some("Nothing to export yet".into());
            return;
        };
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let res = crate::export::write(
            std::path::Path::new("exports"),
            &self.coin,
            &self.interval,
            &self.presets[self.active].name,
            now_ms,
            r,
            self.bt_bars(),
        );
        let note = match res {
            Ok([a, b]) => format!("Saved {} and {}", a.display(), b.display()),
            Err(e) => format!("Export failed: {e}"),
        };
        self.log.push(note.clone());
        self.export_note = Some(note);
    }

    /// Writes the active preset to presets/<name>.json. Refuses half-wired presets.
    pub fn save_preset(&mut self) {
        let p = self.preset().clone();
        if let Err(e) = p.check() {
            self.log.push(format!("not saved: {e}"));
            return;
        }
        let file: String = p
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let path = format!("presets/{file}.json");
        let res =
            std::fs::create_dir_all("presets").and_then(|_| std::fs::write(&path, p.to_json()));
        match res {
            Ok(()) => {
                self.builder.dirty = false;
                self.log.push(format!("saved {path}"));
            }
            Err(e) => self.log.push(format!("save failed: {e}")),
        }
    }

    /// Re-reads presets/ and adds or replaces presets by name.
    pub fn reload_presets(&mut self) {
        let mut added = 0;
        for (name, res) in load_preset_dir("presets") {
            match res {
                Ok(p) => {
                    self.presets = with_saved(std::mem::take(&mut self.presets), p);
                    added += 1;
                }
                Err(e) => self.log.push(format!("skipped preset {name}: {e}")),
            }
        }
        self.log
            .push(format!("loaded {added} preset(s) from presets/"));
        self.recompute();
    }

    /// Called every frame before drawing.
    pub fn tick(&mut self, ctx: &egui::Context) {
        let polled = self.rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(res)) => {
                self.rx = None;
                match res {
                    Ok(snap) => {
                        if let Some(w) = &snap.warning {
                            self.log.push(w.clone());
                        }
                        self.snap = Some(snap);
                        self.flow_apply();
                        self.feed = Feed::Ready;
                        self.recompute();
                        self.auto_trade();
                        self.ensure_live(ctx);
                    }
                    Err(e) => self.feed = Feed::Failed(e),
                }
            }
            // The worker died without answering: report it and let polling retry.
            Some(Err(TryRecvError::Disconnected)) => {
                self.rx = None;
                self.feed = Feed::Failed("data worker stopped unexpectedly".into());
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        self.drain_live(ctx);
        self.history_frame(ctx);
        let now = ctx.input(|i| i.time);
        let every = if self.tape.connected {
            POLL_SECS_LIVE
        } else {
            POLL_SECS
        };
        if self.rx.is_none() && self.replay.is_none() && now - self.last_poll > every {
            self.last_poll = now;
            self.poll(ctx);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(POLL_SECS as u64));
    }

    /// Auto mode: paper-fill once per new closed signal bar. Never touches a real account.
    fn auto_trade(&mut self) {
        if self.mode != Mode::Auto || self.replay.is_some() {
            return;
        }
        let found = match (&self.eval, &self.snap) {
            (Some(ev), Some(snap)) if !snap.from_cache => {
                let uses_flow = || flow_link::uses_order_flow(self.preset());
                let step = data::interval_ms(&self.interval).unwrap_or(0);
                flow_link::auto_signal(&ev.signal, &snap.bars, uses_flow).map(|(i, fired)| {
                    let px = snap.forming.map_or(snap.bars[i].close, |f| f.open);
                    let close = snap.forming.map_or(snap.bars[i].t_ms + step, |f| f.t_ms);
                    (i, (snap.bars[i].t_ms, close), fired, px)
                })
            }
            _ => None,
        };
        let Some((i, (t, close_ms), fired, px)) = found else {
            return;
        };
        // Not yet observed: auto_done stays free, so the evaluation after the
        // split is stored can still act on this candle.
        if !fired
            || !self
                .auto_done
                .insert((self.coin.clone(), self.interval.clone(), t))
        {
            return;
        }
        let uses_flow = flow_link::uses_order_flow(self.preset());
        match flow_link::late_signal(uses_flow, close_ms, data::now_ms()) {
            Some(note) => self.log.push(note),
            None => self.paper_entry(i, px, "auto"),
        }
    }

    pub fn paper_entry(&mut self, idx: usize, px: f64, who: &str) {
        let p = self.preset().clone();
        let atr = self
            .eval
            .as_ref()
            .and_then(|e| e.atr.get(idx).copied())
            .unwrap_or(f64::NAN);
        let stop = px - p.side.sign() * p.exit.stop_atr * atr;
        let qty = kronos_core::size_position(
            self.cfg.start_equity,
            px,
            stop,
            self.cfg.fees.taker + self.cfg.slippage_bps / 10_000.0,
            &p.risk,
        );
        let mut ex = PaperExecutor {
            fees: self.cfg.fees,
            slippage_bps: self.cfg.slippage_bps,
            sz_decimals: self.cfg.sz_decimals,
        };
        let order = OrderIntent {
            coin: self.coin.clone(),
            is_buy: p.side == Side::Long,
            px,
            sz: qty,
            reduce_only: false,
            tif: Tif::Ioc,
        };
        match ex.place(&order) {
            Ok(f) => {
                let t_ms = self.bars()[idx].t_ms;
                self.manual.push(ManualMark { t_ms, px: f.px });
                self.log.push(format!(
                    "paper {} {} {} @ {} ({who}), stop {}",
                    if order.is_buy { "buy" } else { "sell" },
                    f.sz,
                    order.coin,
                    crate::fmt::px(f.px),
                    crate::fmt::px(stop)
                ));
            }
            Err(e) => self.log.push(format!("paper order refused: {e}")),
        }
    }
}

impl eframe::App for Terminal {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.tick(&ctx);
        if let Some(mut snap) = self.snapshot.take() {
            snap.tick(self, &ctx);
            self.snapshot = Some(snap);
        }
        crate::panels::draw(self, ui);
    }
}

/// Shown in place of an error while a strategy has no condition wired.
pub const NO_CONDITION_HINT: &str =
    "No condition yet. Plug a true or false card into All met? and the strategy runs.";

/// The name a strategy made with "New strategy" starts with.
pub const NEW_STRATEGY_NAME: &str = "New strategy";

/// The built-in strategies and the market the first one was built for, with
/// a log line when that market cannot be loaded.
fn first_market() -> (Vec<Preset>, String, String, Vec<String>) {
    let mut presets = crate::builtin::presets();
    if presets.is_empty() {
        presets.push(Preset::example_band_reclaim("BTC"));
    }
    // Open on the market the first strategy was built for.
    let (coin, interval) = (presets[0].coin.clone(), presets[0].interval.clone());
    let coin = data::coin_name(&coin, false);
    let mut log = Vec::new();
    let interval = if data::interval_ms(&interval).is_some() {
        interval
    } else {
        log.push(format!(
            "{} wants {interval} candles, which this app cannot load; staying on 1h",
            presets[0].name
        ));
        "1h".to_string()
    };
    (presets, coin, interval, log)
}

/// `base` when no strategy has that name, else "base (2)", "base (3)" and so
/// on: the first one that is free.
fn free_name<'a>(base: &str, taken: impl Iterator<Item = &'a str>) -> String {
    let taken: Vec<&str> = taken.collect();
    let mut name = base.to_string();
    let mut n = 2;
    while taken.contains(&name.as_str()) {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// The list with `saved` in it: in place of the strategy with the same name
/// (a saved copy is the user's edited version), or at the end when the name is new.
fn with_saved(presets: Vec<Preset>, saved: Preset) -> Vec<Preset> {
    match presets.iter().position(|q| q.name == saved.name) {
        Some(k) => presets
            .into_iter()
            .enumerate()
            .map(|(i, p)| if i == k { saved.clone() } else { p })
            .collect(),
        None => presets.into_iter().chain([saved]).collect(),
    }
}

fn load_preset_dir(dir: &str) -> Vec<(String, Result<Preset, String>)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let name = p.display().to_string();
            let res = std::fs::read_to_string(&p)
                .map_err(|e| e.to_string())
                .and_then(|s| {
                    Preset::from_json(&s)
                        .map(|(p, _)| p)
                        .map_err(|e| e.to_string())
                });
            (name, res)
        })
        .collect()
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
