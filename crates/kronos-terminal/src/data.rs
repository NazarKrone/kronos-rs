// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Market data from Hyperliquid's public info endpoint (no key needed), with a
//! local cache so the terminal still opens offline. Runs on a worker thread.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, anyhow, bail};
use kronos_core::{Bar, validate_series};
use serde::{Deserialize, Serialize};

const INFO_URL: &str = "https://api.hyperliquid.xyz/info";
/// Candles asked for per load. The info endpoint returns up to 5000 per request,
/// which is enough history for a backtest to mean something.
const HISTORY_CANDLES: i64 = 5_000;
/// Candles asked for by a routine poll of a market that is already in memory.
const POLL_CANDLES: i64 = 500;

pub const INTERVALS: [&str; 7] = ["1m", "5m", "15m", "1h", "4h", "1d", "1w"];

pub fn interval_ms(interval: &str) -> Option<i64> {
    let m = 60_000;
    Some(match interval {
        "1m" => m,
        "3m" => 3 * m,
        "5m" => 5 * m,
        "15m" => 15 * m,
        "30m" => 30 * m,
        "1h" => 60 * m,
        "2h" => 120 * m,
        "4h" => 240 * m,
        "8h" => 480 * m,
        "12h" => 720 * m,
        "1d" => 1_440 * m,
        "1w" => 10_080 * m,
        _ => return None,
    })
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Market context from `metaAndAssetCtxs`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AssetCtx {
    pub sz_decimals: u32,
    pub max_leverage: u32,
    pub mark_px: f64,
    pub prev_day_px: f64,
    pub funding_hourly: f64,
    pub open_interest: f64,
    pub day_notional_volume: f64,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    /// Closed candles only. The still-forming candle is kept apart so no signal reads it.
    pub bars: Vec<Bar>,
    pub forming: Option<Bar>,
    pub ctx: Option<AssetCtx>,
    pub fetched_ms: i64,
    pub from_cache: bool,
    /// Set when the live request failed and cache was used instead.
    pub warning: Option<String>,
}

#[derive(Deserialize)]
struct HlCandle {
    t: i64,
    #[serde(rename = "T")]
    close_t: i64,
    o: String,
    h: String,
    l: String,
    c: String,
    v: String,
}

fn num(s: &str) -> Result<f64> {
    s.parse::<f64>()
        .with_context(|| format!("not a number: {s}"))
}

/// A stalled socket must never freeze the feed, so every request has a hard limit.
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

fn post(body: &serde_json::Value) -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .into();
    let mut resp = agent
        .post(INFO_URL)
        .header("Content-Type", "application/json")
        .send(body.to_string())
        .map_err(|e| anyhow!("request failed: {e}"))?;
    resp.body_mut()
        .read_to_string()
        .map_err(|e| anyhow!("reading response: {e}"))
}

fn fetch_candles(coin: &str, interval: &str) -> Result<(Vec<Bar>, Option<Bar>)> {
    fetch_candles_n(coin, interval, HISTORY_CANDLES)
}

/// Newest `count` candles: closed ones plus the still-forming one, if any.
fn fetch_candles_n(coin: &str, interval: &str, count: i64) -> Result<(Vec<Bar>, Option<Bar>)> {
    let step = interval_ms(interval).ok_or_else(|| anyhow!("unknown interval {interval}"))?;
    let end = now_ms();
    let start = end - step * count;
    let body = serde_json::json!({
        "type": "candleSnapshot",
        "req": { "coin": coin, "interval": interval, "startTime": start, "endTime": end }
    });
    let raw: Vec<HlCandle> =
        serde_json::from_str(&post(&body)?).context("candle response shape changed")?;
    if raw.is_empty() {
        bail!("no candles for {coin} {interval}; check the coin name");
    }
    let mut bars = Vec::with_capacity(raw.len());
    let mut forming = None;
    let last = raw.len() - 1;
    for (k, c) in raw.iter().enumerate() {
        let bar = Bar::ohlcv(
            c.t,
            num(&c.o)?,
            num(&c.h)?,
            num(&c.l)?,
            num(&c.c)?,
            num(&c.v)?,
        );
        // Only the newest candle can still be open. Half a bar of slack covers a
        // local clock that runs ahead of the exchange.
        if k == last && c.close_t >= end - step / 2 {
            forming = Some(bar);
        } else {
            bars.push(bar);
        }
    }
    validate_series(&bars).map_err(|e| anyhow!("bad candle data: {e}"))?;
    Ok((bars, forming))
}

fn fetch_ctx(coin: &str) -> Result<AssetCtx> {
    let v: serde_json::Value =
        serde_json::from_str(&post(&serde_json::json!({ "type": "metaAndAssetCtxs" }))?)?;
    let universe = v[0]["universe"]
        .as_array()
        .ok_or_else(|| anyhow!("meta missing universe"))?;
    let ctxs = v[1]
        .as_array()
        .ok_or_else(|| anyhow!("missing asset contexts"))?;
    let i = universe
        .iter()
        .position(|u| u["name"] == coin)
        .ok_or_else(|| anyhow!("{coin} not listed"))?;
    let (u, c) = (
        &universe[i],
        ctxs.get(i)
            .ok_or_else(|| anyhow!("asset contexts shorter than universe"))?,
    );
    let f = |key: &str| {
        c[key]
            .as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(f64::NAN)
    };
    Ok(AssetCtx {
        sz_decimals: u["szDecimals"].as_u64().unwrap_or(0) as u32,
        max_leverage: u["maxLeverage"].as_u64().unwrap_or(0) as u32,
        mark_px: f("markPx"),
        prev_day_px: f("prevDayPx"),
        funding_hourly: f("funding"),
        open_interest: f("openInterest"),
        day_notional_volume: f("dayNtlVlm"),
    })
}

/// The user's home folder: HOME, or USERPROFILE where HOME is not set (Windows).
fn home_dir(
    home: Option<std::ffi::OsString>,
    userprofile: Option<std::ffi::OsString>,
) -> Option<std::ffi::OsString> {
    home.filter(|h| !h.is_empty())
        .or(userprofile.filter(|h| !h.is_empty()))
}

/// The folder the candle cache and the recorded order flow live in.
pub fn cache_dir() -> Option<PathBuf> {
    let home = home_dir(std::env::var_os("HOME"), std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".cache/kronos-terminal"))
}

/// A coin name safe to use in a file name. Distinct coins map to distinct names:
/// other characters become their hex code.
pub fn safe_coin(coin: &str) -> String {
    coin.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_string()
            } else {
                format!("_{:x}", c as u32)
            }
        })
        .collect()
}

fn cache_path(coin: &str, interval: &str) -> Option<PathBuf> {
    Some(cache_dir()?.join(format!("{}-{interval}.json", safe_coin(coin))))
}

#[derive(Serialize, Deserialize)]
struct CacheFile {
    fetched_ms: i64,
    bars: Vec<Bar>,
    ctx: Option<AssetCtx>,
}

fn save_cache(coin: &str, interval: &str, snap: &Snapshot) {
    let Some(path) = cache_path(coin, interval) else {
        return;
    };
    let file = CacheFile {
        fetched_ms: snap.fetched_ms,
        bars: snap.bars.clone(),
        ctx: snap.ctx.clone(),
    };
    let write = || -> Result<()> {
        std::fs::create_dir_all(path.parent().context("cache dir")?)?;
        std::fs::write(&path, serde_json::to_vec(&file)?)?;
        Ok(())
    };
    if let Err(e) = write() {
        eprintln!("kronos: could not write cache {}: {e}", path.display());
    }
}

fn load_cache(coin: &str, interval: &str) -> Result<Snapshot> {
    let path = cache_path(coin, interval).context("no HOME")?;
    let file: CacheFile = serde_json::from_slice(&std::fs::read(&path)?)?;
    validate_series(&file.bars).map_err(|e| anyhow!("cache is corrupt: {e}"))?;
    Ok(Snapshot {
        bars: file.bars,
        forming: None,
        ctx: file.ctx,
        fetched_ms: file.fetched_ms,
        from_cache: true,
        warning: None,
    })
}

/// Live first, cache second. The error names both failures.
pub fn load(coin: &str, interval: &str) -> Result<Snapshot, String> {
    match fetch_candles(coin, interval) {
        Ok((bars, forming)) => {
            let ctx = fetch_ctx(coin)
                .map_err(|e| eprintln!("kronos: market context unavailable: {e}"))
                .ok();
            let snap = Snapshot {
                bars,
                forming,
                ctx,
                fetched_ms: now_ms(),
                from_cache: false,
                warning: None,
            };
            save_cache(coin, interval, &snap);
            Ok(snap)
        }
        Err(live) => match load_cache(coin, interval) {
            Ok(mut snap) => {
                snap.warning = Some(format!(
                    "{coin} {interval}: live data failed ({live}); showing cached candles"
                ));
                Ok(snap)
            }
            Err(cache) => Err(format!("live: {live}. cache: {cache}")),
        },
    }
}

/// Joins refreshed candles onto the history in memory: old bars strictly before
/// the first refreshed bar, then the refreshed bars. Returns `None` when the
/// two do not overlap or touch (a gap, or nothing refreshed), which means the
/// caller must reload the full history.
pub fn merge_bars(old: &[Bar], fresh: &[Bar], step_ms: i64) -> Option<Vec<Bar>> {
    let first = fresh.first()?;
    if let Some(last_old) = old.last()
        && first.t_ms > last_old.t_ms + step_ms
    {
        return None;
    }
    let keep = old.partition_point(|b| b.t_ms < first.t_ms);
    let mut out = Vec::with_capacity(keep + fresh.len());
    out.extend_from_slice(&old[..keep]);
    out.extend_from_slice(fresh);
    Some(out)
}

/// Keeps the newest `cap` bars, so merged history does not grow for as long as
/// a market stays open.
pub fn cap_history(bars: Vec<Bar>, cap: usize) -> Vec<Bar> {
    let cut = bars.len().saturating_sub(cap);
    if cut == 0 { bars } else { bars[cut..].to_vec() }
}

/// The closed candles a poll may extend, or `None` when the next load must be
/// a full one (nothing in memory yet, or what is there came from the cache).
pub fn prior_history(snap: Option<&Snapshot>) -> Option<Vec<Bar>> {
    snap.filter(|s| !s.from_cache && !s.bars.is_empty())
        .map(|s| s.bars.clone())
}

/// Fetches only the newest candles and merges them into `prior`. Falls back to
/// a full load when the merge is not possible or the request fails.
pub fn load_incremental(coin: &str, interval: &str, prior: &[Bar]) -> Result<Snapshot, String> {
    let merged = interval_ms(interval).and_then(|step| {
        let (fresh, forming) = fetch_candles_n(coin, interval, POLL_CANDLES)
            .map_err(|e| eprintln!("kronos: poll failed: {e}"))
            .ok()?;
        let bars = cap_history(merge_bars(prior, &fresh, step)?, HISTORY_CANDLES as usize);
        validate_series(&bars).ok()?;
        Some((bars, forming))
    });
    let Some((bars, forming)) = merged else {
        return load(coin, interval);
    };
    let ctx = fetch_ctx(coin)
        .map_err(|e| eprintln!("kronos: market context unavailable: {e}"))
        .ok();
    let snap = Snapshot {
        bars,
        forming,
        ctx,
        fetched_ms: now_ms(),
        from_cache: false,
        warning: None,
    };
    save_cache(coin, interval, &snap);
    Ok(snap)
}

/// Like `spawn_load`, but extends `prior` instead of downloading everything.
pub fn spawn_poll(
    coin: String,
    interval: String,
    prior: Vec<Bar>,
    notify: impl FnOnce() + Send + 'static,
) -> Receiver<Result<Snapshot, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(load_incremental(&coin, &interval, &prior));
        notify();
    });
    rx
}

/// Coin name as the exchange spells it. A preset's coin is used as written. A
/// typed coin is upper-cased only when it has no uppercase letter at all, so
/// "btc" becomes "BTC" and "kPEPE" stays "kPEPE".
pub fn coin_name(raw: &str, typed: bool) -> String {
    let c = raw.trim();
    if typed && !c.chars().any(char::is_uppercase) {
        c.to_uppercase()
    } else {
        c.to_string()
    }
}

/// Starts a background load. `notify` runs when the result is ready (used to wake the UI).
pub fn spawn_load(
    coin: String,
    interval: String,
    notify: impl FnOnce() + Send + 'static,
) -> Receiver<Result<Snapshot, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(load(&coin, &interval));
        notify();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_table() {
        assert_eq!(interval_ms("1m"), Some(60_000));
        assert_eq!(interval_ms("4h"), Some(14_400_000));
        assert_eq!(interval_ms("2m"), None);
        assert!(INTERVALS.iter().all(|i| interval_ms(i).is_some()));
    }

    #[test]
    fn the_home_folder_falls_back_to_the_windows_variable() {
        use std::ffi::OsString;
        let v = |s: &str| Some(OsString::from(s));
        assert_eq!(home_dir(v("/home/u"), v("C:\\Users\\u")), v("/home/u"));
        assert_eq!(home_dir(None, v("C:\\Users\\u")), v("C:\\Users\\u"));
        assert_eq!(
            home_dir(v(""), v("C:\\Users\\u")),
            v("C:\\Users\\u"),
            "an empty HOME does not count"
        );
        assert_eq!(home_dir(None, None), None);
    }

    #[test]
    fn cache_path_strips_odd_characters() {
        let p = cache_path("../BTC", "1m").unwrap();
        assert!(p.ends_with("_2e_2e_2fBTC-1m.json"));
        assert_ne!(cache_path("B-TC", "1m"), cache_path("BTC", "1m"));
    }

    fn bar(t: i64, c: f64) -> Bar {
        Bar::ohlcv(t, c, c + 1.0, c - 0.5, c, 1.0)
    }

    fn run(t0: i64, n: i64, c: f64) -> Vec<Bar> {
        (0..n).map(|k| bar(t0 + k * M, c)).collect()
    }

    const M: i64 = 60_000;
    const T0: i64 = 1_764_000_000_000;

    #[test]
    fn merge_overlap_replaces_from_first_fresh_bar() {
        let old = run(T0, 10, 1.0);
        let fresh = run(T0 + 8 * M, 4, 2.0);
        let out = merge_bars(&old, &fresh, M).unwrap();
        assert_eq!(out.len(), 12);
        assert_eq!(out[7].close, 1.0);
        assert_eq!(out[8].close, 2.0);
        assert_eq!(out[11].t_ms, T0 + 11 * M);
    }

    #[test]
    fn merge_exact_continuation_appends() {
        let old = run(T0, 5, 1.0);
        let fresh = run(T0 + 5 * M, 3, 2.0);
        let out = merge_bars(&old, &fresh, M).unwrap();
        assert_eq!(out.len(), 8);
        assert!(validate_series(&out).is_ok());
    }

    #[test]
    fn merge_gap_asks_for_full_reload() {
        let old = run(T0, 5, 1.0);
        let fresh = run(T0 + 7 * M, 3, 2.0);
        assert!(merge_bars(&old, &fresh, M).is_none());
    }

    #[test]
    fn merge_identical_data_is_unchanged() {
        let old = run(T0, 6, 1.0);
        assert_eq!(merge_bars(&old, &old, M).unwrap(), old);
    }

    #[test]
    fn merge_fresh_covering_all_old_returns_fresh() {
        let old = run(T0 + 5 * M, 3, 1.0);
        let fresh = run(T0, 20, 2.0);
        assert_eq!(merge_bars(&old, &fresh, M).unwrap(), fresh);
    }

    #[test]
    fn merge_empty_inputs() {
        let some = run(T0, 3, 1.0);
        assert_eq!(merge_bars(&[], &some, M).unwrap(), some);
        assert!(merge_bars(&some, &[], M).is_none());
        assert!(merge_bars(&[], &[], M).is_none());
    }

    #[test]
    fn merged_history_is_capped_to_the_newest_bars() {
        let old: Vec<Bar> = (0..10)
            .map(|i| Bar::ohlcv(i * M, 1.0, 1.0, 1.0, 1.0, 1.0))
            .collect();
        let capped = cap_history(old.clone(), 4);
        assert_eq!(capped.len(), 4);
        assert_eq!(capped[0].t_ms, 6 * M);
        assert_eq!(capped[3].t_ms, 9 * M);
        assert_eq!(cap_history(old.clone(), 10), old);
        assert_eq!(cap_history(old.clone(), 50), old);
    }

    #[test]
    fn only_a_live_snapshot_is_extended() {
        let mut s = Snapshot {
            bars: run(T0, 3, 1.0),
            forming: None,
            ctx: None,
            fetched_ms: 0,
            from_cache: false,
            warning: None,
        };
        assert_eq!(prior_history(Some(&s)).map(|b| b.len()), Some(3));
        s.from_cache = true;
        assert!(prior_history(Some(&s)).is_none());
        assert!(prior_history(None).is_none());
    }

    #[test]
    fn coin_names() {
        assert_eq!(coin_name(" btc ", true), "BTC");
        assert_eq!(coin_name("kPEPE", true), "kPEPE");
        assert_eq!(coin_name("kbonk", true), "KBONK");
        assert_eq!(coin_name(" kBONK ", false), "kBONK");
        assert_eq!(coin_name("btc", false), "btc");
    }
}
