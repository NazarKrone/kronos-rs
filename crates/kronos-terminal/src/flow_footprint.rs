// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Taker buy and sell volume per price level inside each recorded minute.
//!
//! The footprint is a finer breakdown of the minutes in `flow_store`. The
//! recorder in `flow` fills both in the same step, so a minute the footprint
//! covers always sums to the minute stored there.
//!
//! Price keys: a coin has one price step, chosen from its first recorded
//! trade and kept in the file's first line. When the price moves more than
//! tenfold away from what the step was chosen for, the footprint starts over:
//! a new step, a file holding only the new step line, and no minute covered
//! before the first one whose trades all have keys of the new step. A trade's key is
//! floor(price / step) computed on decimals: the price is read as the shortest
//! decimal that gives back the same f64 (the exchange sends decimal strings,
//! so this is the price it sent) and the division is done on integers. So
//! 0.3 with a step of 0.1 is key 3, although 0.3 / 0.1 in f64 is 2.99999...
//!
//! The file `footprint-<coin>.csv`:
//!
//! ```text
//! # step=10
//! <minute_ms>,<key>,<buy>,<sell>     a price row
//! <minute_ms>,total,<buy>,<sell>     the seal: the sums of the rows above
//! ```
//!
//! A minute is written as one block, its rows and then its seal. For each
//! minute and key, and for each seal, the last line wins. A minute is covered
//! only when its last seal equals the sum of its last rows. A minute with no
//! trades is a seal of zeros without rows, so "covered, no trades" survives a
//! restart, and a block cut short by a crash or a failed write is not covered.
//! An amended minute is written again as a whole block.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::Path;

pub use crate::flow_store::MINUTE_MS;
use crate::flow_store::{Appender, FLUSH_BATCH, read_whole_lines, write_atomic};

/// Newest minutes kept: 14 days.
pub const FP_KEEP_MINUTES: usize = 20_160;
/// At load the file is rewritten when it holds more than twice the lines
/// kept plus this many.
pub const FP_COMPACT_SLACK: usize = 50_000;
/// Unwritten minutes kept in memory when the disk keeps failing.
const FP_MAX_UNSAVED: usize = 5_000;
/// Largest relative difference between footprint sums and the stored minute:
/// the two add the same trades in a different order, so they differ by
/// rounding at most.
pub const FP_MATCH: f64 = 1e-9;
/// The step aims at this share of the price.
const STEP_SHARE: f64 = 0.0002;
/// A step this many times larger or smaller than its aim is replaced.
pub const RESTEP_RATIO: f64 = 10.0;
const SEAL: &str = "total";
const STEP_LINE: &str = "# step=";

/// A price step of 1, 2 or 5 times a power of ten, held exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PriceStep {
    /// 1, 2 or 5.
    mant: u8,
    exp: i32,
}

impl PriceStep {
    /// The largest step that is at most 0.02% of `px`. None for a price that
    /// is not a positive number or has too many digits.
    pub fn for_price(px: f64) -> Option<Self> {
        if !(px.is_finite() && px > 0.0) {
            return None;
        }
        let (n, places) = decimal(&px.to_string())?;
        // 0.02% of n / 10^places is 2n / 10^(places + 4).
        let twice = n.checked_mul(2)?;
        let k = twice.ilog10();
        let mant = match twice / pow10(i64::from(k))? {
            5.. => 5,
            2..=4 => 2,
            _ => 1,
        };
        let exp = i32::try_from(i64::from(k) - i64::from(places) - 4).ok()?;
        Some(Self { mant, exp })
    }

    /// The step as written in the file's first line, read back exactly.
    pub fn parse(text: &str) -> Option<Self> {
        let (mut n, places) = decimal(text)?;
        let mut exp = -i32::try_from(places).ok()?;
        // At most 38 rounds: n is below 10^39.
        while n != 0 && n % 10 == 0 {
            n /= 10;
            exp += 1;
        }
        let mant = match n {
            1 | 2 | 5 => n as u8,
            _ => return None,
        };
        Some(Self { mant, exp })
    }

    /// floor(px / step) on the decimal price. None for a price that is not a
    /// positive number or whose key does not fit.
    pub fn key(&self, px: f64) -> Option<i64> {
        if !(px.is_finite() && px > 0.0) {
            return None;
        }
        let (n, places) = decimal(&px.to_string())?;
        // px / step = n / (mant * 10^shift)
        let shift = i64::from(self.exp) + i64::from(places);
        let mant = i128::from(self.mant);
        let key = if shift >= 0 {
            // A divisor too large for i128 is larger than n: the key is 0.
            pow10(shift)
                .and_then(|p| p.checked_mul(mant))
                .map_or(0, |div| n / div)
        } else {
            pow10(-shift)?.checked_mul(n)? / mant
        };
        i64::try_from(key).ok()
    }

    /// The lowest price of a key's row (for display).
    pub fn price_of(&self, key: i64) -> f64 {
        let units = (i128::from(key) * i128::from(self.mant)) as f64;
        let scale = 10f64.powi(self.exp.abs());
        if self.exp >= 0 {
            units * scale
        } else {
            units / scale
        }
    }

    pub fn value(&self) -> f64 {
        self.price_of(1)
    }

    /// The step is more than `RESTEP_RATIO` times larger or smaller than
    /// 0.02% of `px`: rows would be too coarse to read or too many to keep.
    /// False for a price that is not a positive number.
    pub fn far_from(&self, px: f64) -> bool {
        let ratio = self.value() / (px * STEP_SHARE);
        ratio.is_finite() && ratio > 0.0 && !(1.0 / RESTEP_RATIO..=RESTEP_RATIO).contains(&ratio)
    }
}

impl std::fmt::Display for PriceStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let zeros = |n: i32| "0".repeat(n.unsigned_abs() as usize);
        if self.exp >= 0 {
            write!(f, "{}{}", self.mant, zeros(self.exp))
        } else {
            write!(f, "0.{}{}", zeros(self.exp + 1), self.mant)
        }
    }
}

/// A plain decimal such as "59006" or "0.0123" as its digits and its number
/// of decimal places. No sign, no exponent, at most 38 digits.
fn decimal(text: &str) -> Option<(i128, u32)> {
    let (int, frac) = text.split_once('.').unwrap_or((text, ""));
    let digits = || int.bytes().chain(frac.bytes());
    if int.is_empty() || !digits().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = digits().try_fold(0i128, |n, b| {
        n.checked_mul(10)?.checked_add(i128::from(b - b'0'))
    })?;
    Some((n, u32::try_from(frac.len()).ok()?))
}

fn pow10(k: i64) -> Option<i128> {
    10i128.checked_pow(u32::try_from(k).ok()?)
}

/// Taker volume at one price key inside one minute (base units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FpRow {
    pub minute_ms: i64,
    pub key: i64,
    pub buy: f64,
    pub sell: f64,
}

/// One display row of a candle: taker volume at prices from `price_lo` up to
/// `price_hi` (not included).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FpCell {
    pub price_lo: f64,
    pub price_hi: f64,
    pub buy: f64,
    pub sell: f64,
}

/// Price key to (buy, sell) inside one minute.
pub type PriceRows = BTreeMap<i64, (f64, f64)>;

/// Footprint totals and a minute agree up to rounding.
pub fn same_volume(a: f64, b: f64) -> bool {
    (a - b).abs() <= FP_MATCH * a.abs().max(b.abs())
}

pub struct Footprint {
    coin: String,
    step: Option<PriceStep>,
    /// The file exists but could not be read or has no readable step line:
    /// nothing is recorded or written for this coin, so the file stays as it is.
    blocked: bool,
    /// The file starts with its step line.
    step_on_disk: bool,
    /// Rows of covered minutes, sorted by (minute, key), no duplicates.
    rows: Vec<FpRow>,
    /// Covered minutes, sorted. A covered minute without rows had no trades.
    covered: Vec<i64>,
    /// Minutes before this one are never covered: they may hold trades keyed
    /// with an older step.
    from_minute: i64,
    /// Minutes whose block is not written yet.
    unsaved: BTreeSet<i64>,
    /// Unsaved minutes with an older block that may be on disk.
    amended: BTreeSet<i64>,
    out: Appender,
    notes: Vec<String>,
    version: u64,
}

impl Footprint {
    /// A footprint with no file.
    pub fn new(coin: &str) -> Self {
        Self {
            coin: coin.to_string(),
            step: None,
            blocked: false,
            step_on_disk: false,
            rows: Vec::new(),
            covered: Vec::new(),
            from_minute: i64::MIN,
            unsaved: BTreeSet::new(),
            amended: BTreeSet::new(),
            out: Appender::new(None),
            notes: Vec::new(),
            version: 0,
        }
    }

    /// Loads `footprint-<coin>.csv` from `dir` (a missing file is fine) and
    /// keeps saving into it.
    pub fn open(coin: &str, dir: Option<&Path>) -> Self {
        let mut fp = Self::new(coin);
        let Some(dir) = dir else { return fp };
        let path = dir.join(footprint_file_name(coin));
        let label = format!("Footprint file for {coin}");
        match read_whole_lines(&path, &label, &mut fp.notes) {
            Ok(Some(text)) => fp.load_text(&path, &text),
            Ok(None) => {}
            // Already in the notes. The file may hold a step this program
            // cannot see, so nothing is added to it.
            Err(_) => fp.blocked = true,
        }
        fp.out = Appender::new(Some(path));
        fp
    }

    fn load_text(&mut self, path: &Path, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let Some(p) = parse_footprint(text) else {
            self.blocked = true;
            self.notes.push(format!(
                "Footprint file for {}: the first line gives no price step, so no footprint is recorded.",
                self.coin
            ));
            return;
        };
        self.note_skipped(p.bad, p.unsealed);
        self.step = Some(p.step);
        self.step_on_disk = true;
        (self.rows, self.covered) = keep_newest(p.rows, p.covered, FP_KEEP_MINUTES);
        let kept = 1 + self.rows.len() + self.covered.len();
        if p.lines > 2 * kept + FP_COMPACT_SLACK
            && let Err(e) = write_atomic(path, &self.render_all())
        {
            self.notes
                .push(format!("Could not compact {}: {e}", path.display()));
        }
    }

    fn note_skipped(&mut self, bad: usize, unsealed: usize) {
        if bad > 0 {
            self.notes.push(format!(
                "Footprint file for {}: skipped {bad} unreadable lines.",
                self.coin
            ));
        }
        if unsealed > 0 {
            self.notes.push(format!(
                "Footprint file for {}: left out {unsealed} minutes not written in full.",
                self.coin
            ));
        }
    }

    /// Messages for the log. Empties the list.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// Grows each time a minute is covered, changed or left out.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn step(&self) -> Option<PriceStep> {
        self.step
    }

    /// Closing minutes are covered: a step is set and the file is usable.
    pub fn recording(&self) -> bool {
        self.step.is_some() && !self.blocked
    }

    pub fn blocked(&self) -> bool {
        self.blocked
    }

    /// Takes `step` when there is none yet. False when the step is already
    /// set (it never changes) or the file is not usable.
    pub fn adopt_step(&mut self, step: PriceStep) -> bool {
        if self.blocked || self.step.is_some() {
            return false;
        }
        self.step = Some(step);
        true
    }

    #[cfg(test)]
    pub fn rows(&self) -> &[FpRow] {
        &self.rows
    }

    pub fn covered(&self) -> &[i64] {
        &self.covered
    }

    pub fn covers(&self, minute_ms: i64) -> bool {
        self.covered.binary_search(&minute_ms).is_ok()
    }

    pub fn minute_rows(&self, minute_ms: i64) -> &[FpRow] {
        &self.rows[minute_range(&self.rows, minute_ms)]
    }

    /// Summed (buy, sell) of a minute's rows, in key order.
    pub fn minute_sum(&self, minute_ms: i64) -> (f64, f64) {
        sum_of(self.minute_rows(minute_ms))
    }

    /// A minute closed while recording; `rows` are all of its trades. Does
    /// nothing while not recording.
    pub fn close(&mut self, minute_ms: i64, rows: PriceRows) {
        if !self.recording() || minute_ms < self.from_minute {
            return;
        }
        let range = minute_range(&self.rows, minute_ms);
        self.rows.splice(range, to_rows(minute_ms, &rows));
        match self.covered.binary_search(&minute_ms) {
            Ok(_) => {
                self.amended.insert(minute_ms);
            }
            Err(i) => self.covered.insert(i, minute_ms),
        }
        self.changed(minute_ms);
    }

    /// Late trades of a covered minute, added to its rows. A minute the
    /// footprint does not cover stays uncovered.
    pub fn amend(&mut self, minute_ms: i64, add: &PriceRows) {
        if !self.covers(minute_ms) || add.is_empty() {
            return;
        }
        let range = minute_range(&self.rows, minute_ms);
        let mut merged: PriceRows = self.rows[range.clone()]
            .iter()
            .map(|r| (r.key, (r.buy, r.sell)))
            .collect();
        for (key, (buy, sell)) in add {
            let slot = merged.entry(*key).or_insert((0.0, 0.0));
            *slot = (slot.0 + buy, slot.1 + sell);
        }
        self.rows.splice(range, to_rows(minute_ms, &merged));
        self.amended.insert(minute_ms);
        self.changed(minute_ms);
    }

    /// Stops covering the minutes in `bad` (sorted; they disagree with the
    /// minute store), in one pass over the rows however many there are.
    pub fn uncover_all(&mut self, bad: &[i64]) {
        let gone = |t: &i64| bad.binary_search(t).is_ok();
        let before = self.covered.len();
        self.covered.retain(|t| !gone(t));
        if self.covered.len() == before {
            return;
        }
        self.rows.retain(|r| !gone(&r.minute_ms));
        self.unsaved.retain(|t| !gone(t));
        self.amended.retain(|t| !gone(t));
        self.version += 1;
    }

    /// Starts over with `step`: every row and covered minute is dropped, the
    /// file is replaced by the new step line, and no minute before
    /// `from_minute` is covered. When the file cannot be replaced nothing
    /// more is recorded, so the old file is never mixed with the new step.
    pub fn restep(&mut self, step: PriceStep, from_minute: i64) {
        if self.blocked {
            return;
        }
        let old = self.step.map_or(String::new(), |s| s.to_string());
        self.rows.clear();
        self.covered.clear();
        self.unsaved.clear();
        self.amended.clear();
        self.from_minute = from_minute;
        self.version += 1;
        if let Some(path) = self.out.path()
            && let Err(e) = write_atomic(path, &format!("{STEP_LINE}{step}\n"))
        {
            self.blocked = true;
            self.notes.push(format!(
                "Could not start the footprint file for {} over: {e}. No footprint is recorded.",
                self.coin
            ));
            return;
        }
        self.step = Some(step);
        self.step_on_disk = self.out.has_dir();
        self.notes.push(format!(
            "Footprint for {}: the price moved far from the price step {old}, so the footprint starts over with step {step}.",
            self.coin
        ));
    }

    fn changed(&mut self, minute_ms: i64) {
        self.unsaved.insert(minute_ms);
        if self.unsaved.len() > FP_MAX_UNSAVED {
            self.drop_one_unsaved();
        }
        if self.covered.len() > FP_KEEP_MINUTES + 1_000 {
            let cut = self.covered.len() - FP_KEEP_MINUTES;
            let first = self.covered[cut];
            self.covered.drain(..cut);
            let old = self.rows.partition_point(|r| r.minute_ms < first);
            self.rows.drain(..old);
        }
        self.version += 1;
    }

    /// Makes room in a full unsaved list, the same way the minute store does:
    /// the oldest minute that is not an amendment goes first.
    fn drop_one_unsaved(&mut self) {
        let t = self
            .unsaved
            .iter()
            .find(|t| !self.amended.contains(t))
            .or_else(|| self.unsaved.iter().next())
            .copied();
        if let Some(t) = t {
            self.unsaved.remove(&t);
            self.amended.remove(&t);
        }
    }

    /// The footprint of `minutes` minutes from `open_ms` in display rows of
    /// height `row_step` (a whole multiple of the step), highest price first,
    /// rows with no volume left out. None unless every minute is covered.
    pub fn cells(&self, open_ms: i64, minutes: usize, row_step: f64) -> Option<Vec<FpCell>> {
        let step = self.step?;
        let per = rows_per_cell(step, row_step)?;
        let end = open_ms.checked_add(i64::try_from(minutes).ok()?.checked_mul(MINUTE_MS)?)?;
        if !self.covers_run(open_ms, minutes) {
            return None;
        }
        let lo = self.rows.partition_point(|r| r.minute_ms < open_ms);
        let hi = self.rows.partition_point(|r| r.minute_ms < end);
        let mut merged: PriceRows = BTreeMap::new();
        for r in &self.rows[lo..hi] {
            let slot = merged.entry(r.key.div_euclid(per)).or_insert((0.0, 0.0));
            *slot = (slot.0 + r.buy, slot.1 + r.sell);
        }
        merged
            .into_iter()
            .rev()
            .filter(|(_, (buy, sell))| buy + sell > 0.0)
            .map(|(cell, (buy, sell))| {
                let low = cell.checked_mul(per)?;
                Some(FpCell {
                    price_lo: step.price_of(low),
                    price_hi: step.price_of(low.checked_add(per)?),
                    buy,
                    sell,
                })
            })
            .collect()
    }

    /// Every minute of `minutes` minutes from `open_ms` is covered.
    fn covers_run(&self, open_ms: i64, minutes: usize) -> bool {
        let i = self.covered.partition_point(|t| *t < open_ms);
        let Some(run) = self.covered.get(i..i + minutes) else {
            return false;
        };
        // Sorted and unique: first and last matching means none is missing.
        let last = open_ms + (minutes as i64 - 1) * MINUTE_MS;
        minutes > 0 && run[0] == open_ms && run[minutes - 1] == last
    }

    /// Writes the next batch of unsaved minutes. With no cache folder they are
    /// dropped and the first time says so. After a failed write the disk is
    /// left alone for the retry wait. Returns a log line or None.
    pub fn flush_at(&mut self, now_ms: i64) -> Option<String> {
        if self.unsaved.is_empty() {
            return None;
        }
        if !self.out.has_dir() {
            return self.drop_unsaved();
        }
        if self.out.waiting(now_ms) {
            return None;
        }
        self.write_batch(now_ms)
    }

    /// Writes everything left, for when the coin changes. Makes one real
    /// attempt even inside the retry wait and stops at the first failure.
    pub fn flush_all(&mut self, now_ms: i64) -> Option<String> {
        if self.unsaved.is_empty() {
            return None;
        }
        if !self.out.has_dir() {
            return self.drop_unsaved();
        }
        let mut note = None;
        // Each round writes at least one minute.
        for _ in 0..self.unsaved.len() {
            note = note.or(self.write_batch(now_ms));
            if self.out.failed() || self.unsaved.is_empty() {
                break;
            }
        }
        note
    }

    fn drop_unsaved(&mut self) -> Option<String> {
        self.unsaved.clear();
        self.amended.clear();
        self.out.first_no_dir().then(|| {
            format!(
                "No cache folder, so the footprint for {} is not saved to disk.",
                self.coin
            )
        })
    }

    /// One append of about `FLUSH_BATCH` lines, whole minutes only, after the
    /// step line when the file does not have it yet.
    fn write_batch(&mut self, now_ms: i64) -> Option<String> {
        // Minutes are covered only once a step is set, so it is set here.
        let step = self.step?;
        let (minutes, blocks) = self.next_batch();
        let text = if self.step_on_disk {
            blocks
        } else {
            format!("{STEP_LINE}{step}\n{blocks}")
        };
        match self.out.append(&text, now_ms, "the footprint") {
            Ok(()) => {
                for t in &minutes {
                    self.unsaved.remove(t);
                    self.amended.remove(t);
                }
                self.step_on_disk = true;
                None
            }
            Err(note) => note,
        }
    }

    fn next_batch(&self) -> (Vec<i64>, String) {
        let (mut minutes, mut text, mut lines) = (Vec::new(), String::new(), 0);
        for &t in &self.unsaved {
            // A minute trimmed from memory since is skipped, never written empty.
            if self.covers(t) {
                let rows = self.minute_rows(t);
                text.push_str(&render_block(t, rows));
                lines += rows.len() + 1;
            }
            minutes.push(t);
            if lines >= FLUSH_BATCH {
                break;
            }
        }
        (minutes, text)
    }

    fn render_all(&self) -> String {
        let mut text = self
            .step
            .map_or(String::new(), |s| format!("{STEP_LINE}{s}\n"));
        for &t in &self.covered {
            text.push_str(&render_block(t, self.minute_rows(t)));
        }
        text
    }
}

/// `footprint-<coin>.csv`, with the same coin-name sanitising as the candle cache.
pub fn footprint_file_name(coin: &str) -> String {
    format!("footprint-{}.csv", crate::data::safe_coin(coin))
}

/// Indexes of one minute's rows in rows sorted by (minute, key).
fn minute_range(rows: &[FpRow], minute_ms: i64) -> Range<usize> {
    let lo = rows.partition_point(|r| r.minute_ms < minute_ms);
    let hi = rows.partition_point(|r| r.minute_ms <= minute_ms);
    lo..hi
}

fn sum_of(rows: &[FpRow]) -> (f64, f64) {
    rows.iter()
        .fold((0.0, 0.0), |(b, s), r| (b + r.buy, s + r.sell))
}

fn to_rows(minute_ms: i64, rows: &PriceRows) -> Vec<FpRow> {
    rows.iter()
        .map(|(&key, &(buy, sell))| FpRow {
            minute_ms,
            key,
            buy,
            sell,
        })
        .collect()
}

/// How many file steps one display row holds, or None when `row_step` is not
/// a whole multiple of the step of at least one.
fn rows_per_cell(step: PriceStep, row_step: f64) -> Option<i64> {
    let ratio = row_step / step.value();
    let per = ratio.round();
    let whole =
        ratio.is_finite() && (1.0..=1e15).contains(&per) && (ratio - per).abs() <= 1e-9 * per;
    whole.then_some(per as i64)
}

/// The newest `keep` covered minutes and their rows.
fn keep_newest(rows: Vec<FpRow>, covered: Vec<i64>, keep: usize) -> (Vec<FpRow>, Vec<i64>) {
    if covered.len() <= keep {
        return (rows, covered);
    }
    let kept = covered[covered.len() - keep..].to_vec();
    let first = kept[0];
    (
        rows.into_iter().filter(|r| r.minute_ms >= first).collect(),
        kept,
    )
}

/// A minute's rows, then its seal with their sums.
fn render_block(minute_ms: i64, rows: &[FpRow]) -> String {
    let mut text: String = rows
        .iter()
        .map(|r| format!("{minute_ms},{},{},{}\n", r.key, r.buy, r.sell))
        .collect();
    let (buy, sell) = sum_of(rows);
    text.push_str(&format!("{minute_ms},{SEAL},{buy},{sell}\n"));
    text
}

pub struct ParsedFp {
    pub step: PriceStep,
    /// Rows of the covered minutes, sorted by (minute, key).
    pub rows: Vec<FpRow>,
    /// Sealed minutes, sorted.
    pub covered: Vec<i64>,
    /// Non-empty lines read, the step line included.
    pub lines: usize,
    pub bad: usize,
    /// Minutes with rows or a seal that are not covered.
    pub unsealed: usize,
}

enum Line {
    Row(i64, i64, f64, f64),
    Seal(i64, f64, f64),
}

fn parse_line(line: &str) -> Option<Line> {
    let mut it = line.split(',');
    let minute: i64 = it.next()?.trim().parse().ok()?;
    let key = it.next()?.trim();
    let buy: f64 = it.next()?.trim().parse().ok()?;
    let sell: f64 = it.next()?.trim().parse().ok()?;
    let ok = it.next().is_none()
        && minute % MINUTE_MS == 0
        && buy.is_finite()
        && sell.is_finite()
        && buy >= 0.0
        && sell >= 0.0;
    if !ok {
        return None;
    }
    if key == SEAL {
        return Some(Line::Seal(minute, buy, sell));
    }
    key.parse().ok().map(|k| Line::Row(minute, k, buy, sell))
}

/// Reads a footprint file. None when the first non-empty line is not a step
/// line. Bad lines are counted and skipped; for each minute and key, and for
/// each seal, the last line wins; only sealed minutes are kept.
pub fn parse_footprint(text: &str) -> Option<ParsedFp> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let step = PriceStep::parse(lines.next()?.strip_prefix(STEP_LINE)?)?;
    let mut rows: BTreeMap<(i64, i64), (f64, f64)> = BTreeMap::new();
    let mut seals: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    let (mut n, mut bad) = (1, 0);
    for line in lines {
        n += 1;
        match parse_line(line) {
            Some(Line::Row(t, k, b, s)) => {
                rows.insert((t, k), (b, s));
            }
            Some(Line::Seal(t, b, s)) => {
                seals.insert(t, (b, s));
            }
            None => bad += 1,
        }
    }
    let all: Vec<FpRow> = rows
        .into_iter()
        .map(|((minute_ms, key), (buy, sell))| FpRow {
            minute_ms,
            key,
            buy,
            sell,
        })
        .collect();
    let mut seen: BTreeSet<i64> = all.iter().map(|r| r.minute_ms).collect();
    seen.extend(seals.keys());
    let covered: Vec<i64> = seals
        .into_iter()
        .filter(|(t, total)| sum_of(&all[minute_range(&all, *t)]) == *total)
        .map(|(t, _)| t)
        .collect();
    let kept = all
        .into_iter()
        .filter(|r| covered.binary_search(&r.minute_ms).is_ok())
        .collect();
    Some(ParsedFp {
        step,
        rows: kept,
        unsealed: seen.len() - covered.len(),
        covered,
        lines: n,
        bad,
    })
}

#[cfg(test)]
#[path = "flow_footprint_tests.rs"]
mod tests;
