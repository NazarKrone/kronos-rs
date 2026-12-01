// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Where the Options page gets its data: the `Source` and `Runner` seams,
//! their live implementations (the public Bybit and Deribit endpoints on a
//! detached thread) and the rule for how long to stay away after an error.
//! Nothing here is called on the UI thread.

use kronos_options::deribit::{self, RawPage};
use kronos_options::fetch::{check_coin, collect_deribit_pages, deribit_trades_url, get};
use kronos_options::{Chain, OptionsError, TradePage, Venue, fetch_chain, fetch_trades};

/// The error text a `Source` returns when the exchange lists no options for
/// the coin, or the coin name cannot be an option coin.
pub const NOT_LISTED: &str = "no options listed";
/// Wait after Bybit answers HTTP 403, ms: it rate limits the IP and asks for
/// a pause of at least 10 minutes.
pub const BYBIT_BAN_MS: i64 = 600_000;

/// A unit of background work.
pub type Job = Box<dyn FnOnce() + Send>;

/// A trades answer and how far the exchange's pages reached.
#[derive(Clone, Debug, PartialEq)]
pub struct TradesAnswer {
    pub page: TradePage,
    /// Newest exchange time on the pages read, trades of every coin
    /// included, ms. Deribit pages all USDC coins together, so for a coin
    /// that trades rarely this runs far ahead of its own newest trade.
    /// `None` when not known.
    pub reached_ms: Option<i64>,
}

/// Where option data comes from.
pub trait Source: Send + Sync + 'static {
    /// The chain snapshot. `Err(NOT_LISTED)` when the exchange lists nothing.
    fn chain(&self, venue: Venue, coin: &str) -> Result<Chain, String>;
    /// Trades from `since_ms` to `now_ms`, at most `max_pages` requests.
    fn trades(
        &self,
        venue: Venue,
        coin: &str,
        since_ms: i64,
        now_ms: i64,
        max_pages: usize,
    ) -> Result<TradesAnswer, String>;
}

/// Runs a job somewhere. `Err` when it could not be started.
pub trait Runner: 'static {
    fn run(&self, job: Job) -> Result<(), String>;
}

/// The public Bybit and Deribit endpoints through `kronos_options::fetch`.
pub struct LiveSource;

impl Source for LiveSource {
    fn chain(&self, venue: Venue, coin: &str) -> Result<Chain, String> {
        fetch_chain(venue, coin).map_err(|e| match e {
            OptionsError::NoRows(_) | OptionsError::BadCoin(_) => NOT_LISTED.to_string(),
            other => other.to_string(),
        })
    }

    fn trades(
        &self,
        venue: Venue,
        coin: &str,
        since_ms: i64,
        now_ms: i64,
        max_pages: usize,
    ) -> Result<TradesAnswer, String> {
        let answer = match venue {
            Venue::Bybit => {
                fetch_trades(venue, coin, since_ms, now_ms, max_pages).map(|page| TradesAnswer {
                    page,
                    reached_ms: None,
                })
            }
            Venue::Deribit => live_deribit_trades(coin, since_ms, now_ms, max_pages),
        };
        answer.map_err(|e| e.to_string())
    }
}

/// Deribit trades through the engine's pager, with how far it read.
fn live_deribit_trades(
    coin: &str,
    since_ms: i64,
    now_ms: i64,
    max_pages: usize,
) -> kronos_options::Result<TradesAnswer> {
    let coin = check_coin(coin)?;
    let get_page = |start: i64| -> kronos_options::Result<RawPage> {
        deribit::parse_trade_page(&get(&deribit_trades_url(&coin, start, now_ms)?)?)
    };
    let pause = || std::thread::sleep(kronos_options::fetch::PAGE_PAUSE);
    deribit_pages_with_reach(&coin, since_ms, now_ms, max_pages, get_page, pause)
}

/// `kronos_options::fetch::collect_deribit_pages` that also reports the
/// newest row time on the pages read, of any coin, as `reached_ms`.
pub fn deribit_pages_with_reach(
    coin: &str,
    since_ms: i64,
    now_ms: i64,
    max_pages: usize,
    mut get_page: impl FnMut(i64) -> kronos_options::Result<RawPage>,
    pause: impl FnMut(),
) -> kronos_options::Result<TradesAnswer> {
    let mut reached_ms: Option<i64> = None;
    let read = |start: i64| {
        let raw = get_page(start)?;
        reached_ms = reached_ms.max(raw.times.iter().copied().max());
        Ok(raw)
    };
    let page = collect_deribit_pages(coin, since_ms, now_ms, max_pages, read, pause)?;
    Ok(TradesAnswer { page, reached_ms })
}

/// The least wait after `error`, ms: `BYBIT_BAN_MS` after a Bybit 403, else 0.
pub fn min_wait_ms(venue: Venue, error: &str) -> i64 {
    // `OptionsError::Http` of a 403 status reads "http: status 403: ...".
    if venue == Venue::Bybit && error.starts_with("http: status 403") {
        BYBIT_BAN_MS
    } else {
        0
    }
}

/// Runs each job on its own detached thread.
pub struct ThreadRunner;

impl Runner for ThreadRunner {
    fn run(&self, job: Job) -> Result<(), String> {
        std::thread::Builder::new()
            .name("options-fetch".into())
            .spawn(job)
            .map(|_| ())
            .map_err(|e| format!("could not start a fetch: {e}"))
    }
}
