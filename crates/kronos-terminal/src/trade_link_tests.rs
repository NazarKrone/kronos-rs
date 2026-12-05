// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Real-order state with a fake port: no HTTP at all. Every test checks
//! what reaches the port, because the port is where a real order would go.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use kronos_core::exchange::{Fill, OrderIntent, Tif};
use kronos_hyperliquid::{AssetInfo, PlaceKind};

use super::*;
use crate::options_link::tests::InlineRunner;

/// The python SDK's public test key, never a real one.
pub(crate) const TEST_KEY: &str =
    "0x0123456789012345678901234567890123456789012345678901234567890123";
/// Another public test key (Hyperliquid's rust SDK), for key swaps.
pub(crate) const OTHER_KEY: &str =
    "e908f86dbb4d55ac876378565aafeabc187f6690f046459397b17d9b9a19688e";
/// Hyperliquid's public HLP vault: the account the fake says the key trades for.
pub(crate) const HLP: &str = "0xdfc24b077bc1425ad1dea75bcb6f8158e10df303";

/// What the fake saw of one order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    pub network: Network,
    pub max_order_usd: f64,
    pub coin: String,
}

/// Records every call and answers from a script; by default the check
/// passes and the order fills.
#[derive(Default)]
pub(crate) struct FakePort {
    pub checks: Mutex<Vec<CheckRequest>>,
    pub places: Mutex<Vec<Placed>>,
    check_answers: Mutex<VecDeque<Result<Checked, CheckError>>>,
    place_answers: Mutex<VecDeque<Result<Fill, PlaceError>>>,
    pub panic_check: AtomicBool,
    pub panic_place: AtomicBool,
}

impl FakePort {
    pub(crate) fn new() -> Arc<FakePort> {
        Arc::new(FakePort::default())
    }

    pub(crate) fn next_check(&self, r: Result<Checked, CheckError>) {
        self.check_answers.lock().unwrap().push_back(r);
    }

    pub(crate) fn next_place(&self, r: Result<Fill, PlaceError>) {
        self.place_answers.lock().unwrap().push_back(r);
    }

    pub(crate) fn place_count(&self) -> usize {
        self.places.lock().unwrap().len()
    }
}

pub(crate) fn table(network: Network) -> AssetTable {
    let btc = AssetInfo {
        name: "BTC".into(),
        index: 0,
        sz_decimals: 5,
        delisted: false,
    };
    AssetTable::from_assets(network, vec![btc])
}

pub(crate) fn hlp() -> Address {
    Address::parse(HLP).unwrap()
}

impl OrderPort for FakePort {
    fn check(&self, req: CheckRequest) -> Result<Checked, CheckError> {
        self.checks.lock().unwrap().push(req);
        if self.panic_check.load(Ordering::SeqCst) {
            panic!("fake check failed");
        }
        let scripted = self.check_answers.lock().unwrap().pop_front();
        scripted.unwrap_or_else(|| {
            Ok(Checked {
                account: hlp(),
                assets: table(req.network),
            })
        })
    }

    fn place(&self, req: PlaceRequest) -> Result<Fill, PlaceError> {
        self.places.lock().unwrap().push(Placed {
            network: req.network,
            max_order_usd: req.max_order_usd,
            coin: req.order.coin.clone(),
        });
        if self.panic_place.load(Ordering::SeqCst) {
            panic!("fake place failed");
        }
        let scripted = self.place_answers.lock().unwrap().pop_front();
        scripted.unwrap_or(Ok(Fill {
            px: 100_100.0,
            sz: 0.00024,
            fee: 0.01,
        }))
    }
}

struct FailingRunner;

impl Runner for FailingRunner {
    fn run(&self, _job: Job) -> Result<(), String> {
        Err("no thread".into())
    }
}

fn link(fake: &Arc<FakePort>) -> TradeLink {
    TradeLink::new(fake.clone(), Box::new(InlineRunner))
}

fn load(t: &mut TradeLink, key: &str) -> Result<Address, String> {
    t.key_buf.push_str(key);
    t.use_key()
}

/// Loads the test key, types the word and runs the (inline) check.
pub(crate) fn arm(t: &mut TradeLink) -> Vec<TradeEvent> {
    if t.agent().is_none() {
        load(t, TEST_KEY).unwrap();
    }
    t.word = t.network().arm_word().to_string();
    t.request_arm().unwrap();
    t.drain()
}

fn armed(fake: &Arc<FakePort>) -> TradeLink {
    let mut t = link(fake);
    arm(&mut t);
    assert!(t.armed().is_some());
    t
}

pub(crate) fn btc_buy() -> OrderIntent {
    OrderIntent {
        coin: "BTC".into(),
        is_buy: true,
        px: 100_000.0,
        sz: 0.01,
        reduce_only: false,
        tif: Tif::Ioc,
    }
}

fn logs(events: &[TradeEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            TradeEvent::Log(s) => Some(s.clone()),
            TradeEvent::Filled { .. } => None,
        })
        .collect()
}

fn send_and_drain(t: &mut TradeLink) -> Vec<TradeEvent> {
    t.submit(btc_buy(), 0, "manual").unwrap();
    t.drain()
}

fn refused() -> Result<Fill, PlaceError> {
    Err(PlaceError::new(PlaceKind::Refused, "Hyperliquid said: no"))
}

#[test]
fn a_new_link_is_off_on_testnet_with_the_small_cap_and_no_key() {
    for t in [link(&FakePort::new()), TradeLink::offline()] {
        assert!(t.armed().is_none());
        assert!(!t.checking() && !t.busy());
        assert_eq!(t.network(), Network::Testnet);
        assert_eq!(t.max_order_usd, DEFAULT_MAX_ORDER_USD);
        assert_eq!(DEFAULT_MAX_ORDER_USD, 25.0);
        assert!(!t.auto_real && !t.window_open);
        assert!(t.agent().is_none());
        assert!(t.key_buf.is_empty());
        assert!(t.key_buf.capacity() >= KEY_BUF_CAPACITY);
        assert!(!t.wants("manual") && !t.wants("auto"));
    }
}

#[test]
fn use_key_loads_the_key_and_always_empties_the_box() {
    let mut t = link(&FakePort::new());
    assert_eq!(load(&mut t, TEST_KEY).unwrap().short(), "0x1479...9325");
    assert!(t.key_buf.is_empty());
    assert_eq!(t.agent().map(|a| a.short()), Some("0x1479...9325".into()));

    let mut t = link(&FakePort::new());
    let e = load(&mut t, "not a key at all").unwrap_err();
    assert!(e.starts_with("That is not an API wallet key."), "{e}");
    assert!(t.key_buf.is_empty());
    assert!(t.agent().is_none());
}

#[test]
fn a_paste_longer_than_a_key_empties_the_box() {
    let mut t = link(&FakePort::new());
    t.key_buf.push_str(&"a".repeat(200));
    assert!(t.guard_key_buf());
    assert!(t.key_buf.is_empty());
    assert_eq!(
        t.key_error.as_deref(),
        Some("That is longer than a key, so the box was emptied.")
    );
    t.key_buf.push_str(TEST_KEY);
    assert!(!t.guard_key_buf());
    assert_eq!(t.key_buf.len(), 66);
}

#[test]
fn arming_needs_a_key_and_the_exact_word_of_the_network() {
    let mut t = link(&FakePort::new());
    assert_eq!(
        t.arm_blocker().as_deref(),
        Some("Paste an API wallet key and click Use key first.")
    );
    load(&mut t, TEST_KEY).unwrap();
    t.word = "testnet".into();
    assert_eq!(
        t.arm_blocker().as_deref(),
        Some("Type TESTNET in the box to arm.")
    );
    t.word = " TESTNET ".into();
    assert_eq!(t.arm_blocker(), None);
    t.set_network(Network::Mainnet);
    t.word = "TESTNET".into();
    assert_eq!(
        t.arm_blocker().as_deref(),
        Some("Type MAINNET in the box to arm.")
    );
    t.word = "MAINNET".into();
    assert_eq!(t.arm_blocker(), None);
}

#[test]
fn a_wrong_word_starts_no_check_and_is_cleared() {
    let fake = FakePort::new();
    let mut t = link(&fake);
    load(&mut t, TEST_KEY).unwrap();
    t.word = "TESTNE".into();
    assert!(t.request_arm().is_err());
    assert!(fake.checks.lock().unwrap().is_empty());
    assert!(t.word.is_empty());
}

#[test]
fn a_passed_check_arms_for_the_account_hyperliquid_names() {
    let fake = FakePort::new();
    let mut t = link(&fake);
    let events = arm(&mut t);
    let a = t.armed().unwrap();
    assert_eq!(a.account, hlp());
    assert_eq!(a.max_order_usd, 25.0);
    assert_eq!(t.refusals_in_row, 0);
    assert!(t.word.is_empty());
    let checks = fake.checks.lock().unwrap().clone();
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].network, Network::Testnet);
    assert_eq!(
        logs(&events),
        [
            "real orders armed on testnet for account 0xdfc2...f303, API wallet 0x1479...9325, max order $25"
        ]
    );
}

#[test]
fn a_failed_check_shows_its_error_and_a_main_wallet_key_is_wiped() {
    let fake = FakePort::new();
    let mut t = link(&fake);
    fake.next_check(Err(CheckError {
        wipe_key: false,
        text: "no record".into(),
    }));
    arm(&mut t);
    assert!(t.armed().is_none());
    assert_eq!(t.error.as_deref(), Some("no record"));
    assert!(t.agent().is_some());

    fake.next_check(Err(CheckError {
        wipe_key: true,
        text: MAIN_WALLET.into(),
    }));
    arm(&mut t);
    assert!(t.armed().is_none());
    assert!(t.agent().is_none());
}

#[test]
fn a_key_swapped_during_the_check_never_arms() {
    let fake = FakePort::new();
    let mut t = link(&fake);
    load(&mut t, TEST_KEY).unwrap();
    t.word = "TESTNET".into();
    t.request_arm().unwrap();
    load(&mut t, OTHER_KEY).unwrap();
    t.drain();
    assert!(t.armed().is_none());
    assert!(!t.checking());
}

#[test]
fn a_network_change_during_the_check_never_arms() {
    let fake = FakePort::new();
    let mut t = link(&fake);
    load(&mut t, TEST_KEY).unwrap();
    t.word = "TESTNET".into();
    t.request_arm().unwrap();
    t.set_network(Network::Mainnet);
    t.drain();
    assert!(t.armed().is_none());
}

#[test]
fn an_asset_list_of_the_other_network_never_arms() {
    let fake = FakePort::new();
    fake.next_check(Ok(Checked {
        account: hlp(),
        assets: table(Network::Mainnet),
    }));
    let mut t = link(&fake);
    arm(&mut t);
    assert!(t.armed().is_none());
}

#[test]
fn a_changed_network_or_a_forgotten_key_disarms() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    t.auto_real = true;
    assert_eq!(
        t.set_network(Network::Mainnet).as_deref(),
        Some("real orders stopped: the network changed")
    );
    assert!(t.armed().is_none() && !t.auto_real);
    t.set_network(Network::Testnet);
    arm(&mut t);
    assert_eq!(
        t.forget_key().as_deref(),
        Some("real orders stopped: the key was forgotten")
    );
    assert!(t.armed().is_none() && t.agent().is_none());
    assert_eq!(t.set_network(Network::Testnet), None);
}

#[test]
fn nothing_reaches_the_port_unless_armed() {
    let fake = FakePort::new();
    let mut t = link(&fake);
    assert!(t.submit(btc_buy(), 0, "manual").is_err());
    load(&mut t, TEST_KEY).unwrap();
    assert!(t.submit(btc_buy(), 0, "manual").is_err());
    t.drain();
    assert_eq!(fake.place_count(), 0);
}

#[test]
fn an_armed_order_uses_the_cap_frozen_at_arming() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    t.max_order_usd = 9_000.0;
    let line = t.submit(btc_buy(), 0, "manual").unwrap();
    assert_eq!(
        line,
        "real order going out: buy BTC on testnet, up to $25 (manual)"
    );
    assert!(t.busy());
    let second = t.submit(btc_buy(), 0, "manual").unwrap_err();
    assert_eq!(
        second,
        "A real order is still on its way. Wait for its answer."
    );
    let placed = fake.places.lock().unwrap().clone();
    assert_eq!(
        placed,
        [Placed {
            network: Network::Testnet,
            max_order_usd: 25.0,
            coin: "BTC".into()
        }]
    );
    let events = t.drain();
    assert!(matches!(events[..], [TradeEvent::Filled { .. }]));
    assert!(!t.busy());
}

#[test]
fn a_runner_that_cannot_start_sends_and_counts_nothing() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    t.runner = Box::new(FailingRunner);
    let e = t.submit(btc_buy(), 0, "manual").unwrap_err();
    assert_eq!(e, "the order worker could not start, so nothing was sent");
    assert!(!t.busy());
    assert_eq!(t.sent, 0);
    assert_eq!(fake.place_count(), 0);
}

#[test]
fn three_refusals_in_a_row_disarm_and_untick_auto() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    t.auto_real = true;
    for _ in 0..3 {
        fake.next_place(refused());
    }
    send_and_drain(&mut t);
    send_and_drain(&mut t);
    assert!(t.armed().is_some());
    let events = send_and_drain(&mut t);
    assert!(t.armed().is_none() && !t.auto_real);
    assert!(logs(&events).contains(&"real orders stopped: 3 orders in a row were refused".into()));
}

#[test]
fn a_fill_resets_the_refusal_count_and_so_does_arming_again() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    fake.next_place(refused());
    fake.next_place(Ok(Fill {
        px: 1.0,
        sz: 1.0,
        fee: 0.0,
    }));
    fake.next_place(refused());
    fake.next_place(refused());
    for _ in 0..4 {
        send_and_drain(&mut t);
    }
    assert!(t.armed().is_some());
    fake.next_place(refused());
    send_and_drain(&mut t);
    assert!(t.armed().is_none());
    arm(&mut t);
    fake.next_place(refused());
    send_and_drain(&mut t);
    assert!(t.armed().is_some());
}

#[test]
fn a_fatal_answer_disarms_at_once() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    let fatal = kronos_hyperliquid::plain::order_error(
        "L1 error: User or API Wallet 0xabc does not exist.",
        Network::Testnet,
    );
    assert_eq!(fatal.kind, PlaceKind::Fatal);
    fake.next_place(Err(fatal));
    send_and_drain(&mut t);
    assert!(t.armed().is_none());
}

#[test]
fn an_unknown_outcome_disarms_and_says_it_may_have_filled() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    fake.next_place(Err(PlaceError::new(
        PlaceKind::Unknown,
        "No clear answer from Hyperliquid (x). The order may have filled: check your fills on Hyperliquid before you arm again.",
    )));
    let events = send_and_drain(&mut t);
    assert!(t.armed().is_none());
    assert!(
        logs(&events)
            .iter()
            .any(|l| l.starts_with("real order outcome unknown") && l.contains("may have filled"))
    );
}

#[test]
fn not_sent_stays_armed_and_is_not_a_refusal() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    for _ in 0..4 {
        fake.next_place(Err(PlaceError::new(PlaceKind::NotSent, "too small")));
    }
    for _ in 0..4 {
        let events = send_and_drain(&mut t);
        assert_eq!(
            logs(&events),
            ["real order refused before sending: too small"]
        );
    }
    assert!(t.armed().is_some());
    assert_eq!(t.refusals_in_row, 0);
}

#[test]
fn a_panicking_worker_is_unknown_or_a_failed_check() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    fake.panic_place.store(true, Ordering::SeqCst);
    let events = send_and_drain(&mut t);
    assert!(t.armed().is_none());
    assert!(
        logs(&events)
            .iter()
            .any(|l| l.contains("the order worker stopped unexpectedly"))
    );

    let fake = FakePort::new();
    fake.panic_check.store(true, Ordering::SeqCst);
    let mut t = link(&fake);
    arm(&mut t);
    assert!(t.armed().is_none());
    assert_eq!(t.error.as_deref(), Some("the check stopped unexpectedly"));
}

#[test]
fn twenty_real_orders_end_real_trading_until_restart() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    for _ in 0..MAX_REAL_ORDERS_PER_RUN {
        send_and_drain(&mut t);
    }
    assert!(t.armed().is_none());
    assert_eq!(fake.place_count(), MAX_REAL_ORDERS_PER_RUN);
    t.word = "TESTNET".into();
    assert_eq!(
        t.arm_blocker().as_deref(),
        Some("20 real orders this run, the most allowed. Restart KRONOS to trade more.")
    );
}

#[test]
fn an_answer_after_stop_is_still_reported() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    t.submit(btc_buy(), 0, "manual").unwrap();
    let line = t.disarm("you pressed Stop real orders").unwrap();
    assert_eq!(
        line,
        "real orders stopped: you pressed Stop real orders; the order already sent may still fill"
    );
    let events = t.drain();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, TradeEvent::Filled { .. }))
    );
}

#[test]
fn auto_needs_its_own_tick_on_top_of_arming() {
    let fake = FakePort::new();
    let mut t = armed(&fake);
    assert!(t.wants("manual"));
    assert!(!t.wants("auto"));
    t.auto_real = true;
    assert!(t.wants("auto"));
    t.disarm("test");
    assert!(!t.wants("auto") && !t.auto_real);
}
