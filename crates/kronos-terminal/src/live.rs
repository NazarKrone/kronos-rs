// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Live market feed over Hyperliquid's public WebSocket (wss://api.hyperliquid.xyz/ws).
//! Subscribes to the candle, trades and best bid / offer streams for one coin and
//! interval, and pushes parsed messages to the UI thread. Reconnects with backoff
//! and pings every 30 s (the server drops connections idle for 60 s).
//!
//! The REST loader in `data` still provides the candle history; this feed keeps the
//! forming candle current tick by tick and closes candles the moment the next one opens.

use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use kronos_core::Bar;
use serde::Deserialize;
use tungstenite::{Message, WebSocket, stream::MaybeTlsStream};

use crate::data::now_ms;

const WS_URL: &str = "wss://api.hyperliquid.xyz/ws";
const PING_EVERY: Duration = Duration::from_secs(30);
/// How long a blocking read waits before we check the stop flag and the ping timer.
const READ_SLICE: Duration = Duration::from_millis(250);
/// No frame of any kind for this long means the link is dead (a pong comes every
/// 30 s), even when the socket never reported an error.
const IDLE_LIMIT: Duration = Duration::from_secs(75);
const MIN_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// A session connected at least this long resets the backoff to its minimum.
const STABLE_SESSION: Duration = Duration::from_secs(10);

// The recorder's silence limit sits between the two: a live socket answers a
// ping (sent at most one read slice late, 5 s allowed for the round trip)
// before the recorder gives up on it, and the recorder gives up before the
// socket is replaced.
const _: () = {
    let ping_ms = PING_EVERY.as_millis() + READ_SLICE.as_millis() + 5_000;
    assert!(ping_ms < crate::flow::SILENCE_MS as u128);
    assert!((crate::flow::SILENCE_MS as u128) < IDLE_LIMIT.as_millis());
};

/// One message from the feed. Every message the socket thread reads carries
/// `recv_ms`: this computer's clock at the moment the frame was read. Exchange
/// times (`time_ms`) come from the frame itself; the two are never compared by
/// the order flow recorder.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveMsg {
    /// Socket up and subscribe frames written.
    Connected {
        recv_ms: i64,
    },
    /// The server confirmed the trades subscription of the feed's coin.
    TradesAck {
        recv_ms: i64,
    },
    /// A pong or another subscription answer: the socket is alive.
    Alive {
        recv_ms: i64,
    },
    /// Latest state of a candle (forming or just finished).
    Candle {
        recv_ms: i64,
        bar: Bar,
    },
    /// One trades frame, trades in arrival order. `backlog` marks the first
    /// frame of a connection, which holds recent past trades; it only keeps
    /// them out of the feed lag shown on the tape.
    Trades {
        recv_ms: i64,
        backlog: bool,
        trades: Vec<LiveTrade>,
    },
    Bbo {
        recv_ms: i64,
        /// Exchange time of the quote.
        time_ms: i64,
        bid: Option<f64>,
        ask: Option<f64>,
    },
    Disconnected(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveTrade {
    pub px: f64,
    pub sz: f64,
    /// The buyer was the taker (side "B").
    pub buy: bool,
    /// Exchange time.
    pub time_ms: i64,
}

#[derive(Deserialize)]
struct WsCandle {
    t: i64,
    o: String,
    h: String,
    l: String,
    c: String,
    v: String,
}

#[derive(Deserialize)]
struct WsTrade {
    coin: String,
    side: String,
    px: String,
    sz: String,
    time: i64,
}

#[derive(Deserialize)]
struct WsLevel {
    px: String,
}

#[derive(Deserialize)]
struct WsBbo {
    coin: String,
    time: i64,
    bbo: (Option<WsLevel>, Option<WsLevel>),
}

#[derive(Deserialize)]
struct WsAck {
    method: String,
    subscription: WsSub,
}

#[derive(Deserialize)]
struct WsSub {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    coin: String,
}

fn f(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|x| x.is_finite())
}

fn candle(c: &WsCandle) -> Option<Bar> {
    let bar = Bar::ohlcv(c.t, f(&c.o)?, f(&c.h)?, f(&c.l)?, f(&c.c)?, f(&c.v)?);
    bar.validate(0).ok().map(|_| bar)
}

fn candles(data: serde_json::Value) -> Vec<Bar> {
    // The docs type this as Candle[]; the server sends one object. Accept both.
    let list: Vec<WsCandle> = if data.is_array() {
        serde_json::from_value(data).unwrap_or_default()
    } else {
        serde_json::from_value(data)
            .map(|c| vec![c])
            .unwrap_or_default()
    };
    list.iter().filter_map(candle).collect()
}

fn trade(t: &WsTrade) -> Option<LiveTrade> {
    let buy = match t.side.as_str() {
        "B" => true,
        "A" => false,
        _ => return None,
    };
    let (px, sz) = (f(&t.px)?, f(&t.sz)?);
    (px > 0.0 && sz >= 0.0).then_some(LiveTrade {
        px,
        sz,
        buy,
        time_ms: t.time,
    })
}

/// The trades of `coin` in a frame, or None when the frame holds only trades
/// of other coins. An empty frame (the backlog of a coin with no recent
/// trades) is an empty list: the recorder must see the backlog pass. Err when
/// any trade cannot be read: the frame's volume would be incomplete.
fn trades(data: serde_json::Value, coin: &str) -> Result<Option<Vec<LiveTrade>>, String> {
    let list: Vec<WsTrade> =
        serde_json::from_value(data).map_err(|e| format!("unreadable trades frame: {e}"))?;
    let ours: Vec<LiveTrade> = list
        .iter()
        .filter(|t| t.coin == coin)
        .map(|t| trade(t).ok_or_else(|| "unreadable trade in a trades frame".to_string()))
        .collect::<Result<_, _>>()?;
    Ok((list.is_empty() || !ours.is_empty()).then_some(ours))
}

fn bbo(data: serde_json::Value, coin: &str, recv_ms: i64) -> Option<LiveMsg> {
    let b = serde_json::from_value::<WsBbo>(data).ok()?;
    (b.coin == coin).then(|| LiveMsg::Bbo {
        recv_ms,
        time_ms: b.time,
        bid: b.bbo.0.and_then(|l| f(&l.px)),
        ask: b.bbo.1.and_then(|l| f(&l.px)),
    })
}

/// A subscription answer: the trades ack of `coin`, or plain proof of life.
fn answer(data: serde_json::Value, coin: &str, recv_ms: i64) -> LiveMsg {
    let ours = serde_json::from_value::<WsAck>(data).is_ok_and(|a| {
        a.method == "subscribe" && a.subscription.kind == "trades" && a.subscription.coin == coin
    });
    if ours {
        LiveMsg::TradesAck { recv_ms }
    } else {
        LiveMsg::Alive { recv_ms }
    }
}

/// Turns one text frame for `coin`, read at `recv_ms`, into messages. Unknown
/// channels and malformed candle or bbo data give nothing. Err only for a
/// trades frame that cannot be fully read.
pub fn parse(text: &str, recv_ms: i64, coin: &str) -> Result<Vec<LiveMsg>, String> {
    #[derive(Deserialize)]
    struct Frame {
        channel: String,
        #[serde(default)]
        data: serde_json::Value,
    }
    let Ok(frame) = serde_json::from_str::<Frame>(text) else {
        return Ok(Vec::new());
    };
    let msgs = match frame.channel.as_str() {
        "candle" => candles(frame.data)
            .into_iter()
            .map(|bar| LiveMsg::Candle { recv_ms, bar })
            .collect(),
        "trades" => trades(frame.data, coin)?
            .map(|trades| LiveMsg::Trades {
                recv_ms,
                backlog: false,
                trades,
            })
            .into_iter()
            .collect(),
        "bbo" => bbo(frame.data, coin, recv_ms).into_iter().collect(),
        "pong" => vec![LiveMsg::Alive { recv_ms }],
        "subscriptionResponse" => vec![answer(frame.data, coin, recv_ms)],
        _ => Vec::new(),
    };
    Ok(msgs)
}

fn subscriptions(coin: &str, interval: &str) -> [String; 3] {
    let sub = |s: serde_json::Value| {
        serde_json::json!({ "method": "subscribe", "subscription": s }).to_string()
    };
    [
        sub(serde_json::json!({ "type": "candle", "coin": coin, "interval": interval })),
        sub(serde_json::json!({ "type": "trades", "coin": coin })),
        sub(serde_json::json!({ "type": "bbo", "coin": coin })),
    ]
}

/// A running feed. Dropping it stops the worker thread.
pub struct LiveFeed {
    pub rx: Receiver<LiveMsg>,
    pub coin: String,
    pub interval: String,
    stop: Arc<AtomicBool>,
}

impl Drop for LiveFeed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// `wake(urgent)` asks the UI to repaint; urgent for candle updates, throttled otherwise.
pub fn spawn(coin: String, interval: String, wake: impl Fn(bool) + Send + 'static) -> LiveFeed {
    let (tx, rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let (c, i) = (coin.clone(), interval.clone());
    std::thread::spawn(move || run(&c, &i, &tx, &flag, &wake));
    LiveFeed {
        rx,
        coin,
        interval,
        stop,
    }
}

fn set_read_timeout(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>) -> std::io::Result<()> {
    let tcp = match ws.get_mut() {
        MaybeTlsStream::Plain(s) => s,
        MaybeTlsStream::Rustls(s) => s.get_mut(),
        _ => return Ok(()),
    };
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(READ_SLICE))
}

/// The wait before reconnecting and the backoff after it. A session that
/// stayed up for `STABLE_SESSION` was a working link, so the wait starts over.
fn backoff_after(current: Duration, up_for: Option<Duration>) -> (Duration, Duration) {
    let wait = if up_for.is_some_and(|d| d >= STABLE_SESSION) {
        MIN_BACKOFF
    } else {
        current
    };
    (wait, (wait * 2).min(MAX_BACKOFF))
}

fn run(coin: &str, interval: &str, tx: &Sender<LiveMsg>, stop: &AtomicBool, wake: &impl Fn(bool)) {
    let mut backoff = MIN_BACKOFF;
    while !stop.load(Ordering::Relaxed) {
        let end = match session(coin, interval, tx, stop, wake) {
            Ok(()) => return,
            Err(e) => e,
        };
        if tx.send(LiveMsg::Disconnected(end.why)).is_err() {
            return;
        }
        wake(true);
        let (wait, next) = backoff_after(backoff, end.up_for);
        backoff = next;
        let until = Instant::now() + wait;
        while Instant::now() < until {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Why a session ended, and how long it had been connected.
struct Ended {
    why: String,
    up_for: Option<Duration>,
}

/// One connection. Ok when asked to stop, Err when the link dies.
fn session(
    coin: &str,
    interval: &str,
    tx: &Sender<LiveMsg>,
    stop: &AtomicBool,
    wake: &impl Fn(bool),
) -> Result<(), Ended> {
    let down = |why: String| Ended { why, up_for: None };
    let (mut ws, _) = tungstenite::connect(WS_URL).map_err(|e| down(format!("connect: {e}")))?;
    set_read_timeout(&mut ws).map_err(|e| down(format!("socket: {e}")))?;
    for s in subscriptions(coin, interval) {
        ws.send(Message::text(s))
            .map_err(|e| down(format!("subscribe: {e}")))?;
    }
    tx.send(LiveMsg::Connected { recv_ms: now_ms() })
        .map_err(|_| down("ui gone".into()))?;
    wake(true);
    let since = Instant::now();
    pump(&mut ws, coin, tx, stop, wake).map_err(|why| Ended {
        why,
        up_for: Some(since.elapsed()),
    })
}

/// Reads frames until the link dies or the feed is stopped. Each frame is
/// stamped with the local clock the moment it is read.
fn pump(
    ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    coin: &str,
    tx: &Sender<LiveMsg>,
    stop: &AtomicBool,
    wake: &impl Fn(bool),
) -> Result<(), String> {
    let mut last_ping = Instant::now();
    let mut last_rx = Instant::now();
    let mut backlog_seen = false;
    loop {
        if last_rx.elapsed() >= IDLE_LIMIT {
            return Err(format!("no data for {} s", IDLE_LIMIT.as_secs()));
        }
        if stop.load(Ordering::Relaxed) {
            let _ = ws.close(None);
            return Ok(());
        }
        if last_ping.elapsed() >= PING_EVERY {
            ws.send(Message::text(r#"{"method":"ping"}"#))
                .map_err(|e| format!("ping: {e}"))?;
            last_ping = Instant::now();
        }
        let (read, recv_ms) = read_stamped(|| ws.read(), now_ms);
        if read.is_ok() {
            last_rx = Instant::now();
        }
        match read {
            Ok(Message::Text(t)) => {
                let (msgs, seen) = mark_backlog(parse(t.as_str(), recv_ms, coin)?, backlog_seen);
                backlog_seen = seen;
                let urgent = msgs.iter().any(|m| matches!(m, LiveMsg::Candle { .. }));
                for m in msgs {
                    tx.send(m).map_err(|_| "ui gone".to_string())?;
                }
                wake(urgent);
            }
            Ok(Message::Close(_)) => return Err("server closed the connection".into()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(format!("read: {e}")),
        }
    }
}

/// One blocking read, then the receive stamp: the stamp is taken once the
/// frame is in hand, never before the read started waiting.
fn read_stamped<T>(read: impl FnOnce() -> T, clock: impl Fn() -> i64) -> (T, i64) {
    let got = read();
    (got, clock())
}

/// The first trades frame of a connection is the backlog of recent trades.
/// Returns the messages and whether a trades frame has now been seen.
fn mark_backlog(msgs: Vec<LiveMsg>, seen: bool) -> (Vec<LiveMsg>, bool) {
    let mut seen_now = seen;
    let out = msgs
        .into_iter()
        .map(|m| match m {
            LiveMsg::Trades {
                recv_ms, trades, ..
            } => {
                let backlog = !seen_now;
                seen_now = true;
                LiveMsg::Trades {
                    recv_ms,
                    backlog,
                    trades,
                }
            }
            other => other,
        })
        .collect();
    (out, seen_now)
}

/// What a candle update did to the forming candle.
#[derive(Debug, PartialEq)]
pub enum Roll {
    /// Same candle, new values.
    Updated,
    /// The previous forming candle is now closed and was appended.
    Closed,
    /// Candles were skipped; reload history from REST.
    Gap,
    /// Older than what we have; ignored.
    Stale,
}

/// Applies a live candle to `bars` (closed) and `forming`.
pub fn apply(bars: &mut Vec<Bar>, forming: &mut Option<Bar>, bar: Bar, step_ms: i64) -> Roll {
    let last_closed = bars.last().map(|b| b.t_ms);
    let current = forming.map(|f| f.t_ms).or(last_closed.map(|t| t + step_ms));
    match current {
        Some(cur) if bar.t_ms < cur => {
            // REST may already have this candle as closed; never rewrite history.
            Roll::Stale
        }
        Some(cur) if bar.t_ms == cur => {
            *forming = Some(bar);
            Roll::Updated
        }
        Some(cur) if bar.t_ms == cur + step_ms => {
            if let Some(done) = forming.take()
                && last_closed.is_none_or(|t| done.t_ms > t)
            {
                bars.push(done);
            }
            *forming = Some(bar);
            Roll::Closed
        }
        Some(_) => Roll::Gap,
        None => {
            *forming = Some(bar);
            Roll::Updated
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: i64 = 60_000;
    const T0: i64 = 1_764_000_000_000;

    fn b(t: i64, c: f64) -> Bar {
        Bar::ohlcv(t, c, c + 1.0, c - 1.0, c, 10.0)
    }

    fn ok(text: &str, recv_ms: i64) -> Vec<LiveMsg> {
        parse(text, recv_ms, "BTC").expect("readable")
    }

    #[test]
    fn parses_candle_object_and_array() {
        let one = r#"{"channel":"candle","data":{"t":1764000000000,"T":1764000059999,"s":"BTC","i":"1m","o":"100","c":"101","h":"102","l":"99","v":"5.5","n":12}}"#;
        let bar = Bar::ohlcv(T0, 100.0, 102.0, 99.0, 101.0, 5.5);
        assert_eq!(ok(one, 7), vec![LiveMsg::Candle { recv_ms: 7, bar }]);
        let arr = one
            .replace(r#""data":{"#, r#""data":[{"#)
            .replace("}}", "}]}");
        assert_eq!(ok(&arr, 0).len(), 1);
        let bad = r#"{"channel":"candle","data":{"t":1764000000000,"o":"x","c":"1","h":"1","l":"1","v":"1"}}"#;
        assert!(ok(bad, 0).is_empty());
        assert!(ok("not json", 0).is_empty());
    }

    // T16: frames captured from wss://api.hyperliquid.xyz/ws on 30 Nov 2026.
    const ACK_TRADES: &str = r#"{"channel":"subscriptionResponse","data":{"method":"subscribe","subscription":{"type":"trades","coin":"BTC"}}}"#;
    const ACK_BBO: &str = r#"{"channel":"subscriptionResponse","data":{"method":"subscribe","subscription":{"type":"bbo","coin":"BTC"}}}"#;
    const ACK_CANDLE: &str = r#"{"channel":"subscriptionResponse","data":{"method":"subscribe","subscription":{"type":"candle","interval":"1m","coin":"BTC"}}}"#;
    const TRADES: &str = r#"{"channel":"trades","data":[{"coin":"BTC","side":"B","px":"59006.0","sz":"0.0017","time":1796060784217,"hash":"0x..","tid":712746923310192,"users":["0x..","0x.."]},{"coin":"BTC","side":"A","px":"59005.0","sz":"0.25","time":1796060784300,"hash":"0x..","tid":712746923310193,"users":["0x..","0x.."]}]}"#;
    const BBO: &str = r#"{"channel":"bbo","data":{"coin":"BTC","time":1796060795232,"bbo":[{"px":"58996.0","sz":"0.426","n":1},{"px":"58997.0","sz":"1.86425","n":7}]}}"#;
    const CANDLE: &str = r#"{"channel":"candle","data":{"t":1796060760000,"T":1796060819999,"s":"BTC","i":"1m","o":"59014.0","c":"58986.0","h":"59017.0","l":"58986.0","v":"5.80417","n":75}}"#;

    #[test]
    fn t16_the_trades_ack_is_recognised_only_for_this_coin_and_type() {
        assert_eq!(ok(ACK_TRADES, 5), vec![LiveMsg::TradesAck { recv_ms: 5 }]);
        assert_eq!(ok(ACK_BBO, 6), vec![LiveMsg::Alive { recv_ms: 6 }]);
        assert_eq!(ok(ACK_CANDLE, 7), vec![LiveMsg::Alive { recv_ms: 7 }]);
        let other = parse(ACK_TRADES, 8, "ETH").unwrap();
        assert_eq!(other, vec![LiveMsg::Alive { recv_ms: 8 }], "another coin");
        let unsub = ACK_TRADES.replace(r#""method":"subscribe""#, r#""method":"unsubscribe""#);
        assert_eq!(ok(&unsub, 9), vec![LiveMsg::Alive { recv_ms: 9 }]);
    }

    #[test]
    fn t16_trades_bbo_pong_and_candle_frames_carry_their_receive_stamp() {
        let trades = vec![
            LiveTrade {
                px: 59006.0,
                sz: 0.0017,
                buy: true,
                time_ms: 1_796_060_784_217,
            },
            LiveTrade {
                px: 59005.0,
                sz: 0.25,
                buy: false,
                time_ms: 1_796_060_784_300,
            },
        ];
        let want = LiveMsg::Trades {
            recv_ms: 11,
            backlog: false,
            trades,
        };
        assert_eq!(ok(TRADES, 11), vec![want]);
        let bbo = LiveMsg::Bbo {
            recv_ms: 12,
            time_ms: 1_796_060_795_232,
            bid: Some(58996.0),
            ask: Some(58997.0),
        };
        assert_eq!(ok(BBO, 12), vec![bbo]);
        assert_eq!(
            ok(r#"{"channel":"pong"}"#, 13),
            vec![LiveMsg::Alive { recv_ms: 13 }]
        );
        assert!(matches!(
            ok(CANDLE, 14)[..],
            [LiveMsg::Candle { recv_ms: 14, .. }]
        ));
    }

    #[test]
    fn t16_frames_of_another_coin_give_nothing_and_bad_trades_are_an_error() {
        assert!(parse(TRADES, 0, "ETH").unwrap().is_empty());
        assert!(parse(BBO, 0, "ETH").unwrap().is_empty());
        for bad in [
            TRADES.replace(r#""side":"B""#, r#""side":"X""#),
            TRADES.replace(r#""sz":"0.25""#, r#""sz":"abc""#),
            TRADES.replace(r#""time":1796060784300,"#, ""),
            r#"{"channel":"trades","data":{"oops":1}}"#.to_string(),
        ] {
            assert!(parse(&bad, 0, "BTC").is_err(), "{bad}");
        }
        let no_time = BBO.replace(r#""time":1796060795232,"#, "");
        assert!(
            ok(&no_time, 0).is_empty(),
            "a bbo without exchange time is no witness"
        );
    }

    #[test]
    fn an_empty_trades_frame_is_a_message_so_the_backlog_can_pass() {
        let empty = r#"{"channel":"trades","data":[]}"#;
        let want = LiveMsg::Trades {
            recv_ms: 3,
            backlog: false,
            trades: vec![],
        };
        assert_eq!(ok(empty, 3), vec![want]);
        let (marked, seen) = mark_backlog(ok(empty, 3), false);
        assert!(seen);
        assert!(matches!(
            marked[..],
            [LiveMsg::Trades { backlog: true, .. }]
        ));
        assert!(parse(TRADES, 0, "ETH").unwrap().is_empty(), "another coin");
    }

    #[test]
    fn the_receive_stamp_is_taken_after_the_read_returns() {
        let clock = std::cell::Cell::new(1_000);
        let (frame, recv_ms) = read_stamped(
            || {
                clock.set(41_000); // the read waited 40 s for this frame
                "frame"
            },
            || clock.get(),
        );
        assert_eq!((frame, recv_ms), ("frame", 41_000));
    }

    #[test]
    fn only_the_first_trades_frame_of_a_connection_is_the_backlog() {
        let frame = |ms| ok(TRADES, ms);
        let (first, seen) = mark_backlog(frame(1), false);
        let (second, _) = mark_backlog(frame(2), seen);
        assert!(matches!(first[..], [LiveMsg::Trades { backlog: true, .. }]));
        assert!(matches!(
            second[..],
            [LiveMsg::Trades { backlog: false, .. }]
        ));
        let (alive, still) = mark_backlog(ok(ACK_TRADES, 0), false);
        assert_eq!((alive.len(), still), (1, false));
    }

    #[test]
    fn trades_are_subscribed_before_bbo() {
        // The recorder lets quotes start coverage only because the bbo
        // subscription takes effect after the trades one.
        let subs = subscriptions("BTC", "1m");
        let pos = |kind: &str| {
            subs.iter()
                .position(|s| s.contains(&format!(r#""type":"{kind}""#)))
                .unwrap()
        };
        assert!(pos("trades") < pos("bbo"));
    }

    #[test]
    fn the_backoff_starts_over_after_a_session_that_stayed_up() {
        let s = Duration::from_secs;
        assert_eq!(backoff_after(s(8), None), (s(8), s(16)));
        assert_eq!(backoff_after(s(8), Some(s(9))), (s(8), s(16)));
        assert_eq!(backoff_after(s(8), Some(s(10))), (s(1), s(2)));
        assert_eq!(backoff_after(s(30), None), (s(30), s(30)));
    }

    #[test]
    fn candle_roll_updates_closes_and_flags_gaps() {
        let mut bars = vec![b(T0, 100.0)];
        let mut forming = Some(b(T0 + M, 101.0));
        assert_eq!(
            apply(&mut bars, &mut forming, b(T0 + M, 102.0), M),
            Roll::Updated
        );
        assert_eq!(forming.unwrap().close, 102.0);
        assert_eq!(
            apply(&mut bars, &mut forming, b(T0 + 2 * M, 103.0), M),
            Roll::Closed
        );
        assert_eq!(bars.len(), 2);
        assert_eq!(
            bars[1].close, 102.0,
            "closed candle keeps its last live value"
        );
        assert_eq!(apply(&mut bars, &mut forming, b(T0, 1.0), M), Roll::Stale);
        assert_eq!(bars[0].close, 100.0, "history is never rewritten");
        assert_eq!(
            apply(&mut bars, &mut forming, b(T0 + 5 * M, 1.0), M),
            Roll::Gap
        );
        assert!(kronos_core::validate_series(&bars).is_ok());
    }

    #[test]
    fn first_live_candle_after_rest_history_opens_the_forming_slot() {
        let mut bars = vec![b(T0, 100.0)];
        let mut forming = None;
        assert_eq!(
            apply(&mut bars, &mut forming, b(T0 + M, 101.0), M),
            Roll::Updated
        );
        assert_eq!(forming.unwrap().t_ms, T0 + M);
    }

    /// Real network: `cargo test -p kronos-terminal live_smoke -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_smoke() {
        let feed = spawn("BTC".into(), "1m".into(), |_| {});
        let start = Instant::now();
        let (mut connected, mut trades, mut candles, mut bbo) = (false, 0, 0, 0);
        let mut opens = std::collections::BTreeSet::new();
        let mut lags = Vec::new();
        while start.elapsed() < Duration::from_secs(75) {
            match feed.rx.recv_timeout(Duration::from_secs(5)) {
                Ok(LiveMsg::Connected { .. }) => connected = true,
                Ok(LiveMsg::TradesAck { .. } | LiveMsg::Alive { .. }) => {}
                Ok(LiveMsg::Trades {
                    recv_ms,
                    backlog,
                    trades: list,
                }) => {
                    trades += list.len();
                    if !backlog {
                        lags.extend(list.iter().map(|t| recv_ms - t.time_ms));
                    }
                }
                Ok(LiveMsg::Candle { bar, .. }) => {
                    candles += 1;
                    opens.insert(bar.t_ms);
                }
                Ok(LiveMsg::Bbo { .. }) => bbo += 1,
                Ok(LiveMsg::Disconnected(e)) => panic!("dropped: {e}"),
                Err(_) => {}
            }
        }
        lags.sort_unstable();
        println!(
            "connected={connected} trades={trades} candles={candles} bbo={bbo} candle_opens={} median_lag_ms={:?} p90_lag_ms={:?}",
            opens.len(),
            lags.get(lags.len() / 2),
            lags.get(lags.len() * 9 / 10)
        );
        assert!(connected && trades > 0 && candles > 0 && bbo > 0);
        assert!(opens.len() >= 2, "a 1m candle should roll within 75 s");
    }
}

#[cfg(test)]
mod speed {
    /// `cargo test --release -p kronos-terminal eval_speed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn eval_speed() {
        use kronos_core::{Bar, Preset};
        let bars: Vec<Bar> = (0..500)
            .map(|i| {
                let c = 60_000.0 + (i as f64 * 0.37).sin() * 300.0 + i as f64;
                Bar::ohlcv(
                    1_764_000_000_000 + i * 60_000,
                    c - 5.0,
                    c + 20.0,
                    c - 20.0,
                    c,
                    10.0 + (i % 7) as f64,
                )
            })
            .collect();
        let preset = Preset::example_band_reclaim("BTC");
        let cfg = kronos_backtest::Config::default();
        let n = 2_000;
        let t0 = std::time::Instant::now();
        for _ in 0..n {
            let (run, _) = crate::graph_edit::runnable(&preset);
            let c = run.check().unwrap();
            let ev = run.evaluate(&c, &bars);
            let r = kronos_backtest::run_with(&run, &ev, &bars, &cfg);
            std::hint::black_box(kronos_backtest::stats::compute(&r, &bars, 10_000.0, 60_000));
        }
        let per = t0.elapsed().as_secs_f64() / n as f64;
        println!(
            "graph + backtest + stats on 500 candles: {:.1} us per run",
            per * 1e6
        );
    }
}
