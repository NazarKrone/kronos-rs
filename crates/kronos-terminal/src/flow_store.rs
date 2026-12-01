// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Closed minutes of recorded taker buy / sell volume and their file.
//!
//! The store only holds minutes the recorder in `flow` proved complete. This
//! module knows nothing about the stream: it keeps the minutes sorted, answers
//! "is this candle fully recorded", checks a split against the candle volume and
//! appends new minutes to `flow-<coin>.csv` in small batches.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use kronos_core::Bar;

pub const MINUTE_MS: i64 = 60_000;
/// Wait after a failed write before the disk is tried again.
pub const RETRY_WRITE_MS: i64 = 30_000;
pub const KEEP_MINUTES: usize = 400_000;
pub const COMPACT_LINES: usize = 500_000;
/// Largest share by which recorded buy + sell may differ from the candle volume.
pub const MAX_MISMATCH: f64 = 0.02;
/// Differences below this are rounding, whatever the share.
const TINY_VOLUME: f64 = 1e-9;
/// Lines written to disk per call, so a frame never waits on a big write.
pub const FLUSH_BATCH: usize = 200;
/// Unwritten minutes kept in memory when the disk keeps failing.
const MAX_UNSAVED: usize = 5_000;

/// Taker volume of one complete minute (base units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Minute {
    pub t_ms: i64,
    pub buy: f64,
    pub sell: f64,
}

pub fn floor_minute(t: i64) -> i64 {
    t.div_euclid(MINUTE_MS) * MINUTE_MS
}

/// Where a store appends its lines and how its last write went. The minute
/// store and the footprint store each own one, so both save the same way.
pub struct Appender {
    path: Option<PathBuf>,
    failed: bool,
    /// Do not write to disk before this local time (after a failed write).
    retry_at_ms: i64,
    said_no_dir: bool,
}

impl Appender {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            failed: false,
            retry_at_ms: 0,
            said_no_dir: false,
        }
    }

    pub fn has_dir(&self) -> bool {
        self.path.is_some()
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    /// The last write failed and the retry wait has not passed.
    pub fn waiting(&self, now_ms: i64) -> bool {
        self.failed && now_ms < self.retry_at_ms
    }

    /// True the first time only: say once that there is no cache folder.
    pub fn first_no_dir(&mut self) -> bool {
        !std::mem::replace(&mut self.said_no_dir, true)
    }

    /// Appends whole lines with `append_file`. Err carries a log line the
    /// first time writing fails; later failures stay quiet. `what` names the
    /// data in that line. Without a folder nothing is written and the Err
    /// carries no line: callers check `has_dir` first and say it themselves.
    pub fn append(&mut self, text: &str, now_ms: i64, what: &str) -> Result<(), Option<String>> {
        let Some(path) = self.path.as_deref() else {
            return Err(None);
        };
        match append_file(path, text) {
            Ok(()) => {
                self.failed = false;
                Ok(())
            }
            Err(e) => {
                self.retry_at_ms = now_ms + RETRY_WRITE_MS;
                let first = !self.failed;
                self.failed = true;
                Err(first.then(|| format!("Could not save {what} to {}: {e}", path.display())))
            }
        }
    }
}

pub struct Store {
    coin: String,
    /// Complete minutes, sorted by time, no duplicates.
    minutes: Vec<Minute>,
    /// Minutes not written yet. Keyed by time, so a minute changed twice before
    /// a flush is written once.
    unsaved: BTreeMap<i64, Minute>,
    /// Unsaved minutes that replaced a stored one. An older copy may be on
    /// disk, and only writing this one replaces it there.
    amended: BTreeSet<i64>,
    out: Appender,
    notes: Vec<String>,
    version: u64,
    /// (candle open, step) of candles rejected by the integrity check.
    rejected: RefCell<BTreeSet<(i64, i64)>>,
}

impl Store {
    pub fn new(coin: &str) -> Self {
        Self {
            coin: coin.to_string(),
            minutes: Vec::new(),
            unsaved: BTreeMap::new(),
            amended: BTreeSet::new(),
            out: Appender::new(None),
            notes: Vec::new(),
            version: 0,
            rejected: RefCell::new(BTreeSet::new()),
        }
    }

    /// A store that already holds these minutes (sorted, duplicates resolved).
    #[cfg(test)]
    pub fn from_minutes(coin: &str, minutes: Vec<Minute>) -> Self {
        Self {
            minutes: normalise(minutes),
            ..Self::new(coin)
        }
    }

    /// Loads `flow-<coin>.csv` from `dir` (a missing file is fine) and keeps
    /// saving into it. A file past the line limit is rewritten compact.
    pub fn open(coin: &str, dir: Option<&Path>) -> Self {
        let mut s = Self::new(coin);
        let Some(dir) = dir else { return s };
        let path = dir.join(flow_file_name(coin));
        let label = format!("Order flow file for {coin}");
        if let Ok(Some(text)) = read_whole_lines(&path, &label, &mut s.notes) {
            s.load_text(&path, &text);
        }
        s.out = Appender::new(Some(path));
        s
    }

    fn load_text(&mut self, path: &Path, text: &str) {
        let parsed = parse_minutes(text);
        if parsed.bad > 0 {
            self.notes.push(format!(
                "Order flow file for {}: skipped {} unreadable lines.",
                self.coin, parsed.bad
            ));
        }
        self.minutes = keep_newest(parsed.minutes, KEEP_MINUTES);
        if parsed.lines > COMPACT_LINES
            && let Err(e) = write_atomic(path, &render_minutes(&self.minutes))
        {
            self.notes
                .push(format!("Could not compact {}: {e}", path.display()));
        }
    }

    pub fn coin(&self) -> &str {
        &self.coin
    }

    /// Messages for the log. Empties the list.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// Grows each time a minute is stored or changed.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn minutes(&self) -> &[Minute] {
        &self.minutes
    }

    pub fn rejected(&self) -> usize {
        self.rejected.borrow().len()
    }

    #[cfg(test)]
    pub fn unsaved_len(&self) -> usize {
        self.unsaved.len()
    }

    pub fn get(&self, t_ms: i64) -> Option<Minute> {
        let i = self.minutes.partition_point(|m| m.t_ms < t_ms);
        self.minutes.get(i).filter(|m| m.t_ms == t_ms).copied()
    }

    /// Stores a minute, or replaces the stored one with the same time.
    pub fn put(&mut self, m: Minute) {
        let i = self.minutes.partition_point(|x| x.t_ms < m.t_ms);
        match self.minutes.get(i) {
            Some(x) if x.t_ms == m.t_ms => {
                self.minutes[i] = m;
                self.amended.insert(m.t_ms);
            }
            _ => self.minutes.insert(i, m),
        }
        if self.minutes.len() > KEEP_MINUTES + 1_000 {
            let cut = self.minutes.len() - KEEP_MINUTES;
            self.minutes.drain(..cut);
        }
        self.unsaved.insert(m.t_ms, m);
        if self.unsaved.len() > MAX_UNSAVED {
            self.drop_one_unsaved();
        }
        self.version += 1;
    }

    /// Makes room in a full unsaved list. The oldest minute that is not an
    /// amendment goes: a minute never written is only missing from the file,
    /// while a dropped amendment would leave its older copy there.
    fn drop_one_unsaved(&mut self) {
        let t = self
            .unsaved
            .keys()
            .find(|t| !self.amended.contains(t))
            .or_else(|| self.unsaved.keys().next())
            .copied();
        if let Some(t) = t {
            self.unsaved.remove(&t);
            self.amended.remove(&t);
        }
    }

    /// Summed (buy, sell) and count of the stored minutes in `[from, to)`.
    pub fn sum(&self, from_ms: i64, to_ms: i64) -> (f64, f64, usize) {
        let i = self.minutes.partition_point(|m| m.t_ms < from_ms);
        self.minutes[i..]
            .iter()
            .take_while(|m| m.t_ms < to_ms)
            .fold((0.0, 0.0, 0), |(b, s, n), m| (b + m.buy, s + m.sell, n + 1))
    }

    /// Recorded (buy, sell) of a candle, only when every one of its minutes is stored.
    pub fn candle_flow(&self, open_ms: i64, step_ms: i64) -> Option<(f64, f64)> {
        if step_ms <= 0 || step_ms % MINUTE_MS != 0 || open_ms % MINUTE_MS != 0 {
            return None;
        }
        let n = (step_ms / MINUTE_MS) as usize;
        let i = self.minutes.partition_point(|m| m.t_ms < open_ms);
        let run = self.minutes.get(i..i + n)?;
        let last_t = open_ms + (n as i64 - 1) * MINUTE_MS;
        // Sorted and unique: first and last matching means no minute is missing.
        if run[0].t_ms != open_ms || run[n - 1].t_ms != last_t {
            return None;
        }
        Some(
            run.iter()
                .fold((0.0, 0.0), |(b, s), m| (b + m.buy, s + m.sell)),
        )
    }

    /// The split of one candle when every minute is stored and the split
    /// passes the integrity check. Changes nothing, not even the reject count.
    pub fn checked_split(&self, bar: &Bar, step_ms: i64) -> Option<(f64, f64)> {
        self.candle_flow(bar.t_ms, step_ms)
            .filter(|&(buy, sell)| matches_volume(bar.volume, buy, sell))
    }

    /// The split of one candle after the integrity check.
    fn checked_flow(&self, bar: &Bar, step_ms: i64) -> Option<(f64, f64)> {
        let key = (bar.t_ms, step_ms);
        let (buy, sell) = self.candle_flow(bar.t_ms, step_ms)?;
        let bad = !matches_volume(bar.volume, buy, sell);
        let mut rejected = self.rejected.borrow_mut();
        if bad {
            rejected.insert(key);
            return None;
        }
        rejected.remove(&key);
        Some((buy, sell))
    }

    /// The same candles, each carrying the split the store backs, or no split
    /// at all. A split that came in with the candles (from the candle cache) is
    /// removed unless the store backs it.
    pub fn apply(&self, bars: &[Bar], step_ms: i64) -> Vec<Bar> {
        self.rejected.borrow_mut().clear();
        bars.iter()
            .map(|bar| {
                let flow = self.checked_flow(bar, step_ms);
                Bar {
                    buy_volume: flow.map(|f| f.0),
                    sell_volume: flow.map(|f| f.1),
                    ..*bar
                }
            })
            .collect()
    }

    /// Writes the next batch of unsaved minutes. With no cache folder they are
    /// dropped and the first time says so. After a failed write the disk is
    /// left alone for `RETRY_WRITE_MS`. Returns a log line or None.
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
        let rounds = self.unsaved.len().div_ceil(FLUSH_BATCH);
        let mut note = None;
        for _ in 0..rounds {
            note = note.or(self.write_batch(now_ms));
            if self.out.failed() {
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
                "No cache folder, so order flow for {} is not saved to disk.",
                self.coin
            )
        })
    }

    /// One append of up to `FLUSH_BATCH` minutes. Returns a log line the first
    /// time writing fails; later failures stay quiet.
    fn write_batch(&mut self, now_ms: i64) -> Option<String> {
        let batch: Vec<Minute> = self.unsaved.values().take(FLUSH_BATCH).copied().collect();
        match self
            .out
            .append(&render_minutes(&batch), now_ms, "order flow")
        {
            Ok(()) => {
                for m in &batch {
                    self.unsaved.remove(&m.t_ms);
                    self.amended.remove(&m.t_ms);
                }
                None
            }
            Err(note) => note,
        }
    }
}

/// Recorded buy + sell may be shown for a candle of this volume: the volume
/// is a number and the two differ by at most `MAX_MISMATCH` of it, or by
/// rounding only.
fn matches_volume(volume: f64, buy: f64, sell: f64) -> bool {
    let diff = (buy + sell - volume).abs();
    volume.is_finite() && !(diff > MAX_MISMATCH * volume.abs() && diff > TINY_VOLUME)
}

fn normalise(minutes: Vec<Minute>) -> Vec<Minute> {
    let map: BTreeMap<i64, Minute> = minutes.into_iter().map(|m| (m.t_ms, m)).collect();
    map.into_values().collect()
}

pub fn keep_newest(mut minutes: Vec<Minute>, keep: usize) -> Vec<Minute> {
    if minutes.len() > keep {
        minutes.drain(..minutes.len() - keep);
    }
    minutes
}

/// `flow-<coin>.csv`, with the same coin-name sanitising as the candle cache.
pub fn flow_file_name(coin: &str) -> String {
    format!("flow-{}.csv", crate::data::safe_coin(coin))
}

pub struct Parsed {
    pub minutes: Vec<Minute>,
    /// Non-empty lines read.
    pub lines: usize,
    pub bad: usize,
}

fn parse_line(line: &str) -> Option<Minute> {
    let mut it = line.split(',');
    let t_ms: i64 = it.next()?.trim().parse().ok()?;
    let buy: f64 = it.next()?.trim().parse().ok()?;
    let sell: f64 = it.next()?.trim().parse().ok()?;
    let ok = it.next().is_none()
        && t_ms % MINUTE_MS == 0
        && buy.is_finite()
        && sell.is_finite()
        && buy >= 0.0
        && sell >= 0.0;
    ok.then_some(Minute { t_ms, buy, sell })
}

/// Reads `minute_ms,buy,sell` lines. Bad lines are counted and skipped; for a
/// repeated minute the last line wins.
pub fn parse_minutes(text: &str) -> Parsed {
    let (mut lines, mut bad) = (0, 0);
    let mut good = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        lines += 1;
        match parse_line(line) {
            Some(m) => good.push(m),
            None => bad += 1,
        }
    }
    Parsed {
        minutes: normalise(good),
        lines,
        bad,
    }
}

pub fn render_minutes(minutes: &[Minute]) -> String {
    minutes
        .iter()
        .map(|m| format!("{},{},{}\n", m.t_ms, m.buy, m.sell))
        .collect()
}

/// The complete lines of a file, or None when it does not exist. A last line
/// without a newline is a half-written one: it is cut off the file and not
/// trusted. What happened goes to `notes`, starting with `label`. Err when
/// the file exists but cannot be read.
pub fn read_whole_lines(
    path: &Path,
    label: &str,
    notes: &mut Vec<String>,
) -> std::io::Result<Option<String>> {
    let bytes = match read_file(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(e) => {
            notes.push(format!("Could not read {}: {e}", path.display()));
            return Err(e);
        }
    };
    let keep = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    if bytes.len() > keep {
        match cut_file(path, keep as u64) {
            Ok(()) => notes.push(format!("{label}: cut off a half-written last line.")),
            Err(e) => notes.push(format!("Could not repair {}: {e}", path.display())),
        }
    }
    Ok(Some(String::from_utf8_lossy(&bytes[..keep]).into_owned()))
}

/// The whole file, or None when it does not exist.
fn read_file(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Appends whole lines, creating the folder and file when needed.
pub fn append_file(path: &Path, text: &str) -> std::io::Result<()> {
    append_with(path, text, |f, bytes| f.write_all(bytes))
}

/// Appends `text` right after the last complete line of the file, `write`
/// doing the write. Bytes after the last newline are a half-written line (a
/// failed write or a crash): they are cut off first, so an append never turns
/// a torn line into one that reads as a minute. A failed write is cut back,
/// so it leaves no bytes behind; if that cut fails, the next append makes it.
fn append_with(
    path: &Path,
    text: &str,
    write: impl FnOnce(&mut std::fs::File, &[u8]) -> std::io::Result<()>,
) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(path)?;
    let len = f.metadata()?.len();
    let whole = whole_lines_len(&mut f, len)?;
    if whole < len {
        f.set_len(whole)?;
    }
    let written = write(&mut f, text.as_bytes());
    if written.is_err() {
        let _ = f.set_len(whole);
    }
    written
}

/// Length of the file up to and including its last newline.
fn whole_lines_len(f: &mut std::fs::File, len: u64) -> std::io::Result<u64> {
    let mut buf = [0u8; 4096];
    let mut end = len;
    while end > 0 {
        let start = end.saturating_sub(buf.len() as u64);
        let chunk = &mut buf[..(end - start) as usize];
        f.seek(SeekFrom::Start(start))?;
        f.read_exact(chunk)?;
        if let Some(i) = chunk.iter().rposition(|b| *b == b'\n') {
            return Ok(start + i as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}

/// Cuts the file down to its first `len` bytes.
fn cut_file(path: &Path, len: u64) -> std::io::Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .set_len(len)
}

/// Used only to compact a file at load: write beside it, then swap.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("csv.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
#[path = "flow_store_tests.rs"]
mod tests;
