// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Real orders on Hyperliquid: the key in memory, the typed arming word, the
//! arm check and one order at a time. Off at every start and never saved:
//! nothing here is written to disk, and the key is wiped when dropped.
//!
//! The arm check and each order run on worker threads through a `Runner`;
//! their answers come back over a channel and are read once per frame.

use std::ops::RangeInclusive;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use kronos_core::exchange::{Fill, OrderIntent};
use kronos_hyperliquid::{
    Address, AgentKey, AssetTable, Info, LiveExecutor, Network, NonceClock, PlaceError, PlaceKind,
    Role,
};
use zeroize::{Zeroize, Zeroizing};

use crate::options_source::{Job, Runner, ThreadRunner};

/// Max order $ at every start.
pub const DEFAULT_MAX_ORDER_USD: f64 = 25.0;
/// What Max order $ accepts; 12 so a one-lot cap is rarely under $10.
pub const MAX_ORDER_RANGE: RangeInclusive<f64> = 12.0..=10_000.0;
/// Real orders in one run; then real orders stop until a restart.
pub const MAX_REAL_ORDERS_PER_RUN: usize = 20;
/// Refusals in a row that stop real orders.
pub const MAX_REFUSALS_IN_ROW: usize = 3;
/// Auto may send a real order only on a candle closed this recently, in ms.
pub const MAX_REAL_SIGNAL_AGE_MS: i64 = 60_000;
/// Room in the key box, so a normal paste never moves the text.
pub const KEY_BUF_CAPACITY: usize = 1024;
/// "0x" and 64 hex digits.
pub const MAX_KEY_CHARS: usize = 66;

const TOO_LONG: &str = "That is longer than a key, so the box was emptied.";
pub(crate) const MAIN_WALLET: &str = "That key belongs to a main wallet, which can withdraw money. KRONOS never uses one, so it was wiped from memory. Keep it in a safe place and make an API wallet on Hyperliquid instead.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckRequest {
    pub network: Network,
    pub agent: Address,
}

/// A passed check: the account the key trades for and its network's assets.
#[derive(Clone, Debug)]
pub struct Checked {
    pub account: Address,
    pub assets: AssetTable,
}

#[derive(Clone, Debug)]
pub struct CheckError {
    /// The key is a main wallet key and must leave memory.
    pub wipe_key: bool,
    pub text: String,
}

/// Where the check and the orders go: Hyperliquid in the app, a fake in tests.
pub trait OrderPort: Send + Sync + 'static {
    /// userRole of the API wallet, then the asset list, on `req.network`.
    fn check(&self, req: CheckRequest) -> Result<Checked, CheckError>;
    fn place(&self, req: PlaceRequest) -> Result<Fill, PlaceError>;
}

pub struct PlaceRequest {
    pub network: Network,
    pub key: Arc<AgentKey>,
    pub assets: Arc<AssetTable>,
    pub max_order_usd: f64,
    pub nonce: Arc<NonceClock>,
    pub order: OrderIntent,
}

/// Hyperliquid itself.
pub struct LivePort;

impl OrderPort for LivePort {
    fn check(&self, req: CheckRequest) -> Result<Checked, CheckError> {
        let info = Info::new(req.network);
        let failed = |e: kronos_hyperliquid::HlError| CheckError {
            wipe_key: false,
            text: format!("Could not check the key with Hyperliquid: {e}"),
        };
        let role = info.role(&req.agent).map_err(failed)?;
        let account = account_of(role, req.network)?;
        let assets = info.meta().map_err(failed)?;
        Ok(Checked { account, assets })
    }

    fn place(&self, req: PlaceRequest) -> Result<Fill, PlaceError> {
        LiveExecutor::new(
            req.network,
            req.key,
            req.assets,
            req.max_order_usd,
            req.nonce,
        )?
        .send(&req.order)
    }
}

/// The account an API wallet trades for; every other role is refused.
pub(crate) fn account_of(role: Role, network: Network) -> Result<Address, CheckError> {
    let net = network.name();
    let refuse = |wipe_key: bool, text: String| Err(CheckError { wipe_key, text });
    match role {
        Role::Agent { user } => Ok(user),
        Role::Missing => refuse(
            false,
            format!(
                "Hyperliquid has no record of this API wallet on {net}. Make it on Hyperliquid's {net} site, or pick the other network."
            ),
        ),
        Role::User => refuse(true, MAIN_WALLET.to_string()),
        Role::Vault | Role::SubAccount | Role::Other(_) => refuse(
            false,
            "This key is not an API wallet. Make one on Hyperliquid's API page.".to_string(),
        ),
    }
}

/// The port of a link that must never trade: tests and the state before start.
pub struct OfflinePort;

impl OrderPort for OfflinePort {
    fn check(&self, _req: CheckRequest) -> Result<Checked, CheckError> {
        Err(CheckError {
            wipe_key: false,
            text: "offline".into(),
        })
    }

    fn place(&self, _req: PlaceRequest) -> Result<Fill, PlaceError> {
        Err(PlaceError::new(PlaceKind::NotSent, "offline"))
    }
}

/// Starts jobs that never run.
pub struct NeverRunner;

impl Runner for NeverRunner {
    fn run(&self, _job: Job) -> Result<(), String> {
        Ok(())
    }
}

/// Real orders are on: what was checked and the cap frozen at arming.
pub struct Armed {
    pub req: CheckRequest,
    pub account: Address,
    pub assets: Arc<AssetTable>,
    pub max_order_usd: f64,
}

/// An order on its way, for the log and the chart mark.
#[derive(Clone, Debug)]
pub struct Pending {
    pub who: String,
    pub coin: String,
    pub is_buy: bool,
    pub t_ms: i64,
    pub network: Network,
}

pub enum TradeEvent {
    Log(String),
    Filled { pending: Pending, fill: Fill },
}

enum Answer {
    Checked {
        generation: u64,
        req: CheckRequest,
        result: Result<Checked, CheckError>,
    },
    Placed {
        pending: Pending,
        result: Result<Fill, PlaceError>,
    },
}

pub struct TradeLink {
    port: Arc<dyn OrderPort>,
    runner: Box<dyn Runner>,
    key: Option<Arc<AgentKey>>,
    /// The key box. Wiped after Use key, on a too long paste and on close.
    pub key_buf: Zeroizing<String>,
    network: Network,
    /// The typed arming word, cleared after every arm attempt.
    pub word: String,
    /// Locked while armed: the armed state keeps its own copy.
    pub max_order_usd: f64,
    /// Auto may send real orders. Off at start and after every stop.
    pub auto_real: bool,
    pub window_open: bool,
    armed: Option<Armed>,
    checking: Option<CheckRequest>,
    in_flight: Option<Pending>,
    sent: usize,
    refusals_in_row: usize,
    nonce: Arc<NonceClock>,
    generation: u64,
    /// The last arm check or order problem, shown in red.
    pub error: Option<String>,
    /// The last problem with the key box, shown in red under it.
    pub key_error: Option<String>,
    /// Lines from stops inside the link, reported by the next `drain`.
    notes: Vec<String>,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
}

impl TradeLink {
    /// Off, on Testnet, Max order $25, no key.
    pub fn new(port: Arc<dyn OrderPort>, runner: Box<dyn Runner>) -> Self {
        let (tx, rx) = channel();
        TradeLink {
            port,
            runner,
            key: None,
            key_buf: Zeroizing::new(String::with_capacity(KEY_BUF_CAPACITY)),
            network: Network::default(),
            word: String::new(),
            max_order_usd: DEFAULT_MAX_ORDER_USD,
            auto_real: false,
            window_open: false,
            armed: None,
            checking: None,
            in_flight: None,
            sent: 0,
            refusals_in_row: 0,
            nonce: Arc::new(NonceClock::new()),
            generation: 0,
            error: None,
            key_error: None,
            notes: Vec::new(),
            tx,
            rx,
        }
    }

    /// A link that can never reach Hyperliquid.
    pub fn offline() -> Self {
        Self::new(Arc::new(OfflinePort), Box::new(NeverRunner))
    }

    /// The app's link: Hyperliquid, one worker thread per job.
    pub fn live() -> Self {
        Self::new(Arc::new(LivePort), Box::new(ThreadRunner))
    }

    /// Empties the box when it holds more than a key. True when it did.
    pub fn guard_key_buf(&mut self) -> bool {
        if self.key_buf.len() <= MAX_KEY_CHARS {
            return false;
        }
        self.key_buf.zeroize();
        self.key_error = Some(TOO_LONG.to_string());
        true
    }

    /// Reads the box as a key and empties it, whatever the result.
    pub fn use_key(&mut self) -> Result<Address, String> {
        self.note_disarm("a new key was loaded");
        let parsed = AgentKey::from_hex(&self.key_buf);
        self.key_buf.zeroize();
        match parsed {
            Ok(k) => {
                let address = k.address();
                self.key = Some(Arc::new(k));
                self.key_error = None;
                self.error = None;
                Ok(address)
            }
            Err(e) => {
                let text = e.to_string();
                self.key_error = Some(text.clone());
                Err(text)
            }
        }
    }

    /// Drops the key and stops real orders.
    pub fn forget_key(&mut self) -> Option<String> {
        self.key = None;
        self.disarm("the key was forgotten")
    }

    /// The loaded API wallet's address.
    pub fn agent(&self) -> Option<Address> {
        self.key.as_ref().map(|k| k.address())
    }

    pub fn network(&self) -> Network {
        self.network
    }

    /// A change of network stops real orders and voids a running check.
    pub fn set_network(&mut self, n: Network) -> Option<String> {
        if n == self.network {
            return None;
        }
        self.network = n;
        self.disarm("the network changed")
    }

    /// Why Arm real orders cannot run now; None when it can.
    pub fn arm_blocker(&self) -> Option<String> {
        if self.key.is_none() {
            return Some("Paste an API wallet key and click Use key first.".into());
        }
        if self.sent >= MAX_REAL_ORDERS_PER_RUN {
            return Some(
                "20 real orders this run, the most allowed. Restart KRONOS to trade more.".into(),
            );
        }
        if self.checking.is_some() {
            return Some("A check is running.".into());
        }
        let word = self.network.arm_word();
        if self.word.trim() != word {
            return Some(format!("Type {word} in the box to arm."));
        }
        None
    }

    /// Starts the arm check. The word is cleared whatever happens.
    pub fn request_arm(&mut self) -> Result<(), String> {
        let blocker = self.arm_blocker();
        self.word.clear();
        if let Some(reason) = blocker {
            return Err(reason);
        }
        let Some(agent) = self.agent() else {
            return Err("Paste an API wallet key and click Use key first.".into());
        };
        let req = CheckRequest {
            network: self.network,
            agent,
        };
        let (port, tx, generation) = (self.port.clone(), self.tx.clone(), self.generation);
        let job: Job = Box::new(move || {
            let result = catch_unwind(AssertUnwindSafe(|| port.check(req))).unwrap_or_else(|_| {
                Err(CheckError {
                    wipe_key: false,
                    text: "the check stopped unexpectedly".into(),
                })
            });
            let _ = tx.send(Answer::Checked {
                generation,
                req,
                result,
            });
        });
        self.error = None;
        self.runner
            .run(job)
            .map_err(|e| format!("The check could not start: {e}"))?;
        self.checking = Some(req);
        Ok(())
    }

    /// Stops real orders and voids a running check. The line is Some only
    /// when real orders were on.
    pub fn disarm(&mut self, why: &str) -> Option<String> {
        let was = self.armed.take().is_some();
        self.checking = None;
        self.auto_real = false;
        self.word.clear();
        self.generation += 1;
        if !was {
            return None;
        }
        let tail = if self.in_flight.is_some() {
            "; the order already sent may still fill"
        } else {
            ""
        };
        Some(format!("real orders stopped: {why}{tail}"))
    }

    fn note_disarm(&mut self, why: &str) {
        if let Some(line) = self.disarm(why) {
            self.notes.push(line);
        }
    }

    pub fn armed(&self) -> Option<&Armed> {
        self.armed.as_ref()
    }

    pub fn checking(&self) -> bool {
        self.checking.is_some()
    }

    /// A check or an order is on its way.
    pub fn busy(&self) -> bool {
        self.checking.is_some() || self.in_flight.is_some()
    }

    /// True when an entry from `who` should be real. Auto needs its own tick.
    pub fn wants(&self, who: &str) -> bool {
        self.armed.is_some() && (who != "auto" || self.auto_real)
    }

    /// Sends one real order on a worker. Err when nothing was started.
    pub fn submit(&mut self, order: OrderIntent, t_ms: i64, who: &str) -> Result<String, String> {
        let Some(armed) = &self.armed else {
            return Err("real orders are off".into());
        };
        let Some(key) = self.key.clone() else {
            return Err("no API wallet key is loaded".into());
        };
        if self.in_flight.is_some() {
            return Err("A real order is still on its way. Wait for its answer.".into());
        }
        if self.sent >= MAX_REAL_ORDERS_PER_RUN {
            return Err("20 real orders this run, the most allowed".into());
        }
        let pending = Pending {
            who: who.to_string(),
            coin: order.coin.clone(),
            is_buy: order.is_buy,
            t_ms,
            network: armed.req.network,
        };
        let max = armed.max_order_usd;
        let req = PlaceRequest {
            network: armed.req.network,
            key,
            assets: armed.assets.clone(),
            max_order_usd: max,
            nonce: self.nonce.clone(),
            order,
        };
        let line = going_out_line(&pending, max);
        self.start_place(req, pending)?;
        self.sent += 1;
        Ok(line)
    }

    fn start_place(&mut self, req: PlaceRequest, pending: Pending) -> Result<(), String> {
        let (port, tx, p) = (self.port.clone(), self.tx.clone(), pending.clone());
        let job: Job = Box::new(move || {
            let result = catch_unwind(AssertUnwindSafe(|| port.place(req))).unwrap_or_else(|_| {
                Err(PlaceError::new(
                    PlaceKind::Unknown,
                    "the order worker stopped unexpectedly",
                ))
            });
            let _ = tx.send(Answer::Placed { pending: p, result });
        });
        self.runner
            .run(job)
            .map_err(|_| "the order worker could not start, so nothing was sent".to_string())?;
        self.in_flight = Some(pending);
        Ok(())
    }

    /// Reads every answer that arrived; call once per frame.
    pub fn drain(&mut self) -> Vec<TradeEvent> {
        let mut events: Vec<TradeEvent> = Vec::new();
        while let Ok(answer) = self.rx.try_recv() {
            match answer {
                Answer::Checked {
                    generation,
                    req,
                    result,
                } => self.on_checked(generation, req, result, &mut events),
                Answer::Placed { pending, result } => self.on_placed(pending, result, &mut events),
            }
        }
        let notes = std::mem::take(&mut self.notes);
        notes
            .into_iter()
            .map(TradeEvent::Log)
            .chain(events)
            .collect()
    }

    fn on_checked(
        &mut self,
        generation: u64,
        req: CheckRequest,
        result: Result<Checked, CheckError>,
        events: &mut Vec<TradeEvent>,
    ) {
        if generation != self.generation {
            return;
        }
        let was = self.checking.take();
        match result {
            Ok(c) => {
                let same = was == Some(req)
                    && req.network == self.network
                    && self.agent() == Some(req.agent)
                    && c.assets.network == req.network;
                if same {
                    events.push(TradeEvent::Log(self.arm_with(req, c)));
                }
            }
            Err(e) => {
                self.error = Some(e.text);
                if e.wipe_key {
                    self.key = None;
                }
            }
        }
    }

    fn arm_with(&mut self, req: CheckRequest, c: Checked) -> String {
        let max = self.max_order_usd;
        self.armed = Some(Armed {
            req,
            account: c.account,
            assets: Arc::new(c.assets),
            max_order_usd: max,
        });
        self.refusals_in_row = 0;
        self.error = None;
        format!(
            "real orders armed on {} for account {}, API wallet {}, max order ${max:.0}",
            req.network.name(),
            c.account.short(),
            req.agent.short()
        )
    }

    fn on_placed(
        &mut self,
        pending: Pending,
        result: Result<Fill, PlaceError>,
        events: &mut Vec<TradeEvent>,
    ) {
        self.in_flight = None;
        let mut stop = None;
        match result {
            Ok(fill) => {
                self.refusals_in_row = 0;
                events.push(TradeEvent::Filled { pending, fill });
            }
            Err(e) => match e.kind {
                PlaceKind::NotSent => events.push(TradeEvent::Log(format!(
                    "real order refused before sending: {}",
                    e.text
                ))),
                PlaceKind::Refused => {
                    self.refusals_in_row += 1;
                    events.push(TradeEvent::Log(format!(
                        "real order not filled: {}",
                        e.text
                    )));
                    if self.refusals_in_row >= MAX_REFUSALS_IN_ROW {
                        stop = Some("3 orders in a row were refused");
                    }
                }
                PlaceKind::Fatal => {
                    events.push(TradeEvent::Log(format!(
                        "real order not filled: {}",
                        e.text
                    )));
                    stop = Some("Hyperliquid refused the account or the API wallet");
                }
                PlaceKind::Unknown => {
                    events.push(TradeEvent::Log(format!(
                        "real order outcome unknown: {}",
                        e.text
                    )));
                    stop = Some("an order's outcome is unknown");
                }
            },
        }
        if self.sent >= MAX_REAL_ORDERS_PER_RUN {
            stop = stop.or(Some("20 real orders this run, the most allowed"));
        }
        if let Some(line) = stop.and_then(|why| self.disarm(why)) {
            events.push(TradeEvent::Log(line));
        }
    }
}

/// "real order going out: buy BTC on testnet, up to $25 (manual)"
fn going_out_line(p: &Pending, max: f64) -> String {
    format!(
        "real order going out: {} {} on {}, up to ${max:.0} ({})",
        side(p.is_buy),
        p.coin,
        p.network.name(),
        p.who
    )
}

pub(crate) fn side(is_buy: bool) -> &'static str {
    if is_buy { "buy" } else { "sell" }
}

#[cfg(test)]
#[path = "trade_link_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "trade_fence_tests.rs"]
mod fence_tests;
