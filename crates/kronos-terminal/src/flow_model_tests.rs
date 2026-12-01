// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! A simulator with a ground-truth oracle for the order flow recorder.
//!
//! The WORLD is a seeded timeline of trades and bbo updates in exchange time.
//! It knows the true taker buy and sell volume of every minute.
//!
//! The LINK turns the world into recorder inputs in receive order, the way
//! the socket thread and the UI thread would deliver them: a local clock with
//! its own offset and steps, a delivery delay per frame, ordered channels,
//! pongs and candle frames, clean disconnects, silent deaths, repeated acks,
//! subscription snapshots and UI stalls.
//!
//! The ORACLE checks every minute the recorder stored against the truth, and
//! checks that no stored minute overlaps a moment the link was down or holds a
//! subscribe moment. Sizes are multiples of 1/1024, so every sum is exact.
//!
//! Every trade has a price, on a walk in steps of 0.5 between 50,000 and
//! 99,999.5, so the footprint step is always 10. The truth also holds the
//! volume per price key of every minute, keyed in integers (half units / 20),
//! apart from the recorder's own key method. Every minute the footprint covers
//! must be stored, sum to the stored minute and match the truth per key.

use std::collections::{BTreeMap, BTreeSet};

use super::*;

const M: i64 = MINUTE_MS;
const SEC: i64 = 1_000;
const HOUR: i64 = 3_600_000;
const BASE: i64 = 1_764_000_000_000;
/// Largest delivery delay of one frame. Inside the grace on purpose.
const MAX_DELAY: i64 = 1_500;
/// Largest time span of the trades in one frame.
const MAX_BLOCK: i64 = 400;
/// The world's own bound: no trade reaches the recorder after a quote stamped
/// this much later. Kept apart from the recorder's grace, so a mutated grace
/// does not move the world.
const EDGE_MS: i64 = 2_000;

// ---------------------------------------------------------------- generator

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0xD134_2543_DE82_EF95) ^ 0x5851_F42D_4C95_7F2D)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % ((hi - lo + 1) as u64)) as i64
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }

    /// Exponential wait in ms for `per_s` events per second.
    fn wait(&mut self, per_s: f64) -> i64 {
        (-(1.0 - self.unit()).ln() / per_s * 1_000.0) as i64
    }
}

// ---------------------------------------------------------------- world

#[derive(Clone, Copy, Debug)]
struct WTrade {
    t: i64,
    sz: f64,
    buy: bool,
    /// Price in units of 0.5.
    half: i64,
}

/// The footprint step of every world: 0.02% of 50,000 to 99,999.5 is 10 to 19.99.
const FP_STEP: f64 = 10.0;
/// Half units per footprint key.
const HALVES_PER_KEY: i64 = 20;
/// Seeds with this bit set run the late-trade world, out of spec: now and
/// then a trades frame is held past the grace, so its trades reach a minute
/// that already closed and amend it. The world asserts no trade does that,
/// so without this mode the amend path is never run.
const LATE_SEED: u64 = 1 << 40;

impl WTrade {
    fn px(&self) -> f64 {
        self.half as f64 * 0.5
    }
}

/// The same trades with prices on a walk. Uses its own random stream, so the
/// times, sizes and sides of every seed are the ones they were before prices.
fn priced(seed: u64, trades: Vec<WTrade>) -> Vec<WTrade> {
    let mut rng = Rng::new(seed ^ 0xF00D_F00D_F00D_F00D);
    let mut half = rng.range(100_000, 190_000);
    trades
        .into_iter()
        .map(|t| {
            half = (half + rng.range(-40, 40)).clamp(100_000, 199_999);
            WTrade { half, ..t }
        })
        .collect()
}

struct World {
    start: i64,
    end: i64,
    /// Sorted by time.
    trades: Vec<WTrade>,
    /// Sorted.
    bbos: Vec<i64>,
}

fn size(rng: &mut Rng) -> f64 {
    rng.range(1, 16_384) as f64 / 1_024.0
}

fn make_world(rng: &mut Rng, minutes: i64) -> World {
    let start = BASE + rng.range(0, 100_000) * M + rng.range(0, M - 1);
    let end = start + minutes * M;
    let mut trades = Vec::new();
    let mut bbos = Vec::new();
    let mut t = start;
    while t < end {
        let kind = rng.range(0, 99);
        let u = rng.unit();
        let (len, trade_rate, bbo_rate) = if kind < 15 {
            let bbo = if rng.chance(0.5) { 0.0 } else { 0.02 };
            (rng.range(60, 300) * SEC, 0.0, bbo)
        } else if kind < 65 {
            (rng.range(10, 180) * SEC, 0.05 + 0.4 * u, 0.05 + 0.3 * u)
        } else {
            (rng.range(5, 45) * SEC, 1.0 + 2.0 * u, 1.0 + 2.5 * u)
        };
        let stop = (t + len).min(end);
        if trade_rate > 0.0 {
            let mut x = t + rng.wait(trade_rate);
            while x < stop {
                for _ in 0..1 + rng.range(0, 3) * i64::from(rng.chance(0.3)) {
                    trades.push(WTrade {
                        t: x,
                        sz: size(rng),
                        buy: rng.chance(0.5),
                        half: 0,
                    });
                }
                x += rng.wait(trade_rate);
            }
        }
        if bbo_rate > 0.0 {
            let mut x = t + rng.wait(bbo_rate);
            while x < stop {
                bbos.push(x);
                x += rng.wait(bbo_rate);
            }
        }
        t = stop;
    }
    // Trades and quotes on the edges of minutes and of the grace.
    let mut m = floor_minute(start) + M;
    while m < end {
        for (p, t) in [(0.25, m), (0.25, m + M - 1), (0.05, m + M - 2)] {
            if rng.chance(p) && t >= start && t < end {
                trades.push(WTrade {
                    t,
                    sz: size(rng),
                    buy: rng.chance(0.5),
                    half: 0,
                });
            }
        }
        for (p, t) in [(0.1, m + EDGE_MS), (0.1, m + EDGE_MS - 1), (0.05, m)] {
            if rng.chance(p) && t >= start && t < end {
                bbos.push(t);
            }
        }
        m += M;
    }
    trades.sort_by_key(|t| t.t);
    bbos.sort_unstable();
    World {
        start,
        end,
        trades,
        bbos,
    }
}

fn truth_of(trades: &[WTrade]) -> BTreeMap<i64, (f64, f64)> {
    let mut out: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    for t in trades {
        let slot = out.entry(floor_minute(t.t)).or_insert((0.0, 0.0));
        if t.buy {
            slot.0 += t.sz;
        } else {
            slot.1 += t.sz;
        }
    }
    out
}

/// True volume per (minute, price key).
fn truth_by_key(trades: &[WTrade]) -> BTreeMap<(i64, i64), (f64, f64)> {
    let mut out: BTreeMap<(i64, i64), (f64, f64)> = BTreeMap::new();
    for t in trades {
        let key = t.half.div_euclid(HALVES_PER_KEY);
        let slot = out.entry((floor_minute(t.t), key)).or_insert((0.0, 0.0));
        if t.buy {
            slot.0 += t.sz;
        } else {
            slot.1 += t.sz;
        }
    }
    out
}

// ---------------------------------------------------------------- link

/// Local clock offset from exchange time, from a true time onward.
struct Clock {
    steps: Vec<(i64, i64)>,
}

impl Clock {
    fn local(&self, t: i64) -> i64 {
        let mut off = self.steps[0].1;
        for s in &self.steps[1..] {
            if s.0 > t {
                break;
            }
            off = s.1;
        }
        t + off
    }
}

fn make_clock(rng: &mut Rng, w: &World) -> Clock {
    let mut off = rng.range(-3 * HOUR, 3 * HOUR);
    let mut steps = vec![(i64::MIN, off)];
    if rng.chance(0.35) {
        let mut at: Vec<i64> = (0..rng.range(1, 3))
            .map(|_| rng.range(w.start, w.end))
            .collect();
        at.sort_unstable();
        for a in at {
            let size = match rng.range(0, 2) {
                0 => rng.range(1, 900),
                1 => rng.range(SEC, 60 * SEC),
                _ => rng.range(M, HOUR),
            };
            off += if rng.chance(0.5) { size } else { -size };
            steps.push((a, off));
        }
    }
    Clock { steps }
}

#[derive(Clone, Copy, Debug)]
enum In {
    Connected,
    Ack,
    Alive,
    Trades {
        from: usize,
        to: usize,
        backlog: bool,
    },
    Bbo(i64),
    Disconnected,
}

/// One input, delivered at true time `at` (exchange clock).
#[derive(Clone, Copy, Debug)]
struct Ev {
    at: i64,
    /// Delivery time before a network hold; keeps the order inside a burst.
    orig: i64,
    seq: usize,
    input: In,
}

/// A stretch in which every trade from `sub` to `end` (true time) reached the
/// recorder live.
#[derive(Clone, Copy, Debug)]
struct Window {
    sub: i64,
    end: i64,
}

/// A trades subscribe on a connection. `gap`: trades in `at - gap .. at` were
/// lost on the old subscription (only for a repeated ack).
#[derive(Clone, Copy, Debug)]
struct Sub {
    at: i64,
    gap: i64,
}

#[derive(Clone, Copy, Debug)]
struct Params {
    block_ms: i64,
    phase: i64,
    /// 0 normal, 1 trades slow and bbo fast, 2 the other way.
    lag: i64,
    reack: bool,
    /// Out of spec: a repeated ack after trades silently went missing on a
    /// live connection while quotes kept flowing.
    reack_loss: bool,
    direct_reconnect: f64,
    stalls: bool,
    holds: bool,
    /// Out of spec: some trades frames are held past the grace (`LATE_SEED`).
    late: bool,
}

struct Sim {
    seed: u64,
    world: World,
    truth: BTreeMap<i64, (f64, f64)>,
    truth_fp: BTreeMap<(i64, i64), (f64, f64)>,
    clock: Clock,
    p: Params,
    evs: Vec<Ev>,
    buf: Vec<TradeIn>,
    ticks: Vec<i64>,
    windows: Vec<Window>,
    subs: Vec<i64>,
    /// Subscribe moments of new connections.
    conn_subs: Vec<i64>,
    /// (subscribe moment, lost gap) of every repeated ack.
    reacks: Vec<(i64, i64)>,
    /// True time at which delivery ended, per connection.
    cuts: Vec<i64>,
}

fn delay(rng: &mut Rng, slow: bool) -> i64 {
    if slow {
        return rng.range(1_000, MAX_DELAY);
    }
    match rng.range(0, 9) {
        0..=5 => rng.range(0, 150),
        6 | 7 => rng.range(0, 600),
        _ => rng.range(0, MAX_DELAY),
    }
}

impl Sim {
    fn push(&mut self, at: i64, input: In) {
        let seq = self.evs.len();
        self.evs.push(Ev {
            at,
            orig: at,
            seq,
            input,
        });
    }

    fn push_trades(&mut self, at: i64, lo: usize, hi: usize, backlog: bool) {
        let from = self.buf.len();
        for k in lo..hi {
            let t = self.world.trades[k];
            self.buf.push(TradeIn {
                time_ms: t.t,
                sz: t.sz,
                buy: t.buy,
                px: t.px(),
            });
        }
        let to = self.buf.len();
        self.push(at, In::Trades { from, to, backlog });
    }

    fn trades_before(&self, t: i64) -> usize {
        self.world.trades.partition_point(|x| x.t < t)
    }

    /// Live trades frames for trades in `from..lim`, delivered in order, none
    /// after `cut`. Returns the last delivery time.
    fn live_trades(&mut self, rng: &mut Rng, from: i64, lim: i64, last: i64, cut: i64) -> i64 {
        let (b, ph, slow) = (self.p.block_ms, self.p.phase, self.p.lag == 1);
        let hi = self.trades_before(lim);
        let mut i = self.trades_before(from);
        let mut last = last;
        while i < hi {
            let block = (self.world.trades[i].t - ph).div_euclid(b);
            let mut j = i;
            while j < hi && (self.world.trades[j].t - ph).div_euclid(b) == block {
                j += 1;
            }
            let x = self.world.trades[j - 1].t;
            let held = if self.p.late && rng.chance(0.05) {
                rng.range(EDGE_MS, 3 * EDGE_MS)
            } else {
                0
            };
            let at = (x + delay(rng, slow) + held).max(last);
            if at > cut {
                break;
            }
            self.push_trades(at, i, j, false);
            if rng.chance(0.3) {
                self.push(at, In::Alive);
            }
            last = at;
            i = j;
        }
        last
    }

    /// The bbo snapshot after the first ack, then the live quotes. The bbo
    /// subscribe is sent after the trades one, so it takes effect a little later.
    fn bbo_channel(&mut self, rng: &mut Rng, sub: i64, ack_at: i64, cut: i64) {
        let sub = sub + rng.range(0, 300);
        let pick = rng.range(0, 3);
        let snap_x = if pick == 0 {
            sub
        } else if pick == 1 {
            sub + rng.range(0, 300)
        } else {
            let i = self.world.bbos.partition_point(|&x| x <= sub);
            if i > 0 {
                self.world.bbos[i - 1]
            } else {
                sub - rng.range(0, 5 * SEC)
            }
        };
        let snap_at = ack_at + rng.range(1, 200);
        if snap_at > cut {
            return;
        }
        self.push(snap_at, In::Bbo(snap_x));
        let slow = self.p.lag == 2;
        let mut last = snap_at;
        let mut i = self.world.bbos.partition_point(|&x| x <= sub);
        while i < self.world.bbos.len() {
            let x = self.world.bbos[i];
            let at = (x + delay(rng, slow)).max(last);
            if at > cut {
                break;
            }
            self.push(at, In::Bbo(x));
            last = at;
            i += 1;
        }
    }

    /// A network hold: TCP keeps every frame of `a..a + len` and hands them
    /// over at once at `a + len`, in their order. Shorter than the 75 s after
    /// which the socket gives up.
    fn hold(&mut self, rng: &mut Rng, s: i64, cut: i64, first_ev: usize) {
        if !self.p.holds || !rng.chance(0.5) {
            return;
        }
        let len = if rng.chance(0.5) {
            rng.range(SEC, 20 * SEC)
        } else {
            rng.range(20 * SEC, 70 * SEC)
        };
        if cut - s < len + 10 * SEC {
            return;
        }
        let a = rng.range(s + 5 * SEC, cut - len);
        for e in &mut self.evs[first_ev..] {
            if e.at >= a && e.at < a + len {
                e.at = a + len;
            }
        }
    }

    fn repeated_acks(&self, rng: &mut Rng, s: i64, cut: i64) -> Vec<Sub> {
        let mut subs = vec![Sub { at: s, gap: 0 }];
        if !self.p.reack || cut - s < 40 * SEC {
            return subs;
        }
        for _ in 0..rng.range(1, 2) {
            let (lo, hi) = (s + 10 * SEC, cut - 5 * SEC);
            let at = if rng.chance(0.6) {
                // Just after a minute boundary, where a lagging bbo still
                // carries the previous minute.
                let b = floor_minute(rng.range(lo, hi)) + rng.range(0, 2 * SEC);
                b.clamp(lo, hi)
            } else {
                rng.range(lo, hi)
            };
            // Lossy mode: the trades from the minute boundary up to the
            // subscribe moment never arrive. Nothing of that minute has
            // closed yet, so the ack is the first and only sign of the loss.
            let into = at - floor_minute(at);
            let gap = if self.p.reack_loss && into > 0 {
                rng.range(1, into)
            } else {
                0
            };
            subs.push(Sub { at, gap });
        }
        subs.sort_by_key(|x| x.at);
        // Keep subscribes at least 5 s apart; a gap never reaches the one before.
        let mut kept: Vec<Sub> = Vec::new();
        for x in subs {
            match kept.last() {
                Some(p) if x.at - p.at < 5 * SEC => {}
                Some(p) => kept.push(Sub {
                    at: x.at,
                    gap: x.gap.min(x.at - p.at - 1),
                }),
                None => kept.push(x),
            }
        }
        kept
    }

    /// One connection from `c`. Returns the next connect time, or None at the
    /// end of the world.
    fn session(&mut self, rng: &mut Rng, c: i64) -> Option<i64> {
        let end = self.world.end;
        self.push(c, In::Connected);
        let first_ev = self.evs.len();
        let s = c + rng.range(20, 500);
        let dur = if rng.chance(0.3) {
            rng.range(20 * SEC, 3 * M)
        } else {
            rng.range(3 * M, 25 * M)
        };
        let cut = (s + dur).min(end);
        let subs = self.repeated_acks(rng, s, cut);
        let mut last_tr = c;
        for j in 0..subs.len() {
            let sub = subs[j].at;
            let lim = subs.get(j + 1).map_or(i64::MAX, |n| n.at - n.gap);
            let ack_at = (sub + rng.range(5, 150)).max(last_tr + 1);
            if ack_at > cut {
                break;
            }
            self.push(ack_at, In::Ack);
            self.subs.push(sub);
            if j == 0 {
                self.conn_subs.push(sub);
                for _ in 0..2 {
                    let at = ack_at + rng.range(0, 30);
                    if at <= cut {
                        self.push(at, In::Alive);
                    }
                }
                self.bbo_channel(rng, sub, ack_at, cut);
            } else {
                self.reacks.push((sub, subs[j].gap));
            }
            // The backlog: the last few trades before the subscribe, maybe stale.
            let age = if rng.chance(0.5) {
                0
            } else {
                rng.range(0, 15 * SEC)
            };
            let hi = self.trades_before(sub - age);
            let lo = hi.saturating_sub(rng.range(0, 10) as usize);
            let bl_at = ack_at + rng.range(1, 200);
            if bl_at > cut {
                break;
            }
            self.push_trades(bl_at, lo, hi, true);
            self.windows.push(Window {
                sub,
                end: lim.min(cut),
            });
            last_tr = self.live_trades(rng, sub, lim, bl_at, cut);
        }
        let mut ping = c + 30 * SEC;
        while ping < cut {
            let at = ping + rng.range(20, 300);
            if at > cut {
                break;
            }
            self.push(at, In::Alive);
            ping += 30 * SEC;
        }
        self.hold(rng, s, cut, first_ev);
        self.cuts.push(cut);
        if cut >= end {
            return None;
        }
        if rng.chance(0.5) {
            self.push(cut, In::Disconnected);
            return Some(cut + rng.range(200, 120 * SEC));
        }
        // Silent death: nothing more arrives, the socket notices later.
        let w = rng.range(5 * SEC, 200 * SEC);
        if rng.chance(self.p.direct_reconnect) {
            return Some(cut + w);
        }
        self.push(cut + w, In::Disconnected);
        Some(cut + w + rng.range(200, 30 * SEC))
    }
}

/// UI ticks about once a second; none inside a stall, then one at its end.
fn make_ticks(rng: &mut Rng, stalls: bool, from: i64, to: i64) -> Vec<i64> {
    let mut stall: Vec<(i64, i64)> = Vec::new();
    if stalls {
        for _ in 0..rng.range(1, 3) {
            let a = rng.range(from, to);
            stall.push((a, a + rng.range(SEC, 90 * SEC)));
        }
    }
    let mut out = Vec::new();
    let mut t = from;
    while t <= to {
        if !stall.iter().any(|&(a, b)| t >= a && t < b) {
            out.push(t);
        }
        t += rng.range(700, 1_300);
    }
    out.push(to + SEC);
    out
}

fn make_params(rng: &mut Rng, seed: u64, reack_loss: bool) -> Params {
    Params {
        block_ms: rng.range(1, MAX_BLOCK),
        phase: rng.range(0, MAX_BLOCK),
        lag: rng.range(0, 3).min(2),
        reack: rng.chance(0.15),
        reack_loss,
        direct_reconnect: if rng.chance(0.3) { 0.6 } else { 0.0 },
        stalls: rng.chance(0.3),
        holds: rng.chance(0.3),
        late: seed & LATE_SEED != 0,
    }
}

fn build(seed: u64, reack_loss: bool) -> Sim {
    let mut rng = Rng::new(seed);
    let minutes = rng.range(10, 40);
    let world = make_world(&mut rng, minutes);
    let world = World {
        trades: priced(seed, world.trades),
        ..world
    };
    let truth = truth_of(&world.trades);
    let truth_fp = truth_by_key(&world.trades);
    let clock = make_clock(&mut rng, &world);
    let p = make_params(&mut rng, seed, reack_loss);
    let mut sim = Sim {
        seed,
        world,
        truth,
        truth_fp,
        clock,
        p,
        evs: Vec::new(),
        buf: Vec::new(),
        ticks: Vec::new(),
        windows: Vec::new(),
        subs: Vec::new(),
        conn_subs: Vec::new(),
        reacks: Vec::new(),
        cuts: Vec::new(),
    };
    let first = sim.world.start + rng.range(0, 90 * SEC);
    let mut c = first;
    while c < sim.world.end - 20 * SEC {
        match sim.session(&mut rng, c) {
            Some(next) => c = next,
            None => break,
        }
    }
    sim.evs.sort_by_key(|e| (e.at, e.orig, e.seq));
    let last = sim.evs.last().map_or(0, |e| e.at).max(sim.world.end);
    sim.ticks = make_ticks(&mut rng, sim.p.stalls, first, last);
    sim
}

// ---------------------------------------------------------------- feeding

fn hms(t: i64) -> String {
    let d = t.rem_euclid(24 * HOUR);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        d / HOUR,
        d / M % 60,
        d / SEC % 60,
        d % SEC
    )
}

fn describe(sim: &Sim, e: &Ev) -> String {
    match e.input {
        In::Connected => "connected".into(),
        In::Ack => "trades_ack".into(),
        In::Alive => "alive".into(),
        In::Disconnected => "disconnected".into(),
        In::Bbo(x) => format!("bbo x={}", hms(x)),
        In::Trades { from, to, backlog } => {
            let ts = &sim.buf[from..to];
            let b: f64 = ts.iter().filter(|t| t.buy).map(|t| t.sz).sum();
            let s: f64 = ts.iter().filter(|t| !t.buy).map(|t| t.sz).sum();
            let span = match (ts.first(), ts.last()) {
                (Some(a), Some(z)) => format!("{}..{}", hms(a.time_ms), hms(z.time_ms)),
                _ => "empty".into(),
            };
            let kind = if backlog { "backlog " } else { "" };
            format!("trades {kind}n={} x={span} buy={b} sell={s}", ts.len())
        }
    }
}

/// Feeds every delivered input in order, with an idle call after each UI
/// tick. With `trace`, logs each input and every change of the recording.
fn feed(sim: &Sim, rec: &mut Recorder, mut trace: Option<&mut Vec<(i64, String)>>) {
    let mut i = 0;
    let mut since = rec.status().recording_since_ms;
    for &tick in &sim.ticks {
        while i < sim.evs.len() && sim.evs[i].at <= tick {
            let e = sim.evs[i];
            let recv = sim.clock.local(e.at);
            match e.input {
                In::Connected => rec.connected(recv),
                In::Ack => rec.trades_ack(recv),
                In::Alive => rec.alive(recv),
                In::Trades { from, to, .. } => rec.trades(recv, &sim.buf[from..to]),
                In::Bbo(x) => rec.bbo(recv, x),
                In::Disconnected => rec.disconnected(),
            }
            if let Some(tr) = trace.as_deref_mut() {
                let line = format!("t={} recv={recv} {}", hms(e.at), describe(sim, &e));
                tr.push((e.at, line));
                note_since(tr, e.at, rec, &mut since);
            }
            i += 1;
        }
        let now = sim.clock.local(tick);
        rec.idle(now);
        if let Some(tr) = trace.as_deref_mut()
            && rec.status().recording_since_ms != since
        {
            tr.push((tick, format!("t={} idle now={now}", hms(tick))));
            note_since(tr, tick, rec, &mut since);
        }
    }
}

fn note_since(tr: &mut Vec<(i64, String)>, at: i64, rec: &Recorder, since: &mut Option<i64>) {
    let now = rec.status().recording_since_ms;
    if now != *since {
        let what = now.map_or("not recording".into(), |m| {
            format!("recording from {}", hms(m))
        });
        tr.push((at, format!("    -> {what}")));
        *since = now;
    }
}

// ---------------------------------------------------------------- oracle

#[derive(Clone, Debug)]
struct Violation {
    seed: u64,
    minute: i64,
    kind: &'static str,
    stored: (f64, f64),
    truth: (f64, f64),
}

#[derive(Default)]
struct Outcome {
    violations: Vec<Violation>,
    eligible: usize,
    eligible_stored: usize,
    stored: usize,
    fp_covered: usize,
    late_trades: usize,
}

fn in_window(sim: &Sim, minute: i64) -> bool {
    sim.windows
        .iter()
        .any(|w| floor_minute(w.sub) < minute && minute + M <= w.end)
}

/// Inside the live windows joined where one ends exactly where the next starts
/// (a repeated ack that lost nothing).
fn in_joined_window(sim: &Sim, minute: i64) -> bool {
    let mut joined: Vec<Window> = Vec::new();
    for w in &sim.windows {
        match joined.last_mut() {
            Some(last) if last.end == w.sub => last.end = w.end,
            _ => joined.push(*w),
        }
    }
    joined
        .iter()
        .any(|w| floor_minute(w.sub) < minute && minute + M <= w.end)
}

fn check(sim: &Sim, rec: &Recorder) -> Outcome {
    let mut out = Outcome::default();
    let stored: BTreeSet<i64> = rec.store().minutes().iter().map(|m| m.t_ms).collect();
    out.stored = stored.len();
    for m in rec.store().minutes() {
        let truth = sim.truth.get(&m.t_ms).copied().unwrap_or((0.0, 0.0));
        let read = rec.candle_flow(m.t_ms, M);
        let kind = if (m.buy - truth.0).abs() > 1e-9 || (m.sell - truth.1).abs() > 1e-9 {
            Some("stored minute differs from what traded")
        } else if read != Some((m.buy, m.sell)) {
            Some("candle_flow disagrees with the stored minute")
        } else if sim.conn_subs.iter().any(|&s| floor_minute(s) == m.t_ms) {
            Some("stored the minute of a connection's subscribe")
        } else if !in_window(sim, m.t_ms) && in_joined_window(sim, m.t_ms) {
            Some("stored the minute of a repeated ack")
        } else if !in_window(sim, m.t_ms) {
            Some("stored a minute the link was down for")
        } else {
            None
        };
        if let Some(kind) = kind {
            out.violations.push(Violation {
                seed: sim.seed,
                minute: m.t_ms,
                kind,
                stored: (m.buy, m.sell),
                truth,
            });
        }
    }
    // Liveness: minutes fully inside a live window, with room for the grace and
    // a delayed closing frame before the window ends.
    let mut eligible = BTreeSet::new();
    for w in &sim.windows {
        let mut m = floor_minute(w.sub) + M;
        while m + M + EDGE_MS + MAX_DELAY < w.end {
            eligible.insert(m);
            m += M;
        }
    }
    out.eligible = eligible.len();
    out.eligible_stored = eligible.intersection(&stored).count();
    check_fp(sim, rec, &mut out);
    out
}

fn true_minute(sim: &Sim, t: i64) -> (f64, f64) {
    sim.truth.get(&t).copied().unwrap_or((0.0, 0.0))
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() <= 1e-9 && (a.1 - b.1).abs() <= 1e-9
}

/// The footprint against the truth: every minute it covers is stored, sums
/// to the stored minute and holds the true volume of every price key. A
/// stored minute the footprint does not cover is fine.
fn check_fp(sim: &Sim, rec: &Recorder, out: &mut Outcome) {
    let fp = rec.fp();
    out.fp_covered = fp.covered().len();
    for &t in fp.covered() {
        let sum = fp.minute_sum(t);
        let found = match rec.store().get(t) {
            None => Some(("footprint covers a minute the store lacks", sum, (0.0, 0.0))),
            Some(m) if !near(sum, (m.buy, m.sell)) => Some((
                "footprint rows do not sum to the stored minute",
                sum,
                (m.buy, m.sell),
            )),
            // Per key only where the minute itself is true: a wrong minute
            // is already a violation of its own, or out of spec (late mode).
            Some(m) if near((m.buy, m.sell), true_minute(sim, t)) => fp_row_mismatch(sim, rec, t),
            Some(_) => None,
        };
        if let Some((kind, stored, truth)) = found {
            out.violations.push(Violation {
                seed: sim.seed,
                minute: t,
                kind,
                stored,
                truth,
            });
        }
    }
}

/// The first price key of minute `t` whose footprint row is not the truth.
/// A violation found: its kind, the recorded value and the value it must equal.
type Found = (&'static str, (f64, f64), (f64, f64));

fn fp_row_mismatch(sim: &Sim, rec: &Recorder, t: i64) -> Option<Found> {
    if rec.fp_step() != Some(FP_STEP) {
        return Some(("footprint step is not 10", (0.0, 0.0), (0.0, 0.0)));
    }
    let rows: BTreeMap<i64, (f64, f64)> = rec
        .fp()
        .minute_rows(t)
        .iter()
        .map(|r| (r.key, (r.buy, r.sell)))
        .collect();
    let truth: BTreeMap<i64, (f64, f64)> = sim
        .truth_fp
        .range((t, i64::MIN)..=(t, i64::MAX))
        .map(|(&(_, k), &v)| (k, v))
        .collect();
    let zero = (0.0, 0.0);
    rows.keys().chain(truth.keys()).find_map(|k| {
        let (got, want) = (
            *rows.get(k).unwrap_or(&zero),
            *truth.get(k).unwrap_or(&zero),
        );
        (!near(got, want)).then_some(("footprint row differs from what traded", got, want))
    })
}

/// The link keeps the stated facts: receive order follows the true delivery
/// time, and no live trade arrives after a quote stamped a grace later.
fn assert_link_facts(sim: &Sim) {
    let mut top_bbo = i64::MIN;
    let mut last_at = i64::MIN;
    for e in &sim.evs {
        assert!(e.at >= last_at, "seed {}: delivery out of order", sim.seed);
        last_at = e.at;
        match e.input {
            In::Connected => top_bbo = i64::MIN,
            In::Bbo(x) => top_bbo = top_bbo.max(x),
            In::Trades {
                from,
                to,
                backlog: false,
            } => {
                let first = sim.buf[from..to].iter().map(|t| t.time_ms).min();
                let ok = sim.p.late || first.is_none_or(|x| x > top_bbo.saturating_sub(EDGE_MS));
                assert!(ok, "seed {}: a trade lags a quote by the grace", sim.seed);
            }
            _ => {}
        }
    }
}

fn run_seed(seed: u64, lossy: bool) -> Outcome {
    let sim = build(seed, lossy);
    assert_link_facts(&sim);
    let mut rec = Recorder::new("BTC");
    feed(&sim, &mut rec, None);
    let mut out = check(&sim, &rec);
    out.late_trades = rec.status().late_trades;
    if sim.p.late {
        // A held frame can arrive after its coverage broke, and its minute
        // then misses it: out of spec for the minute store. The footprint
        // must still be that same minute broken down by price.
        out.violations.retain(|v| v.kind.starts_with("footprint"));
    }
    out
}

/// Every input around `minute`, the windows, and the truth, for a replay.
fn dump(seed: u64, minute: i64, lossy: bool) -> String {
    let sim = build(seed, lossy);
    let mut rec = Recorder::new("BTC");
    let mut tr = Vec::new();
    feed(&sim, &mut rec, Some(&mut tr));
    let mut s = format!(
        "seed {seed}: world {}..{} params {:?}\nclock steps (true time, offset): {:?}\n",
        hms(sim.world.start),
        hms(sim.world.end),
        sim.p,
        sim.clock
            .steps
            .iter()
            .skip(1)
            .map(|&(a, o)| (hms(a), o))
            .collect::<Vec<_>>(),
    );
    let fmt_w: Vec<String> = sim
        .windows
        .iter()
        .map(|w| format!("{}..{}", hms(w.sub), hms(w.end)))
        .collect();
    s += &format!("live windows: {}\n", fmt_w.join(", "));
    let fmt_r: Vec<String> = sim
        .reacks
        .iter()
        .map(|&(a, g)| format!("{} lost {g} ms", hms(a)))
        .collect();
    s += &format!("repeated acks: {}\n", fmt_r.join(", "));
    let cuts: Vec<String> = sim.cuts.iter().map(|&c| hms(c)).collect();
    s += &format!("delivery ended at: {}\n", cuts.join(", "));
    let tr_in: Vec<String> = sim
        .world
        .trades
        .iter()
        .filter(|t| floor_minute(t.t) == minute)
        .map(|t| format!("{} {}{}", hms(t.t), if t.buy { "+" } else { "-" }, t.sz))
        .collect();
    s += &format!("true trades of {}: {}\n", hms(minute), tr_in.join(" "));
    s += "inputs (t = true delivery time):\n";
    for (at, line) in &tr {
        let near = *at >= minute - 3 * M && *at <= minute + 3 * M;
        let marker = line.contains("connected") || line.contains("ack") || line.contains("->");
        if near || (marker && *at >= minute - 15 * M && *at <= minute + 5 * M) {
            s += line;
            s.push('\n');
        }
    }
    s
}

// ---------------------------------------------------------------- sweep

#[derive(Default)]
struct Summary {
    runs: u64,
    eligible: usize,
    eligible_stored: usize,
    stored: usize,
    fp_covered: usize,
    late_trades: usize,
    failures: Vec<Violation>,
    failed_runs: u64,
    /// Failed runs by the kind of their first violation.
    kinds: BTreeMap<&'static str, u64>,
}

fn sweep(from: u64, n: u64, lossy: bool) -> Summary {
    let threads = std::thread::available_parallelism().map_or(4, |x| x.get() as u64);
    let parts: Vec<Summary> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|k| {
                s.spawn(move || {
                    let mut sum = Summary::default();
                    let mut seed = from + k;
                    while seed < from + n {
                        let o = run_seed(seed, lossy);
                        sum.runs += 1;
                        sum.eligible += o.eligible;
                        sum.eligible_stored += o.eligible_stored;
                        sum.stored += o.stored;
                        sum.fp_covered += o.fp_covered;
                        sum.late_trades += o.late_trades;
                        if !o.violations.is_empty() {
                            sum.failed_runs += 1;
                            *sum.kinds.entry(o.violations[0].kind).or_default() += 1;
                            if sum.failures.len() < 20 {
                                sum.failures.extend(o.violations.into_iter().take(2));
                            }
                        }
                        seed += threads;
                    }
                    sum
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().expect("worker")).collect()
    });
    let mut all = Summary::default();
    for p in parts {
        all.runs += p.runs;
        all.eligible += p.eligible;
        all.eligible_stored += p.eligible_stored;
        all.stored += p.stored;
        all.fp_covered += p.fp_covered;
        all.late_trades += p.late_trades;
        all.failed_runs += p.failed_runs;
        for (k, n) in p.kinds {
            *all.kinds.entry(k).or_default() += n;
        }
        all.failures.extend(p.failures);
    }
    all.failures.sort_by_key(|v| (v.seed, v.minute));
    all
}

fn report(sum: &Summary, label: &str, lossy: bool) -> f64 {
    let share = sum.eligible_stored as f64 / sum.eligible.max(1) as f64;
    println!(
        "{label}: {} runs, {} minutes stored, {} covered by the footprint, {} of {} fully delivered minutes stored ({:.1}%), {} runs failed",
        sum.runs,
        sum.stored,
        sum.fp_covered,
        sum.eligible_stored,
        sum.eligible,
        share * 100.0,
        sum.failed_runs
    );
    for (k, n) in &sum.kinds {
        let first = sum.failures.iter().find(|v| v.kind == *k);
        let at = first.map_or(String::new(), |v| {
            format!(", first kept seed {} minute {}", v.seed, hms(v.minute))
        });
        println!("  {n} runs: {k}{at}");
    }
    for v in sum.failures.iter().take(3) {
        println!(
            "FAIL seed {} minute {}: {}. stored buy {} sell {}, true buy {} sell {}",
            v.seed,
            hms(v.minute),
            v.kind,
            v.stored.0,
            v.stored.1,
            v.truth.0,
            v.truth.1
        );
    }
    if let Some(v) = sum.failures.first() {
        println!("{}", dump(v.seed, v.minute, lossy));
    }
    share
}

fn report_and_assert(sum: &Summary, label: &str) {
    let share = report(sum, label, false);
    assert_eq!(sum.failed_runs, 0, "the recorder stored a wrong minute");
    assert!(
        share >= 0.5,
        "only {:.1}% of fully delivered minutes were stored",
        share * 100.0
    );
    // Only minutes closed before the first recorded trade go uncovered.
    assert!(
        sum.fp_covered as f64 >= 0.9 * sum.stored as f64,
        "the footprint covers only {} of {} stored minutes",
        sum.fp_covered,
        sum.stored
    );
}

#[test]
fn model_every_stored_minute_matches_the_world_20k_seeds() {
    let t0 = std::time::Instant::now();
    let sum = sweep(0, 20_000, false);
    report_and_assert(&sum, "model 20k");
    println!("took {:.2} s", t0.elapsed().as_secs_f64());
}

#[test]
#[ignore = "soak: 500,000 seeds"]
fn model_soak_500k_seeds() {
    let t0 = std::time::Instant::now();
    let sum = sweep(1_000_000, 500_000, false);
    report_and_assert(&sum, "model soak");
    println!("took {:.2} s", t0.elapsed().as_secs_f64());
}

fn assert_late(sum: &Summary, label: &str) {
    report(sum, label, false);
    println!("  {} late trades amended a closed minute", sum.late_trades);
    assert_eq!(
        sum.failed_runs, 0,
        "the footprint disagreed with its minute"
    );
    assert!(sum.late_trades > 0, "no late trade reached a closed minute");
}

#[test]
fn model_late_trades_amend_the_footprint_5k_seeds() {
    assert_late(&sweep(LATE_SEED, 5_000, false), "model late 5k");
}

#[test]
#[ignore = "soak: 200,000 late-trade seeds"]
fn model_soak_late_200k_seeds() {
    let t0 = std::time::Instant::now();
    assert_late(
        &sweep(LATE_SEED + 1_000_000, 200_000, false),
        "model late soak",
    );
    println!("took {:.2} s", t0.elapsed().as_secs_f64());
}

/// Replays one seed with every input printed:
/// `FLOW_MODEL_SEED=123 cargo test -p kronos-terminal model_replay -- --ignored --nocapture`
#[test]
#[ignore = "replay helper"]
fn model_replay_one_seed() {
    let seed = std::env::var("FLOW_MODEL_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let lossy = std::env::var("FLOW_MODEL_LOSSY").is_ok();
    let o = run_seed(seed, lossy);
    let minute = o.violations.first().map_or(i64::MIN, |v| v.minute);
    let sim = build(seed, lossy);
    let mut rec = Recorder::new("BTC");
    let mut tr = Vec::new();
    feed(&sim, &mut rec, Some(&mut tr));
    for (_, line) in &tr {
        println!("{line}");
    }
    if minute != i64::MIN {
        println!("{}", dump(seed, minute, lossy));
    }
    for v in &o.violations {
        println!("{v:?}");
    }
    println!(
        "stored {} minutes, {} of {} fully delivered",
        o.stored, o.eligible_stored, o.eligible
    );
}

#[test]
fn model_a_plain_run_stores_the_true_minutes() {
    // Seed 0 must store something, so the oracle is not checking nothing.
    let o = run_seed(0, false);
    assert!(o.stored > 0, "seed 0 stored nothing");
    assert!(o.violations.is_empty(), "{:?}", o.violations);
}

/// Out of spec on purpose: a repeated ack after trades went missing on a live
/// connection while quotes kept flowing. Measures the residual risk; never fails.
#[test]
#[ignore = "exploration of an out-of-spec fault"]
fn model_explore_trades_lost_before_a_repeated_ack() {
    let sum = sweep(0, 20_000, true);
    report(&sum, "lossy repeated ack (out of spec)", true);
}
