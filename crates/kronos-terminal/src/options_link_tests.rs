// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The fetch schedule, the trades window and the derived data of the Options
//! page, with a scripted source and a runner that runs jobs inline. No network,
//! no threads, no sleeping.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use kronos_options::{Chain, OptionRow, OptionTrade, OptionsError, TradePage, Venue};

use super::*;

/// 2026-11-30 12:00:00 UTC.
pub(crate) const T0: i64 = 1_796_040_000_000;
/// 2026-11-30 00:00:00 UTC.
pub(crate) const DAY0: i64 = 1_795_996_800_000;
/// 2026-12-07 08:00:00 UTC.
const EXPIRY: i64 = 1_796_630_400_000;
const DAY_MS: i64 = 86_400_000;

/// Five strikes around 100,000 with a call and a put each, 10 coins of open
/// interest per line.
pub(crate) fn chain(venue: Venue, coin: &str, time_ms: i64) -> Chain {
    let rows = [90_000.0, 95_000.0, 100_000.0, 105_000.0, 110_000.0]
        .into_iter()
        .flat_map(|strike| {
            [true, false].map(|call| OptionRow {
                expiry_ms: EXPIRY,
                strike,
                call,
                oi_coins: 10.0,
                iv: 0.5,
                forward: 100_000.0,
            })
        })
        .collect();
    Chain {
        venue,
        coin: coin.to_ascii_uppercase(),
        time_ms,
        spot: 100_000.0,
        rows,
        skipped: 2,
    }
}

pub(crate) fn trade(
    id: &str,
    time_ms: i64,
    call: bool,
    taker_buy: bool,
    block: bool,
) -> OptionTrade {
    OptionTrade {
        id: id.to_string(),
        time_ms,
        expiry_ms: EXPIRY,
        strike: 100_000.0,
        call,
        taker_buy,
        premium_usd: 1_000.0,
        size_coins: 0.5,
        index: 100_000.0,
        block,
    }
}

pub(crate) fn page(trades: Vec<OptionTrade>, partial: bool) -> TradePage {
    TradePage {
        trades,
        skipped: 0,
        partial,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TradesCall {
    pub venue: Venue,
    pub coin: String,
    pub since_ms: i64,
    pub now_ms: i64,
    pub max_pages: usize,
}

#[derive(Default)]
struct Script {
    chains: VecDeque<Result<Chain, String>>,
    trades: VecDeque<Result<TradesAnswer, String>>,
    chain_calls: Vec<(Venue, String)>,
    trade_calls: Vec<TradesCall>,
}

/// Answers from a script; when the script is empty, a good chain stamped
/// `T0` and no trades.
#[derive(Default)]
pub(crate) struct FakeSource {
    script: Mutex<Script>,
}

impl FakeSource {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn push_chain(&self, r: Result<Chain, String>) {
        self.script.lock().unwrap().chains.push_back(r);
    }

    pub fn push_trades(&self, r: Result<TradePage, String>) {
        let answer = r.map(|page| TradesAnswer {
            page,
            reached_ms: None,
        });
        self.script.lock().unwrap().trades.push_back(answer);
    }

    /// A good trades answer whose pages read up to `reached_ms`.
    pub fn push_trades_reached(&self, page: TradePage, reached_ms: i64) {
        let answer = TradesAnswer {
            page,
            reached_ms: Some(reached_ms),
        };
        self.script.lock().unwrap().trades.push_back(Ok(answer));
    }

    pub fn chain_calls(&self) -> Vec<(Venue, String)> {
        self.script.lock().unwrap().chain_calls.clone()
    }

    pub fn trade_calls(&self) -> Vec<TradesCall> {
        self.script.lock().unwrap().trade_calls.clone()
    }
}

impl Source for FakeSource {
    fn chain(&self, venue: Venue, coin: &str) -> Result<Chain, String> {
        let mut s = self.script.lock().unwrap();
        s.chain_calls.push((venue, coin.to_string()));
        s.chains
            .pop_front()
            .unwrap_or_else(|| Ok(chain(venue, coin, T0)))
    }

    fn trades(
        &self,
        venue: Venue,
        coin: &str,
        since_ms: i64,
        now_ms: i64,
        max_pages: usize,
    ) -> Result<TradesAnswer, String> {
        let mut s = self.script.lock().unwrap();
        s.trade_calls.push(TradesCall {
            venue,
            coin: coin.to_string(),
            since_ms,
            now_ms,
            max_pages,
        });
        s.trades.pop_front().unwrap_or_else(|| {
            Ok(TradesAnswer {
                page: page(Vec::new(), false),
                reached_ms: None,
            })
        })
    }
}

/// Runs each job at once on the calling thread.
pub(crate) struct InlineRunner;

impl Runner for InlineRunner {
    fn run(&self, job: Job) -> Result<(), String> {
        job();
        Ok(())
    }
}

/// Keeps jobs until the test runs them.
#[derive(Clone, Default)]
struct HeldRunner {
    jobs: Arc<Mutex<Vec<Job>>>,
}

impl HeldRunner {
    fn held(&self) -> usize {
        self.jobs.lock().unwrap().len()
    }

    /// Runs the held jobs, newest first.
    fn run_newest_first(&self) {
        let jobs: Vec<Job> = std::mem::take(&mut *self.jobs.lock().unwrap());
        for job in jobs.into_iter().rev() {
            job();
        }
    }
}

impl Runner for HeldRunner {
    fn run(&self, job: Job) -> Result<(), String> {
        self.jobs.lock().unwrap().push(job);
        Ok(())
    }
}

struct FailingRunner;

impl Runner for FailingRunner {
    fn run(&self, _job: Job) -> Result<(), String> {
        Err("no thread".into())
    }
}

pub(crate) fn inline_link(src: &Arc<FakeSource>) -> OptionsLink {
    OptionsLink::new(src.clone(), Box::new(InlineRunner))
}

fn held_link(src: &Arc<FakeSource>) -> (OptionsLink, HeldRunner) {
    let runner = HeldRunner::default();
    (
        OptionsLink::new(src.clone(), Box::new(runner.clone())),
        runner,
    )
}

/// One frame that starts what is due, and the next one that takes the answers.
fn fetch_and_drain(l: &mut OptionsLink, t: i64) {
    l.frame("BTC", t);
    l.frame("BTC", t + 1);
}

// ------------------------------------------------------------ the schedule

#[test]
fn the_first_frame_fetches_both() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    l.frame("BTC", T0);
    assert_eq!(src.chain_calls(), [(Venue::Bybit, "BTC".to_string())]);
    assert_eq!(src.trade_calls().len(), 1);
    assert!(
        l.data().chain.is_none(),
        "answers are read on the next frame"
    );
    l.frame("BTC", T0 + 1);
    assert!(l.data().chain.is_some());
    assert!(l.data().flow.is_some());
    assert_eq!(l.chain_status().last_ok_ms, Some(T0 + 1));
}

#[test]
fn the_chain_refreshes_every_60_s_and_the_trades_every_30_s() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    fetch_and_drain(&mut l, T0);
    l.frame("BTC", T0 + 29_999);
    assert_eq!((src.chain_calls().len(), src.trade_calls().len()), (1, 1));
    l.frame("BTC", T0 + 30_000);
    assert_eq!((src.chain_calls().len(), src.trade_calls().len()), (1, 2));
    l.frame("BTC", T0 + 59_999);
    assert_eq!((src.chain_calls().len(), src.trade_calls().len()), (1, 2));
    l.frame("BTC", T0 + 60_000);
    assert_eq!((src.chain_calls().len(), src.trade_calls().len()), (2, 3));
}

#[test]
fn no_second_job_starts_while_one_is_in_flight() {
    let src = FakeSource::new();
    let (mut l, runner) = held_link(&src);
    l.frame("BTC", T0);
    assert_eq!(runner.held(), 2);
    l.frame("BTC", T0 + 300_000);
    assert_eq!(runner.held(), 2, "both still running");
    assert_eq!(l.chain_status().in_flight_since_ms, Some(T0));
    assert_eq!(l.trades_status().in_flight_since_ms, Some(T0));
    runner.run_newest_first();
    l.frame("BTC", T0 + 300_001);
    assert_eq!(l.chain_status().last_ok_ms, Some(T0 + 300_001));
    assert!(l.data().chain.is_some());
    // Both answers came back after their interval, so both start again at once.
    assert_eq!(runner.held(), 2);
    assert_eq!(l.chain_status().in_flight_since_ms, Some(T0 + 300_001));
}

#[test]
fn a_stale_answer_after_a_coin_switch_is_dropped() {
    let src = FakeSource::new();
    let (mut l, runner) = held_link(&src);
    l.frame("BTC", T0);
    l.frame("ETH", T0 + 1);
    assert_eq!(runner.held(), 4, "the switch fetches at once");
    // The ETH answers come back first, the BTC ones last.
    runner.run_newest_first();
    l.frame("ETH", T0 + 2);
    assert_eq!(l.chain().map(|c| c.coin.as_str()), Some("ETH"));
    assert_eq!(l.coin(), Some("ETH"));
}

#[test]
fn a_stale_answer_after_a_venue_switch_is_dropped() {
    let src = FakeSource::new();
    let (mut l, runner) = held_link(&src);
    l.frame("BTC", T0);
    l.set_venue(Venue::Deribit);
    assert!(l.data().chain.is_none());
    l.frame("BTC", T0 + 1);
    assert_eq!(src.chain_calls().len(), 0, "held jobs have not run yet");
    runner.run_newest_first();
    l.frame("BTC", T0 + 2);
    assert_eq!(l.chain().map(|c| c.venue), Some(Venue::Deribit));
    assert_eq!(l.venue(), Venue::Deribit);
    assert_eq!(
        src.chain_calls(),
        [
            (Venue::Deribit, "BTC".to_string()),
            (Venue::Bybit, "BTC".to_string())
        ]
    );
}

#[test]
fn a_switch_clears_the_chain_the_book_and_the_derived_data() {
    let src = FakeSource::new();
    src.push_trades(Ok(page(
        vec![trade("a", T0 - 1_000, true, true, false)],
        false,
    )));
    let mut l = inline_link(&src);
    fetch_and_drain(&mut l, T0);
    assert_eq!(l.data().flow.as_ref().map(|f| f.trades), Some(1));
    l.set_venue(Venue::Deribit);
    assert!(l.chain().is_none());
    assert!(l.data().chain.is_none() && l.data().flow.is_none());
    l.frame("BTC", T0 + 2);
    assert_eq!(src.chain_calls().len(), 2, "fetched at once");
}

#[test]
fn an_error_keeps_the_old_data_and_backs_off() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    fetch_and_drain(&mut l, T0);
    let mut t = T0 + 60_000;
    for want in [60_000, 120_000, 240_000, 600_000, 600_000] {
        src.push_chain(Err("timeout".into()));
        let calls = src.chain_calls().len();
        fetch_and_drain(&mut l, t);
        assert_eq!(src.chain_calls().len(), calls + 1);
        let st = l.chain_status();
        assert_eq!(st.last_error.as_deref(), Some("timeout"));
        assert_eq!(st.next_due_ms, Some(t + 1 + want), "backoff {want}");
        assert!(l.data().chain.is_some(), "the last good chain stays");
        l.frame("BTC", t + want);
        assert_eq!(
            src.chain_calls().len(),
            calls + 1,
            "no retry before the backoff"
        );
        t += 1 + want;
    }
    fetch_and_drain(&mut l, t);
    let st = l.chain_status();
    assert_eq!(st.last_error, None);
    assert_eq!(st.failures, 0);
    assert_eq!(st.next_due_ms, Some(t + CHAIN_EVERY_MS));
}

#[test]
fn nothing_is_fetched_without_frame() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    l.set_venue(Venue::Deribit);
    l.set_expiries(Some(7.0));
    l.set_blocks(false);
    assert!(!l.refresh(T0), "nothing to refresh before the page opened");
    assert!(src.chain_calls().is_empty() && src.trade_calls().is_empty());
    fetch_and_drain(&mut l, T0);
    // The page is closed for ten minutes: no frames, no requests.
    assert_eq!((src.chain_calls().len(), src.trade_calls().len()), (1, 1));
    l.frame("BTC", T0 + 600_000);
    assert_eq!((src.chain_calls().len(), src.trade_calls().len()), (2, 2));
}

#[test]
fn a_bad_coin_name_is_never_fetched() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    l.frame("not/a coin", T0);
    l.frame("not/a coin", T0 + 600_000);
    assert!(src.chain_calls().is_empty() && src.trade_calls().is_empty());
    assert!(l.not_listed());
}

#[test]
fn an_exchange_without_options_for_the_coin_says_so() {
    let src = FakeSource::new();
    src.push_chain(Err(NOT_LISTED.into()));
    let mut l = inline_link(&src);
    fetch_and_drain(&mut l, T0);
    assert!(l.not_listed());
    assert_eq!(l.chain_status().last_error, None);
    assert_eq!(l.chain_status().next_due_ms, Some(T0 + CHAIN_EVERY_MS));
}

#[test]
fn a_runner_that_cannot_start_records_the_error() {
    let src = FakeSource::new();
    let mut l = OptionsLink::new(src.clone(), Box::new(FailingRunner));
    l.frame("BTC", T0);
    assert_eq!(l.chain_status().last_error.as_deref(), Some("no thread"));
    assert_eq!(l.chain_status().in_flight_since_ms, None);
    assert_eq!(l.chain_status().next_due_ms, Some(T0 + 60_000));
}

// ------------------------------------------------------------ the trades window

#[test]
fn the_first_trades_request_asks_for_the_day_and_the_next_for_what_is_new() {
    let src = FakeSource::new();
    let book = vec![
        trade("a", T0 - 1_000, true, true, false),
        trade("b", T0 - 500, false, false, false),
    ];
    src.push_trades(Ok(page(book, true)));
    let mut l = inline_link(&src);
    fetch_and_drain(&mut l, T0);
    l.frame("BTC", T0 + 30_000);
    let calls = src.trade_calls();
    let first = TradesCall {
        venue: Venue::Bybit,
        coin: "BTC".into(),
        since_ms: DAY0,
        now_ms: T0 + END_SLACK_MS,
        max_pages: FIRST_PAGES,
    };
    assert_eq!(calls[0], first);
    let next = TradesCall {
        since_ms: T0 - 500,
        now_ms: T0 + 30_000 + END_SLACK_MS,
        max_pages: NEXT_PAGES,
        ..first
    };
    assert_eq!(calls[1], next);
    assert_eq!((FIRST_PAGES, NEXT_PAGES, END_SLACK_MS), (40, 3, 60_000));
    let flow = l.data().flow.as_ref().unwrap();
    assert!(flow.partial, "the last answer was partial");
    assert_eq!(
        flow.from_ms,
        T0 - 1_000,
        "a partial day starts at the oldest trade"
    );
}

#[test]
fn a_new_utc_day_prunes_the_book() {
    let src = FakeSource::new();
    src.push_trades(Ok(page(
        vec![trade("a", T0 - 1_000, true, true, false)],
        false,
    )));
    let day1 = DAY0 + DAY_MS;
    src.push_chain(Ok(chain(Venue::Bybit, "BTC", T0)));
    src.push_chain(Ok(chain(Venue::Bybit, "BTC", day1 + 60_000)));
    let mut l = inline_link(&src);
    fetch_and_drain(&mut l, T0);
    assert_eq!(l.data().flow.as_ref().unwrap().from_ms, DAY0);
    // The local clock is still on day 0; the exchange time moved to day 1.
    fetch_and_drain(&mut l, T0 + 60_000);
    let flow = l.data().flow.as_ref().unwrap();
    assert_eq!(flow.from_ms, day1);
    assert_eq!(flow.trades, 0, "yesterday's trade is pruned");
    l.frame("BTC", T0 + 90_000);
    let last = src.trade_calls().last().cloned().unwrap();
    assert_eq!((last.since_ms, last.max_pages), (day1, NEXT_PAGES));
}

// ------------------------------------------------------------ derived data

#[test]
fn derived_data_is_recomputed_exactly_when_an_input_changed() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    l.frame("BTC", T0);
    let base = l.recomputes();
    l.frame("BTC", T0 + 1);
    assert_eq!(l.recomputes(), base + 1, "chain and trades in one frame");
    l.frame("BTC", T0 + 2);
    assert_eq!(l.recomputes(), base + 1, "nothing changed");
    l.set_expiries(Some(30.0));
    l.frame("BTC", T0 + 3);
    assert_eq!(l.recomputes(), base + 2);
    l.set_expiries(Some(30.0));
    l.frame("BTC", T0 + 4);
    assert_eq!(l.recomputes(), base + 2, "same filter again");
    // A trades answer with nothing new changes nothing.
    fetch_and_drain(&mut l, T0 + 30_000);
    assert_eq!(l.recomputes(), base + 2);
    src.push_trades(Ok(page(
        vec![
            trade("c", T0 + 1_000, true, true, false),
            trade("d", T0 + 2_000, false, true, true),
        ],
        false,
    )));
    fetch_and_drain(&mut l, T0 + 60_000);
    assert_eq!(
        l.recomputes(),
        base + 3,
        "new chain and new trades in one frame"
    );
    let flow = l.data().flow.as_ref().unwrap();
    assert_eq!((flow.trades, flow.block_trades), (2, 1));
    assert_eq!(flow.net.put_net_usd, 1_000.0);
    l.set_blocks(false);
    l.frame("BTC", T0 + 60_002);
    assert_eq!(l.recomputes(), base + 4);
    let flow = l.data().flow.as_ref().unwrap();
    assert_eq!(flow.net.put_net_usd, 0.0, "the block trade is left out");
    assert_eq!(flow.net.trades_used, 1);
}

#[test]
fn derived_chain_data_uses_the_exchange_time() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    // A local clock a year ahead must not expire the options.
    l.frame("BTC", T0 + 365 * DAY_MS);
    l.frame("BTC", T0 + 365 * DAY_MS + 1);
    let c = l.data().chain.as_ref().unwrap();
    assert_eq!(c.time_ms, T0);
    assert_eq!(c.totals.rows_used, 10);
    assert_eq!((c.options, c.chain_skipped), (10, 2));
    assert_eq!(c.strikes.len(), 5);
    // Equal call and put open interest at every strike: net gamma is zero
    // everywhere, so there is no flip.
    assert_eq!(c.totals.net_gex_usd_per_1pct, 0.0);
    assert_eq!(c.flip, None);
}

// ------------------------------------------------------------ refresh

#[test]
fn refresh_waits_for_a_job_in_flight_and_for_5_s() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    fetch_and_drain(&mut l, T0);
    assert!(!l.refresh(T0 + 4_999), "the last fetch began under 5 s ago");
    l.frame("BTC", T0 + 4_999);
    assert_eq!(src.chain_calls().len(), 1);
    assert!(l.refresh(T0 + 5_000));
    l.frame("BTC", T0 + 5_000);
    assert_eq!((src.chain_calls().len(), src.trade_calls().len()), (2, 2));

    let (mut h, runner) = held_link(&src);
    h.frame("BTC", T0);
    assert!(!h.refresh(T0 + 60_000), "both jobs are in flight");
    assert_eq!(runner.held(), 2);
}

// ------------------------------------------------------------ gaps and reach

#[test]
fn a_later_partial_bybit_answer_moves_the_line_start_past_the_gap() {
    let src = FakeSource::new();
    let early = DAY0 + 300_000;
    src.push_trades(Ok(page(vec![trade("a", early, true, true, false)], false)));
    let mut l = inline_link(&src);
    fetch_and_drain(&mut l, DAY0 + 360_000);
    assert_eq!(l.data().flow.as_ref().unwrap().from_ms, DAY0, "a full day");
    // Hours later Bybit's latest 1,000 no longer reach back: a gap.
    let after_gap = T0 + 5 * 3_600_000;
    src.push_trades(Ok(page(
        vec![trade("b", after_gap, true, true, false)],
        true,
    )));
    fetch_and_drain(&mut l, after_gap + 1_000);
    // The next answer is complete again; the gap stays.
    fetch_and_drain(&mut l, after_gap + 31_000);
    let flow = l.data().flow.as_ref().unwrap();
    assert_eq!(flow.from_ms, after_gap, "the line starts after the gap");
    assert_eq!(flow.gap_before_ms, Some(after_gap));
    assert_eq!(flow.trades, 1, "only trades after the gap are counted");
    assert_eq!(flow.net.call_net_usd, 1_000.0);
}

#[test]
fn a_later_partial_deribit_answer_is_unfinished_not_a_gap() {
    let src = FakeSource::new();
    src.push_trades(Ok(page(
        vec![trade("a", DAY0 + 300_000, true, true, false)],
        false,
    )));
    let mut l = inline_link(&src);
    l.set_venue(Venue::Deribit);
    fetch_and_drain(&mut l, DAY0 + 360_000);
    src.push_trades(Ok(page(
        vec![trade("b", DAY0 + 400_000, true, true, false)],
        true,
    )));
    fetch_and_drain(&mut l, DAY0 + 400_000);
    let flow = l.data().flow.as_ref().unwrap();
    assert_eq!((flow.from_ms, flow.gap_before_ms), (DAY0, None));
    assert!(flow.partial);
}

#[test]
fn the_next_trades_request_starts_where_the_pages_reached() {
    let src = FakeSource::new();
    let reached = T0 - 60_000;
    src.push_trades_reached(
        page(vec![trade("a", DAY0 + 1_000, true, true, false)], true),
        reached,
    );
    // No trade of this coin at all, but the pages of other coins went on.
    src.push_trades_reached(page(Vec::new(), true), reached + 30_000);
    let mut l = inline_link(&src);
    l.set_venue(Venue::Deribit);
    fetch_and_drain(&mut l, T0);
    l.frame("BTC", T0 + 30_000);
    l.frame("BTC", T0 + 60_001);
    let calls = src.trade_calls();
    assert_eq!(calls[1].since_ms, reached);
    assert_eq!(calls[2].since_ms, reached + 30_000);
}

#[test]
fn the_deribit_pager_reports_the_newest_row_of_any_coin() {
    use kronos_options::deribit::RawPage;
    let raw = |times: Vec<i64>, has_more: bool| RawPage {
        trades: vec![("BTC".to_string(), trade("x", times[0], true, true, false))],
        skipped: Vec::new(),
        times,
        has_more,
    };
    let mut pages = VecDeque::from([raw(vec![10, 20], true), raw(vec![20, 35], true)]);
    let got = deribit_pages_with_reach(
        "SOL",
        10,
        1_000,
        2,
        |_| Ok(pages.pop_front().unwrap()),
        || {},
    )
    .unwrap();
    assert_eq!(got.reached_ms, Some(35));
    assert!(got.page.trades.is_empty(), "other coins are left out");
    assert!(got.page.partial, "the page cap was hit");
}

// ------------------------------------------------------------ guards

#[test]
fn a_coin_without_options_fetches_no_trades() {
    let src = FakeSource::new();
    for _ in 0..20 {
        src.push_chain(Err(NOT_LISTED.into()));
    }
    let mut l = inline_link(&src);
    fetch_and_drain(&mut l, T0);
    for k in 1..=20 {
        l.frame("BTC", T0 + k * 30_000);
    }
    assert_eq!(
        src.trade_calls().len(),
        1,
        "only the one sent with the first chain"
    );
    assert!(l.not_listed());
}

#[test]
fn a_panicking_fetch_becomes_an_error_answer() {
    struct PanicSource;
    impl Source for PanicSource {
        fn chain(&self, _: Venue, _: &str) -> Result<Chain, String> {
            panic!("boom")
        }
        fn trades(
            &self,
            _: Venue,
            _: &str,
            _: i64,
            _: i64,
            _: usize,
        ) -> Result<TradesAnswer, String> {
            panic!("boom")
        }
    }
    let mut l = OptionsLink::new(Arc::new(PanicSource), Box::new(InlineRunner));
    l.frame("BTC", T0);
    l.frame("BTC", T0 + 1);
    for st in [l.chain_status(), l.trades_status()] {
        assert_eq!(
            st.last_error.as_deref(),
            Some("the fetch stopped unexpectedly")
        );
        assert_eq!(st.in_flight_since_ms, None);
        assert_eq!(st.next_due_ms, Some(T0 + 1 + 60_000));
    }
}

#[test]
fn three_stale_jobs_block_a_fourth_until_one_answers() {
    let src = FakeSource::new();
    let (mut l, runner) = held_link(&src);
    for (k, coin) in ["BTC", "ETH", "SOL"].into_iter().enumerate() {
        l.frame(coin, T0 + k as i64);
    }
    assert_eq!(runner.held(), 6);
    l.frame("XRP", T0 + 3);
    assert_eq!(runner.held(), 6, "MAX_OUTSTANDING of each kind are running");
    runner.run_newest_first();
    l.frame("XRP", T0 + 4);
    assert_eq!(runner.held(), 2, "the old answers are dropped, XRP starts");
    assert!(l.chain().is_none());
}

#[test]
fn refresh_waits_out_an_error_backoff() {
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    src.push_chain(Err("timeout".into()));
    fetch_and_drain(&mut l, T0);
    assert!(l.refresh(T0 + 10_000), "the trades job may refresh");
    l.frame("BTC", T0 + 10_000);
    assert_eq!(
        src.chain_calls().len(),
        1,
        "the chain waits for its backoff"
    );
    assert_eq!(src.trade_calls().len(), 2);
    assert_eq!(l.chain_status().next_due_ms, Some(T0 + 1 + 60_000));
}

#[test]
fn a_bybit_403_waits_10_minutes_for_both_jobs() {
    let forbidden = OptionsError::Http("status 403: Forbidden".into()).to_string();
    assert_eq!(min_wait_ms(Venue::Bybit, &forbidden), BYBIT_BAN_MS);
    assert_eq!(min_wait_ms(Venue::Deribit, &forbidden), 0);
    assert_eq!(min_wait_ms(Venue::Bybit, "timeout"), 0);
    let src = FakeSource::new();
    let mut l = inline_link(&src);
    src.push_chain(Err(forbidden));
    fetch_and_drain(&mut l, T0);
    assert_eq!(l.chain_status().next_due_ms, Some(T0 + 1 + 600_000));
    for k in 1..20 {
        let t = T0 + k * 30_000;
        assert!(!l.refresh(t), "no refresh during the ban");
        l.frame("BTC", t);
    }
    assert_eq!((src.chain_calls().len(), src.trade_calls().len()), (1, 1));
    l.frame("BTC", T0 + 1 + 600_000);
    assert_eq!((src.chain_calls().len(), src.trade_calls().len()), (2, 2));
}

#[path = "options_link_gex_tests.rs"]
mod gex;
