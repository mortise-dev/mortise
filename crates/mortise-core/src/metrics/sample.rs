//! The reads of the metrics, kept in memory.
//!
//! A kept read holds running totals per subject. A figure over a span is the newest totals minus the
//! totals of the oldest kept read in the span, over the time covered between the two. So older reads
//! can be thinned without changing a figure. The time is a parameter: the store never asks the clock.
//! [`LiveMetrics`] holds the store of one environment and the clock of a real run.

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::app::AppSnapshot;
use crate::metrics::figures::{Figures, Range, RowOf, Scope};
use crate::metrics::place::Placing;
use crate::metrics::prometheus::{Part, samples, typed};
use crate::runtime::actuator::{NoMetrics, Route};
use crate::runtime::live::Pace;

/// A read older than this is dropped.
const WINDOW: Duration = Duration::from_secs(24 * 60 * 60);
/// In this last part of the window, one read per pace is kept: the last of each step.
const FINE: Duration = Duration::from_secs(60 * 60);
/// Before the fine part, the first read of each step is kept.
const STEP: Duration = Duration::from_secs(5 * 60);
/// A read more than this many paces after the one before starts a new run.
const GAP_PACES: u32 = 3;
/// The families that [`Reading::of`] folds. Every other family is skipped.
const REQUESTS: &str = "http_server_request_duration_seconds";
const JOBS: &str = "messaging_process_duration_seconds";
const DATABASE: &str = "db_client_operation_duration_seconds";
/// `count`, `errors` and `sum` come before the buckets in a row.
const FIXED: usize = 3;
/// The most numbers one read keeps: `FIXED` and one per bound, for each series. A reading over it is
/// refused. The 60 module app of design D1 keeps 660 × 17 = 11,220.
const MAX_ROW: usize = 32_768;
/// The most bytes of identity the store keeps: for each series, its labels and the strings of its
/// subject. A reading over it is refused as one over `MAX_ROW` is.
const MAX_KEY_BYTES: usize = 4 * 1024 * 1024;

/// What a series is about, as the answer says it. Not a module.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Subject {
    /// A request series. Statuses are added into one subject.
    Request {
        module: Option<String>,
        route: Option<String>,
        method: String,
    },
    /// A job series. `class` is empty when the series has no `laravel_job_name`.
    Job {
        module: Option<String>,
        class: String,
    },
    /// Database time. Kept only for a series with a `module` label.
    Database { module: String },
}

impl Subject {
    /// The bytes its strings hold, spare room included.
    #[cfg(test)]
    fn held(&self) -> usize {
        let held = |text: &Option<String>| text.as_ref().map_or(0, String::capacity);
        match self {
            Subject::Request {
                module,
                route,
                method,
            } => held(module) + held(route) + method.capacity(),
            Subject::Job { module, class } => held(module) + class.capacity(),
            Subject::Database { module } => module.capacity(),
        }
    }

    /// The bytes of its strings.
    fn bytes(&self) -> usize {
        let len = |text: &Option<String>| text.as_deref().map_or(0, str::len);
        match self {
            Subject::Request {
                module,
                route,
                method,
            } => len(module) + len(route) + method.len(),
            Subject::Job { module, class } => len(module) + class.len(),
            Subject::Database { module } => module.len(),
        }
    }
}

/// The counters of one series, or what a subject grew by. All are counts or seconds, so all are
/// `f64`. In a [`Reading`], a counter the answer did not give is NaN: it is absent.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Cell {
    /// `_count`.
    pub count: f64,
    /// `_count` of a series with a 5xx status.
    pub errors: f64,
    /// `_sum`, in seconds.
    pub sum: f64,
    /// `_bucket` per finite bound. Requests only. In a [`Reading`], in the order of its bounds; in
    /// a [`Change`], in the order of the bounds of the store, lowest first.
    pub buckets: Vec<f64>,
}

/// One answer, folded. This is the interface between the parser and the store.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Reading {
    /// The finite bucket bounds of the request histogram, in the order the answer gives them.
    /// `-0` is `0`.
    pub bounds: Vec<f64>,
    /// The counters of each series, by subject and the labels of the series (see [`series_key`]).
    pub series: HashMap<(Subject, String), Cell>,
}

impl Cell {
    /// A cell of a reading before any line of its series: every counter is absent.
    fn absent() -> Self {
        Self {
            count: f64::NAN,
            errors: f64::NAN,
            sum: f64::NAN,
            buckets: Vec::new(),
        }
    }
}

/// A reading that would make a read keep more than `MAX_ROW` numbers or `MAX_KEY_BYTES` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TooMany;

/// The labels of a series, `le` aside, sorted by name: `name="value",` each, with the value escaped.
/// Two lines of one series give one key, whatever order they write the labels in.
fn series_key(labels: &mut [(&str, Cow<'_, str>)]) -> String {
    use std::fmt::Write;
    labels.sort_unstable_by_key(|(name, _)| *name);
    let mut key = String::new();
    for (name, value) in labels.iter() {
        // Writing to a `String` does not fail.
        let _ = write!(key, "{name}={value:?},");
    }
    key
}

/// `true` when `series` with `bounds` need more than `MAX_ROW` numbers, or their identity more than
/// `MAX_KEY_BYTES` bytes.
fn over(series: usize, bounds: usize, bytes: usize) -> bool {
    series.saturating_mul(FIXED + bounds) > MAX_ROW || bytes > MAX_KEY_BYTES
}

/// Adds `value` to a counter of a reading. An absent counter starts at `value`.
fn put(counter: &mut f64, value: f64) {
    *counter = if counter.is_nan() {
        value
    } else {
        *counter + value
    };
}

impl Reading {
    /// Folds an answer. Runs on the worker thread.
    ///
    /// A `+Inf` bucket is dropped: it equals the count. An empty `module` label counts as no label.
    /// A counter with no line, as a `_sum` that could not be read, is absent (NaN).
    /// An answer over `MAX_ROW` numbers or `MAX_KEY_BYTES` bytes is refused before the reading grows
    /// past it.
    pub(crate) fn of(text: &str) -> Result<Reading, TooMany> {
        let mut reading = Reading::default();
        let mut bytes = 0;
        // The index of each bound in `reading.bounds`, by its bits. `0.0` and `-0.0` are one bound.
        let mut bound_at: HashMap<u64, usize> = HashMap::new();
        for mut sample in samples(text) {
            let module = || {
                sample
                    .label("module")
                    .filter(|module| !module.is_empty())
                    .map(str::to_owned)
            };
            let folded = match (sample.family, sample.part) {
                (REQUESTS, Part::Count | Part::Sum) => true,
                (REQUESTS, Part::Bucket(bound)) => bound.is_finite(),
                (JOBS, Part::Count) | (DATABASE, Part::Sum) => true,
                _ => false,
            };
            if !folded {
                continue;
            }
            let subject = match sample.family {
                REQUESTS => Subject::Request {
                    module: module(),
                    route: sample.label("http_route").map(str::to_owned),
                    method: sample
                        .label("http_request_method")
                        .unwrap_or_default()
                        .to_owned(),
                },
                JOBS => Subject::Job {
                    module: module(),
                    class: sample
                        .label("laravel_job_name")
                        .unwrap_or_default()
                        .to_owned(),
                },
                _ => match module() {
                    Some(module) => Subject::Database { module },
                    None => continue,
                },
            };
            let error = sample
                .label("http_response_status_code")
                .and_then(|status| status.parse::<u16>().ok())
                .is_some_and(|status| (500..600).contains(&status));
            let key = series_key(&mut sample.labels);
            let size = subject.bytes() + key.len();
            let mut series = reading.series.len();
            let cell = match reading.series.entry((subject, key)) {
                Entry::Occupied(cell) => cell.into_mut(),
                Entry::Vacant(cell) => {
                    series += 1;
                    bytes += size;
                    if over(series, reading.bounds.len(), bytes) {
                        return Err(TooMany);
                    }
                    cell.insert(Cell::absent())
                }
            };
            match sample.part {
                Part::Count => {
                    put(&mut cell.count, sample.value);
                    put(&mut cell.errors, if error { sample.value } else { 0.0 });
                }
                Part::Sum => put(&mut cell.sum, sample.value),
                Part::Bucket(bound) => {
                    let bound = if bound == 0.0 { 0.0 } else { bound };
                    let bits = bound.to_bits();
                    let at = match bound_at.get(&bits) {
                        Some(&at) => at,
                        None => {
                            if over(series, reading.bounds.len() + 1, bytes) {
                                return Err(TooMany);
                            }
                            reading.bounds.push(bound);
                            bound_at.insert(bits, reading.bounds.len() - 1);
                            reading.bounds.len() - 1
                        }
                    };
                    if cell.buckets.len() <= at {
                        cell.buckets.resize(at + 1, f64::NAN);
                    }
                    put(&mut cell.buckets[at], sample.value);
                }
                Part::Value => {}
            }
        }
        Ok(reading)
    }
}

/// What changed over a span.
#[derive(Debug)]
pub(crate) struct Change<'a> {
    /// The time between reads that the span covers. Never zero.
    pub covered: Duration,
    /// The bounds of the store, lowest first. Each cell has one bucket per bound.
    pub bounds: &'a [f64],
    /// Every kept subject with what it grew by. Zero is included. Each cell has one bucket per bound
    /// of the store.
    pub cells: Vec<(&'a Subject, Cell)>,
}

/// What changed between two neighbouring kept reads: one point of a line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    /// The time of the later read.
    pub at: Duration,
    /// The covered time between the two reads. Never zero.
    pub covered: Duration,
    /// What the request count of each kept subject grew by, in the order of `Change::cells`.
    pub counts: Vec<f64>,
    /// `true` for the first step, and for a step after a pair that is no step: a new run of the line.
    pub starts: bool,
}

/// One kept read.
#[derive(Debug)]
struct Read {
    at: Duration,
    /// The time covered by runs so far. It does not grow over a gap.
    covered: Duration,
    /// `true` for the first read of a run.
    starts_run: bool,
    /// The number of the run of this read.
    run: u64,
    /// The running totals, one row of `FIXED + bounds` numbers per subject, in the order of the
    /// columns. A subject that was not known yet has no row here, which reads as zero.
    totals: Vec<f64>,
}

impl Read {
    fn total(&self, at: usize) -> f64 {
        self.totals.get(at).copied().unwrap_or(0.0)
    }
}

/// The counters of one series at the last read that held it.
#[derive(Debug)]
struct Base {
    /// A counter that is not known is NaN: it was absent, or absent when the base was last set
    /// over a reset.
    counters: Vec<f64>,
    /// The run of that read. A base of an older run is stale: the series was missing when the run
    /// started, so what it grew by in the gap is not known.
    run: u64,
    /// The time of that read.
    seen: Duration,
}

/// One kept subject.
#[derive(Debug)]
struct Column {
    subject: Subject,
    /// The base of each series of the subject, by its labels.
    bases: HashMap<String, Base>,
}

/// The reads of one environment over the last 24 hours, thinned.
#[derive(Debug)]
pub(crate) struct MetricsStore {
    every: Duration,
    bounds: Vec<f64>,
    /// For each bound, the time of the newest read whose reading gave it.
    bound_seen: Vec<Duration>,
    columns: Vec<Column>,
    index: HashMap<Subject, usize>,
    /// The number of the current run. It goes up at the first read of each run.
    run: u64,
    /// Reads older than the fine part, the first of each step, oldest first.
    coarse: VecDeque<Read>,
    /// Reads of the fine part, the last of each pace, oldest first. The newest read is the last,
    /// until a read after a gap of more than the fine part moves it to `coarse`.
    fine: VecDeque<Read>,
    /// The time of the newest read and the time covered by then. Kept apart from the queues, as
    /// thinning can move every read out of the fine part.
    latest: Option<(Duration, Duration)>,
    /// The running totals of the newest read, kept apart for the same reason. The next read
    /// carries on from them.
    totals: Vec<f64>,
    /// The counters of the series being pushed, kept to save an allocation per series.
    scratch: Vec<f64>,
}

impl MetricsStore {
    /// `every` is the pace of the reads. A gap is longer than 3 times it.
    pub(crate) fn new(every: Duration) -> Self {
        Self {
            every,
            bounds: Vec::new(),
            bound_seen: Vec::new(),
            columns: Vec::new(),
            index: HashMap::new(),
            run: 0,
            coarse: VecDeque::new(),
            fine: VecDeque::new(),
            latest: None,
            totals: Vec::new(),
            scratch: Vec::new(),
        }
    }

    /// Adds a read taken at `at`, a time since any fixed start.
    ///
    /// What `at` makes too old is dropped first. Then a reading that would make the store keep more
    /// than `MAX_ROW` numbers per read or `MAX_KEY_BYTES` bytes, counting every series of the kept
    /// reads and every bound of the store and of the reading, is refused as a whole and adds
    /// nothing.
    pub(crate) fn push(&mut self, at: Duration, reading: Reading) -> Result<(), TooMany> {
        if self.latest.is_some_and(|(newest, _)| at <= newest) {
            return Ok(());
        }
        self.expire(at);
        let Reading { bounds, series } = reading;
        // The bounds of the reading that the store does not hold yet.
        let mut added: Vec<f64> = bounds
            .iter()
            .copied()
            .filter(|&bound| self.bucket(bound).is_none())
            .collect();
        added.sort_by(f64::total_cmp);
        added.dedup();
        let (mut kept, mut bytes) = self.retained();
        for (subject, labels) in series.keys() {
            if !self.holds(subject, labels) {
                kept += 1;
                bytes += subject.bytes() + labels.len();
            }
        }
        if over(kept, self.bounds.len() + added.len(), bytes) {
            return Err(TooMany);
        }
        if !added.is_empty() {
            self.widen(&added);
        }
        // The bucket of the store for each bound of the reading: buckets match by bound, not by
        // place.
        let places: Vec<Option<usize>> = bounds.iter().map(|&bound| self.bucket(bound)).collect();
        for &place in places.iter().flatten() {
            self.bound_seen[place] = at;
        }
        let first = self
            .latest
            .is_none_or(|(before, _)| at - before > self.every * GAP_PACES);
        let covered = match self.latest {
            Some((before, covered)) if !first => covered + (at - before),
            Some((_, covered)) => covered,
            None => Duration::ZERO,
        };
        // One read per pace in the fine part: a read in the step of the one before takes its place.
        // Totals only grow, so the dropped read is not needed for a figure. A read that starts a
        // run is never replaced: the second read of a run always gives a rate.
        let replaces = self
            .fine
            .back()
            .is_some_and(|before| !before.starts_run && self.step(before.at) == self.step(at));
        if first {
            self.run += 1;
        }
        let run = self.run;
        let width = self.width();
        let mut counters = std::mem::take(&mut self.scratch);
        // Each series is compared with its own base, then what it grew by adds into its subject.
        for ((subject, labels), cell) in series {
            if !fill(&cell, &places, self.bounds.len(), &mut counters) {
                continue;
            }
            let column = self.column(subject);
            let row = column * width..(column + 1) * width;
            if self.totals.len() < row.end {
                self.totals.resize(row.end, 0.0);
            }
            let totals = &mut self.totals[row];
            let bases = &mut self.columns[column].bases;
            match bases.get_mut(&labels) {
                Some(base) => {
                    // Only counters known in both reads are compared and added.
                    let reset = counters
                        .iter()
                        .zip(&base.counters)
                        .any(|(now, base)| now < base);
                    // A stale base and a reset add nothing, and every counter is set. On the first
                    // read of a run, every base is stale.
                    if base.run == run && !reset {
                        add(
                            totals,
                            counters
                                .iter()
                                .zip(&base.counters)
                                .map(|(now, base)| or_zero(now - base)),
                        );
                        // An absent counter keeps its base.
                        for (base, now) in base.counters.iter_mut().zip(&counters) {
                            if !now.is_nan() {
                                *base = *now;
                            }
                        }
                    } else {
                        base.counters.copy_from_slice(&counters);
                    }
                    base.run = run;
                    base.seen = at;
                }
                None => {
                    // A new series counts from zero, except on the first read of a run.
                    if !first {
                        add(totals, counters.iter().copied().map(or_zero));
                    }
                    bases.insert(
                        labels,
                        Base {
                            counters: counters.clone(),
                            run,
                            seen: at,
                        },
                    );
                }
            }
        }
        self.scratch = counters;
        let mut totals = if replaces {
            self.fine.pop_back().map(|read| read.totals)
        } else {
            None
        }
        .unwrap_or_default();
        totals.clone_from(&self.totals);
        self.fine.push_back(Read {
            at,
            covered,
            starts_run: first,
            run,
            totals,
        });
        self.latest = Some((at, covered));
        Ok(())
    }

    /// `true` when a read taken at `now` would not start a run: the newest kept read is at most a
    /// gap older. Before that, its rates are not the rates of now.
    fn fresh(&self, now: Duration) -> bool {
        self.latest
            .is_some_and(|(newest, _)| now.saturating_sub(newest) <= self.every * GAP_PACES)
    }

    /// The bucket of `bound` in a row, after the fixed numbers.
    fn bucket(&self, bound: f64) -> Option<usize> {
        self.bounds
            .binary_search_by(|kept| kept.total_cmp(&bound))
            .ok()
    }

    /// `true` when a base of the series is kept.
    fn holds(&self, subject: &Subject, labels: &str) -> bool {
        self.index
            .get(subject)
            .is_some_and(|&column| self.columns[column].bases.contains_key(labels))
    }

    /// The series the store keeps, and the bytes of their identity: per series, its labels and
    /// the strings of its subject.
    fn retained(&self) -> (usize, usize) {
        self.columns.iter().fold((0, 0), |(series, bytes), column| {
            let labels: usize = column.bases.keys().map(String::len).sum();
            (
                series + column.bases.len(),
                bytes + column.bases.len() * column.subject.bytes() + labels,
            )
        })
    }

    /// How many reads are kept.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.coarse.len() + self.fine.len()
    }

    /// The bytes of heap the store owns, by capacity, so slack from growth counts. A lower bound of
    /// the real heap: what the allocator adds is not seen.
    #[cfg(test)]
    fn bytes_held(&self) -> usize {
        let numbers = |values: &Vec<f64>| values.capacity() * size_of::<f64>();
        let reads = |reads: &VecDeque<Read>| {
            reads.capacity() * size_of::<Read>()
                + reads
                    .iter()
                    .map(|read| numbers(&read.totals))
                    .sum::<usize>()
        };
        let columns: usize = self
            .columns
            .iter()
            .map(|column| {
                let bases: usize = column
                    .bases
                    .iter()
                    .map(|(labels, base)| labels.capacity() + numbers(&base.counters))
                    .sum();
                column.subject.held()
                    + column.bases.capacity() * size_of::<(String, Base)>()
                    + bases
            })
            .sum();
        let index: usize = self.index.keys().map(Subject::held).sum();
        numbers(&self.bounds)
            + self.bound_seen.capacity() * size_of::<Duration>()
            + self.columns.capacity() * size_of::<Column>()
            + columns
            + self.index.capacity() * size_of::<(Subject, usize)>()
            + index
            + reads(&self.coarse)
            + reads(&self.fine)
            + numbers(&self.totals)
            + numbers(&self.scratch)
    }

    /// The kept reads from the oldest at most `span` before the newest, to the newest, oldest
    /// first. Empty with no read.
    fn since(&self, span: Duration) -> impl Iterator<Item = &Read> {
        let from = self
            .fine
            .back()
            .map_or(Duration::ZERO, |newest| newest.at.saturating_sub(span));
        let coarse = self.coarse.partition_point(|read| read.at < from);
        let fine = if coarse < self.coarse.len() {
            0
        } else {
            self.fine.partition_point(|read| read.at < from)
        };
        self.coarse.range(coarse..).chain(self.fine.range(fine..))
    }

    /// The newest read against the oldest kept read at most `span` before it.
    /// `None` when no time is covered between them, or when the newest read starts a run.
    pub(crate) fn change(&self, span: Duration) -> Option<Change<'_>> {
        let newest = self.fine.back()?;
        if newest.starts_run {
            return None;
        }
        let oldest = self.since(span).next()?;
        let covered = newest
            .covered
            .checked_sub(oldest.covered)
            .filter(|covered| !covered.is_zero())?;
        let width = self.width();
        let grew = |at: usize| newest.total(at) - oldest.total(at);
        let cells = self
            .columns
            .iter()
            .enumerate()
            .map(|(column, kept)| {
                let start = column * width;
                let cell = Cell {
                    count: grew(start),
                    errors: grew(start + 1),
                    sum: grew(start + 2),
                    buckets: (start + FIXED..start + width).map(grew).collect(),
                };
                (&kept.subject, cell)
            })
            .collect();
        Some(Change {
            covered,
            bounds: &self.bounds,
            cells,
        })
    }

    /// `true` when the line of `span` reaches back to its start: the run of the first pair of reads
    /// that `steps(span)` plots began before the span, or that pair starts less than its own
    /// spacing (the pace, or a step and a pace once thinned) inside it. False while the reads began
    /// less than `span` ago, and while a gap leaves the start of the span with no line.
    pub(crate) fn reaches(&self, span: Duration) -> bool {
        let Some((newest, _)) = self.latest else {
            return false;
        };
        let Some((oldest, _)) = self
            .since(span)
            .zip(self.since(span).skip(1))
            .find(|(before, read)| before.run == read.run && before.covered < read.covered)
        else {
            return false;
        };
        let from = newest.saturating_sub(span);
        let earlier = self
            .coarse
            .iter()
            .chain(&self.fine)
            .take_while(|read| read.at < from)
            .last();
        let age = newest.saturating_sub(oldest.at);
        let apart = if age > FINE {
            STEP + self.every
        } else {
            self.every
        };
        earlier.is_some_and(|read| read.run == oldest.run) || age + apart > span
    }

    /// The steps between neighbouring kept reads from the oldest read that `change(span)` uses to
    /// the newest. A pair whose two reads are of different runs, or that covers no time, is no step.
    /// Thinning can drop the first read of a run, so the run number tells a gap, not `starts_run`.
    pub(crate) fn steps(&self, span: Duration) -> Vec<Step> {
        let width = self.width();
        let mut steps = Vec::new();
        let mut starts = true;
        let mut reads = self.since(span);
        let Some(mut before) = reads.next() else {
            return steps;
        };
        for read in reads {
            let covered = read.covered.saturating_sub(before.covered);
            if read.run != before.run || covered.is_zero() {
                starts = true;
            } else {
                let counts = (0..self.columns.len())
                    .map(|column| read.total(column * width) - before.total(column * width))
                    .collect();
                steps.push(Step {
                    at: read.at,
                    covered,
                    counts,
                    starts,
                });
                starts = false;
            }
            before = read;
        }
        steps
    }

    /// Every kept subject, in the order of `Change::cells` and `Step::counts`.
    pub(crate) fn subjects(&self) -> impl Iterator<Item = &Subject> {
        self.columns.iter().map(|column| &column.subject)
    }

    /// The time of the newest read.
    pub(crate) fn newest(&self) -> Option<Duration> {
        self.latest.map(|(at, _)| at)
    }

    /// The numbers per subject in a row.
    fn width(&self) -> usize {
        FIXED + self.bounds.len()
    }

    /// The step of the fine part that `at` falls in: one per pace.
    fn step(&self, at: Duration) -> u128 {
        at.as_nanos()
            .checked_div(self.every.as_nanos())
            .unwrap_or(at.as_nanos())
    }

    /// Adds bounds the store does not hold, each in its place. Every row gets a zero bucket for
    /// each, and every base an unknown one, so a subject read before them keeps its totals. Jobs
    /// and database time come before the first request in a quiet app.
    fn widen(&mut self, added: &[f64]) {
        let narrow = self.width();
        let mut bounds = self.bounds.clone();
        bounds.extend_from_slice(added);
        bounds.sort_by(f64::total_cmp);
        let width = FIXED + bounds.len();
        // Where each kept bucket goes.
        let places: Vec<usize> = self
            .bounds
            .iter()
            .map(|bound| bounds.partition_point(|wide| wide.total_cmp(bound).is_lt()))
            .collect();
        let spread = |row: &[f64], new: f64, into: &mut Vec<f64>| {
            let start = into.len();
            into.extend_from_slice(&row[..FIXED]);
            into.resize(start + width, new);
            for (value, place) in row[FIXED..].iter().zip(&places) {
                into[start + FIXED + place] = *value;
            }
        };
        for totals in self.all_totals() {
            let mut wide = Vec::with_capacity(totals.len() / narrow * width);
            for row in totals.chunks(narrow) {
                spread(row, 0.0, &mut wide);
            }
            *totals = wide;
        }
        for base in self
            .columns
            .iter_mut()
            .flat_map(|column| column.bases.values_mut())
        {
            let mut wide = Vec::with_capacity(width);
            spread(&base.counters, f64::NAN, &mut wide);
            base.counters = wide;
        }
        // An added bound is seen by the push that adds it.
        let mut seen = vec![Duration::ZERO; bounds.len()];
        for (&at, &place) in self.bound_seen.iter().zip(&places) {
            seen[place] = at;
        }
        self.bounds = bounds;
        self.bound_seen = seen;
    }

    /// The totals of each kept read, and the running totals.
    fn all_totals(&mut self) -> impl Iterator<Item = &mut Vec<f64>> {
        self.coarse
            .iter_mut()
            .chain(self.fine.iter_mut())
            .map(|read| &mut read.totals)
            .chain(std::iter::once(&mut self.totals))
    }

    /// The column of a subject. A new subject gets a new column, with no base.
    fn column(&mut self, subject: Subject) -> usize {
        if let Some(&column) = self.index.get(&subject) {
            return column;
        }
        let column = self.columns.len();
        self.index.insert(subject.clone(), column);
        self.columns.push(Column {
            subject,
            bases: HashMap::new(),
        });
        column
    }

    /// Drops what a read at `newest`, later than every kept read, makes too old: reads, then the
    /// series and the subjects that no kept read holds.
    fn expire(&mut self, newest: Duration) {
        self.thin(newest);
        let oldest = self
            .coarse
            .front()
            .or(self.fine.front())
            .map_or(newest, |read| read.at);
        self.drop_gone(oldest);
        self.drop_bounds(oldest);
    }

    /// Moves reads out of the fine part, keeping the first of each step, and drops what is too old.
    fn thin(&mut self, newest: Duration) {
        let step = |at: Duration| at.as_secs() / STEP.as_secs();
        while let Some(read) = self.fine.pop_front_if(|read| newest - read.at > FINE) {
            if self
                .coarse
                .back()
                .is_none_or(|last| step(last.at) != step(read.at))
            {
                self.coarse.push_back(read);
            }
        }
        while self
            .coarse
            .pop_front_if(|read| newest - read.at > WINDOW)
            .is_some()
        {}
    }

    /// Drops the series last held by a read before `oldest`, the subjects left with none, and packs
    /// the rows.
    ///
    /// Such a subject did not change in the kept window and is not in the newest read.
    /// One that is in an older kept read stays, so it keeps its base (a load balancer can show
    /// one server per read).
    fn drop_gone(&mut self, oldest: Duration) {
        for column in &mut self.columns {
            column.bases.retain(|_, base| base.seen >= oldest);
        }
        let keep: Vec<bool> = self
            .columns
            .iter()
            .map(|kept| !kept.bases.is_empty())
            .collect();
        if keep.iter().all(|&keep| keep) {
            return;
        }
        let width = self.width();
        for totals in self.all_totals() {
            let rows = totals.len() / width;
            let mut packed = 0;
            for (column, _) in keep
                .iter()
                .enumerate()
                .take(rows)
                .filter(|(_, keep)| **keep)
            {
                let start = column * width;
                totals.copy_within(start..start + width, packed * width);
                packed += 1;
            }
            totals.truncate(packed * width);
        }
        let mut keep = keep.into_iter();
        self.columns.retain(|_| keep.next() == Some(true));
        self.index = self
            .columns
            .iter()
            .enumerate()
            .map(|(column, kept)| (kept.subject.clone(), column))
            .collect();
    }

    /// Drops the bounds that no reading gave since `oldest`, and their bucket in every row and
    /// every base.
    ///
    /// Such a bucket did not grow between any two kept reads, so no figure needs it. A base holds
    /// its value from a read no newer than the last that gave the bound, so from before the kept
    /// window, as a dropped series does. If the bound comes back, it widens the store again and
    /// counts from that read.
    fn drop_bounds(&mut self, oldest: Duration) {
        let keep: Vec<bool> = self.bound_seen.iter().map(|&seen| seen >= oldest).collect();
        if keep.iter().all(|&keep| keep) {
            return;
        }
        let width = self.width();
        let pack = |row: &[f64], into: &mut Vec<f64>| {
            into.extend_from_slice(&row[..FIXED]);
            into.extend(
                row[FIXED..]
                    .iter()
                    .zip(&keep)
                    .filter(|(_, keep)| **keep)
                    .map(|(value, _)| *value),
            );
        };
        for totals in self.all_totals() {
            let mut narrow = Vec::with_capacity(totals.len());
            for row in totals.chunks(width) {
                pack(row, &mut narrow);
            }
            *totals = narrow;
        }
        for base in self
            .columns
            .iter_mut()
            .flat_map(|column| column.bases.values_mut())
        {
            let mut narrow = Vec::with_capacity(width);
            pack(&base.counters, &mut narrow);
            base.counters = narrow;
        }
        let mut kept = keep.iter();
        self.bounds.retain(|_| kept.next() == Some(&true));
        let mut kept = keep.iter();
        self.bound_seen.retain(|_| kept.next() == Some(&true));
    }
}

/// Writes the counters of `cell` into `into`, one bucket per bound of the store. `places` gives
/// the bucket of the store for each bound of the reading. A counter that is missing, negative or
/// not finite is absent: NaN. `errors` is absent with `count`.
/// `false` when every counter is absent: the store then ignores the series.
fn fill(cell: &Cell, places: &[Option<usize>], bounds: usize, into: &mut Vec<f64>) -> bool {
    let known = |value: f64| {
        if value.is_finite() && value >= 0.0 {
            value
        } else {
            f64::NAN
        }
    };
    let count = known(cell.count);
    let errors = if count.is_nan() {
        f64::NAN
    } else {
        known(cell.errors)
    };
    into.clear();
    into.extend([count, errors, known(cell.sum)]);
    into.resize(FIXED + bounds, f64::NAN);
    for (&value, place) in cell.buckets.iter().zip(places) {
        if let Some(place) = place {
            into[FIXED + place] = known(value);
        }
    }
    into.iter().any(|value| !value.is_nan())
}

/// An absent counter adds nothing.
fn or_zero(value: f64) -> f64 {
    if value.is_nan() { 0.0 } else { value }
}

fn add(totals: &mut [f64], by: impl Iterator<Item = f64>) {
    for (total, by) in totals.iter_mut().zip(by) {
        *total += by;
    }
}

/// The clock of the reads: the time since any fixed start.
pub type MetricsClock = Arc<dyn Fn() -> Duration + Send + Sync>;

/// Why a read added nothing to the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotKept {
    /// The app gave no metrics.
    NoMetrics(NoMetrics),
    /// The answer has no `# TYPE` line, so it is not metrics: a sign-in page served with 200, say.
    NotMetrics,
    /// The answer has more series, or longer labels, than a read keeps. `limit` is the most numbers
    /// a read keeps.
    TooManySeries { limit: usize },
}

impl From<TooMany> for NotKept {
    fn from(TooMany: TooMany) -> Self {
        NotKept::TooManySeries { limit: MAX_ROW }
    }
}

/// What the reads of an environment gave so far.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MetricsState {
    /// What the last read gave. `None` before the first read ends, and while the newest kept read
    /// is older than a gap (3 paces): its rates are not the rates of now (design D9).
    pub last: Option<Result<(), NotKept>>,
    /// Goes up by one when a read ends.
    pub serial: u64,
    /// The time from the newest kept read to now, by the clock of the reads. `Some` exactly when
    /// `last` is `Some(Ok(()))`.
    pub ago: Option<Duration>,
}

/// The reads of one environment, shared between the worker and the interface.
#[derive(Clone)]
pub struct LiveMetrics {
    shared: Arc<Mutex<(MetricsStore, MetricsState)>>,
    clock: MetricsClock,
}

impl Default for LiveMetrics {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveMetrics {
    /// Reads timed by the clock of a real run.
    pub fn new() -> Self {
        Self::with_clock(real_clock())
    }

    /// Reads timed by `clock`. Tests pass a clock that steps.
    pub fn with_clock(clock: MetricsClock) -> Self {
        let store = MetricsStore::new(Pace::default().metrics);
        Self {
            shared: Arc::new(Mutex::new((store, MetricsState::default()))),
            clock,
        }
    }

    /// For `LiveRuntime::open_with_metrics`. The text is folded before the lock is taken.
    /// A read that gave no metrics, text that is not metrics, or too many series adds nothing to
    /// the store.
    pub fn sink(&self) -> impl FnMut(Result<String, NoMetrics>) + Send + 'static {
        let metrics = self.clone();
        move |answer| {
            let at = (metrics.clock)();
            let reading = answer.map_err(NotKept::NoMetrics).and_then(|text| {
                if !typed(&text) {
                    return Err(NotKept::NotMetrics);
                }
                Reading::of(&text).map_err(NotKept::from)
            });
            let mut shared = metrics.lock();
            let last =
                reading.and_then(|reading| shared.0.push(at, reading).map_err(NotKept::from));
            shared.1.last = Some(last);
            shared.1.serial += 1;
        }
    }

    pub fn state(&self) -> MetricsState {
        let now = (self.clock)();
        let shared = self.lock();
        let mut state = shared.1.clone();
        if state.last == Some(Ok(())) && !shared.0.fresh(now) {
            state.last = None;
        }
        if state.last == Some(Ok(())) {
            state.ago = shared.0.newest().map(|newest| now.saturating_sub(newest));
        }
        state
    }

    /// The figures of `scope` over `range`, placed by `app` and `routes`.
    /// `routes` is `None` when `mappings` is not exposed. The line over the range is built for the
    /// total and the `selected` row only.
    pub fn figures(
        &self,
        app: &AppSnapshot,
        routes: Option<&[Route]>,
        scope: Scope<'_>,
        range: Range,
        selected: Option<&RowOf>,
    ) -> Figures {
        let placing = Placing::new(app, routes);
        let shared = self.lock();
        Figures::of(app, &placing, scope, &shared.0, range, selected)
    }

    fn lock(&self) -> MutexGuard<'_, (MetricsStore, MetricsState)> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The clock of a real run: `Instant` since the start, plus the time the computer slept.
///
/// `Instant` does not move while macOS or Linux sleep. So each call compares it with the wall clock
/// and keeps the time the wall clock ran ahead. The result never goes back.
fn real_clock() -> MetricsClock {
    let start = Instant::now();
    let last = Mutex::new((Duration::ZERO, SystemTime::now(), Duration::ZERO));
    Arc::new(move || {
        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
        let (instant, wall, offset) = *last;
        let (instant_now, wall_now) = (start.elapsed(), SystemTime::now());
        let offset = ahead(
            offset,
            instant_now.saturating_sub(instant),
            wall_now.duration_since(wall).unwrap_or_default(),
        );
        *last = (instant_now, wall_now, offset);
        instant_now + offset
    })
}

/// The offset of the real clock after a call. It grows by the time the wall clock ran further than
/// `Instant` since the call before. A wall clock that was set back ran zero, so it never shrinks.
fn ahead(offset: Duration, instant_ran: Duration, wall_ran: Duration) -> Duration {
    offset + wall_ran.saturating_sub(instant_ran)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    const PACE: Duration = Duration::from_secs(15);

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn route(path: &str) -> Subject {
        Subject::Request {
            module: None,
            route: Some(path.to_owned()),
            method: "GET".to_owned(),
        }
    }

    fn count(count: f64) -> Cell {
        Cell {
            count,
            ..Cell::default()
        }
    }

    /// A reading with one series per subject, with no label.
    fn reading(cells: &[(Subject, Cell)]) -> Reading {
        Reading {
            bounds: Vec::new(),
            series: cells
                .iter()
                .map(|(subject, cell)| ((subject.clone(), String::new()), cell.clone()))
                .collect(),
        }
    }

    /// What `subject` grew by over `span`.
    fn grew(store: &MetricsStore, span: Duration, subject: &Subject) -> Option<Cell> {
        let change = store.change(span)?;
        change
            .cells
            .into_iter()
            .find(|(kept, _)| *kept == subject)
            .map(|(_, cell)| cell)
    }

    #[test]
    fn the_first_read_gives_no_change() {
        let mut store = MetricsStore::new(PACE);
        store
            .push(secs(0), reading(&[(route("/"), count(7.0))]))
            .unwrap();
        store
            .push(secs(0), reading(&[(route("/"), count(9.0))]))
            .unwrap();

        assert_eq!(store.len(), 1);
        assert!(store.change(WINDOW).is_none());
    }

    #[test]
    fn a_reset_adds_nothing_and_the_next_read_counts() {
        let cell = |count, sum| Cell {
            count,
            sum,
            ..Cell::default()
        };
        let mut store = MetricsStore::new(PACE);
        store
            .push(secs(0), reading(&[(route("/"), cell(100.0, 50.0))]))
            .unwrap();
        store
            .push(secs(15), reading(&[(route("/"), cell(3.0, 1.0))]))
            .unwrap();
        assert_eq!(grew(&store, PACE, &route("/")), Some(cell(0.0, 0.0)));

        store
            .push(secs(30), reading(&[(route("/"), cell(5.0, 2.0))]))
            .unwrap();
        assert_eq!(grew(&store, PACE, &route("/")), Some(cell(2.0, 1.0)));
        assert_eq!(grew(&store, WINDOW, &route("/")), Some(cell(2.0, 1.0)));

        // Each label set is a series of its own: a reset on http does not hide the growth on https,
        // in whatever order a read writes the labels.
        let schemes = |http, https, labels: [&str; 2]| {
            let [first, second] = labels;
            Reading::of(&format!(
                "# TYPE {REQUESTS} histogram\n\
                 {REQUESTS}_count{{http_request_method=\"GET\",{first},{second}}} {https}\n\
                 {REQUESTS}_count{{http_request_method=\"GET\",http_route=\"/\",url_scheme=\"http\"}} {http}\n"
            ))
            .unwrap()
        };
        let https = ["http_route=\"/\"", "url_scheme=\"https\""];
        let [route_label, scheme_label] = https;
        let mut store = MetricsStore::new(PACE);
        store.push(secs(0), schemes(100, 100, https)).unwrap();
        store
            .push(secs(15), schemes(1, 110, [scheme_label, route_label]))
            .unwrap();
        assert_eq!(grew(&store, PACE, &route("/")), Some(count(10.0)));

        // A counter missing from a read adds nothing and keeps its base. It is no reset: the count
        // still adds what it grew by.
        let timed = |count: u32, sum: Option<f64>| {
            let labels = "{http_request_method=\"GET\",http_route=\"/\"}";
            let mut text =
                format!("# TYPE {REQUESTS} histogram\n{REQUESTS}_count{labels} {count}\n");
            if let Some(sum) = sum {
                text.push_str(&format!("{REQUESTS}_sum{labels} {sum}\n"));
            }
            Reading::of(&text).unwrap()
        };
        let mut store = MetricsStore::new(PACE);
        store.push(secs(0), timed(10, Some(5.0))).unwrap();
        store.push(secs(15), timed(12, None)).unwrap();
        assert_eq!(grew(&store, PACE, &route("/")), Some(cell(2.0, 0.0)));
        store.push(secs(30), timed(14, Some(7.0))).unwrap();
        assert_eq!(grew(&store, WINDOW, &route("/")), Some(cell(4.0, 2.0)));
    }

    #[test]
    fn a_subject_that_appears_in_a_run_counts_from_zero() {
        let failing = Cell {
            count: 4.0,
            errors: 1.0,
            sum: 0.5,
            buckets: Vec::new(),
        };
        let mut store = MetricsStore::new(PACE);
        store
            .push(secs(0), reading(&[(route("/"), count(10.0))]))
            .unwrap();
        store
            .push(
                secs(15),
                reading(&[(route("/"), count(10.0)), (route("/pay"), failing.clone())]),
            )
            .unwrap();

        assert_eq!(grew(&store, WINDOW, &route("/pay")), Some(failing));
    }

    #[test]
    fn a_missing_subject_keeps_its_totals_and_its_base() {
        let mut store = MetricsStore::new(PACE);
        store
            .push(secs(0), reading(&[(route("/"), count(10.0))]))
            .unwrap();
        store
            .push(secs(15), reading(&[(route("/"), count(15.0))]))
            .unwrap();
        store.push(secs(30), reading(&[])).unwrap();
        assert_eq!(grew(&store, WINDOW, &route("/")), Some(count(5.0)));

        // A negative counter is ignored, as if the subject were missing.
        store
            .push(secs(45), reading(&[(route("/"), count(-1.0))]))
            .unwrap();
        store
            .push(secs(60), reading(&[(route("/"), count(18.0))]))
            .unwrap();
        assert_eq!(grew(&store, WINDOW, &route("/")), Some(count(8.0)));
    }

    #[test]
    fn a_read_after_a_gap_starts_a_new_run() {
        let both = |home, blog| reading(&[(route("/"), count(home)), (route("/b"), count(blog))]);
        let mut store = MetricsStore::new(PACE);
        store.push(secs(0), both(10.0, 1.0)).unwrap();
        store.push(secs(15), both(12.0, 2.0)).unwrap();
        // The first read after a gap gives no rate, though the span reaches into the run before.
        store
            .push(secs(61), reading(&[(route("/"), count(20.0))]))
            .unwrap();
        assert!(store.change(WINDOW).is_none());

        // `/b` was missing when the run started, so its return adds nothing.
        store.push(secs(76), both(25.0, 50.0)).unwrap();
        let change = store.change(WINDOW).expect("a change");
        assert_eq!(change.covered, secs(30));
        assert_eq!(grew(&store, WINDOW, &route("/")), Some(count(7.0)));
        assert_eq!(grew(&store, WINDOW, &route("/b")), Some(count(1.0)));

        store.push(secs(91), both(25.0, 53.0)).unwrap();
        assert_eq!(grew(&store, PACE, &route("/b")), Some(count(3.0)));

        // After a gap of 30 min, the line of 15 min holds only the new run at its right end.
        for at in [1_891, 1_906] {
            store.push(secs(at), both(30.0, 60.0)).unwrap();
        }
        assert!(!store.reaches(secs(900)));

        // A late read moves the first plotted pair 17 s inside the span. The run began before the
        // span, so the line still counts as full.
        let mut store = MetricsStore::new(PACE);
        let late = (0..60).map(|n| 32 + 15 * n);
        for at in [0, 15].into_iter().chain(late) {
            store.push(secs(at), both(at as f64, 0.0)).unwrap();
        }
        assert!(store.reaches(secs(900)));

        // A gap longer than the fine part moves every read to the coarse part. The run after it
        // carries on from the totals and the covered time of the read before.
        let mut store = MetricsStore::new(PACE);
        for (at, total) in [(285, 1.0), (300, 3.0), (4_000, 100.0), (4_005, 104.0)] {
            store
                .push(secs(at), reading(&[(route("/"), count(total))]))
                .unwrap();
        }
        let change = store.change(secs(3_710)).expect("a change");
        assert_eq!(change.covered, secs(5));
        assert_eq!(change.cells, vec![(&route("/"), count(4.0))]);
        assert_eq!(grew(&store, WINDOW, &route("/")), Some(count(6.0)));
    }

    #[test]
    fn buckets_match_by_bound_and_new_bounds_widen_the_store() {
        let request = |count: f64, buckets: Vec<f64>| Cell {
            count,
            buckets,
            ..Cell::default()
        };
        let job = Subject::Job {
            module: None,
            class: String::new(),
        };
        let with_bounds = |bounds: Vec<f64>, cell: Cell| Reading {
            bounds,
            series: HashMap::from([((route("/"), String::new()), cell)]),
        };
        let mut store = MetricsStore::new(PACE);
        // A job comes before the first request, so before the first bounds.
        store
            .push(secs(0), reading(&[(job.clone(), count(1.0))]))
            .unwrap();
        store
            .push(
                secs(15),
                with_bounds(vec![0.1, 1.0], request(2.0, vec![1.0, 2.0])),
            )
            .unwrap();
        store
            .push(
                secs(30),
                with_bounds(vec![0.1, 1.0], request(4.0, vec![2.0, 4.0])),
            )
            .unwrap();
        store
            .push(secs(45), reading(&[(job.clone(), count(3.0))]))
            .unwrap();
        assert_eq!(store.len(), 4);
        assert_eq!(
            grew(&store, WINDOW, &route("/")),
            Some(request(4.0, vec![2.0, 4.0]))
        );
        assert_eq!(grew(&store, WINDOW, &job).map(|cell| cell.count), Some(2.0));

        // The same bounds in another order.
        store
            .push(
                secs(60),
                with_bounds(vec![1.0, 0.1], request(5.0, vec![5.0, 3.0])),
            )
            .unwrap();
        assert_eq!(
            grew(&store, PACE, &route("/")),
            Some(request(1.0, vec![1.0, 1.0]))
        );
        // A bucket missing from a read adds nothing and keeps its base.
        store
            .push(secs(75), with_bounds(vec![1.0], request(6.0, vec![6.0])))
            .unwrap();
        assert_eq!(
            grew(&store, PACE, &route("/")),
            Some(request(1.0, vec![0.0, 1.0]))
        );
        // A new bound widens the store. Its bucket starts at the next read.
        store
            .push(
                secs(90),
                with_bounds(vec![0.1, 0.5, 1.0], request(7.0, vec![4.0, 5.0, 7.0])),
            )
            .unwrap();
        assert_eq!(store.bounds, [0.1, 0.5, 1.0]);
        assert_eq!(
            grew(&store, WINDOW, &route("/")),
            Some(request(7.0, vec![4.0, 0.0, 7.0]))
        );
        assert_eq!(grew(&store, WINDOW, &job).map(|cell| cell.count), Some(2.0));

        // The app changes its bounds, in the next thinning step: the read at 300 s stays a day.
        // The old bounds go once no kept read gave them, though the route stays. So they no
        // longer count towards the caps.
        let two = |count: f64| with_bounds(vec![2.0], request(count, vec![count]));
        store.push(secs(300), two(8.0)).unwrap();
        store.push(secs(315), two(9.0)).unwrap();
        assert_eq!(store.bounds, [0.1, 0.5, 1.0, 2.0]);
        store.push(secs(91) + WINDOW, two(9.0)).unwrap();
        assert_eq!(store.bounds, [2.0]);
        // Every kept row lost the same buckets: from the read at 300 s, the route and its bucket
        // of 2 grew by what was pushed.
        store.push(secs(106) + WINDOW, two(10.0)).unwrap();
        assert_eq!(
            grew(&store, WINDOW, &route("/")),
            Some(request(2.0, vec![2.0]))
        );
    }

    #[test]
    fn a_day_of_reads_is_thinned_and_keeps_its_figures() {
        let started = Instant::now();
        let gone = route("/old");
        let stays = |n: u64| (n % 5) as f64;
        let mut store = MetricsStore::new(PACE);
        let mut total = 0.0;
        let mut full = 0;
        for n in 0..7_000 {
            total += stays(n);
            // `/old` comes first, so dropping it moves the row of `/`.
            let mut cells = Vec::new();
            if n < 1_000 {
                cells.push((gone.clone(), count(n as f64)));
            }
            if n > 0 {
                cells.push((route("/"), count(total)));
            }
            store.push(PACE * n as u32, reading(&cells)).unwrap();

            assert!(store.len() <= 520);
            match n + 1 {
                // Reads 0 s to 885 s fall one pace short of 15 min; the next read reaches it.
                60 => assert!(!store.reaches(secs(900))),
                61 => assert!(store.reaches(secs(900))),
                5_760 => full = store.len(),
                6_000 => assert!(grew(&store, WINDOW, &gone).is_some()),
                pushes if pushes > 5_760 => assert!(store.len() <= full),
                _ => {}
            }
        }

        let change = store.change(WINDOW).expect("a change");
        // The span starts at a kept read at most a step inside it, which reaches the span.
        assert!(store.reaches(WINDOW));
        assert!(change.covered >= WINDOW - STEP && change.covered <= WINDOW);
        let oldest = 6_999 - change.covered.as_secs() / PACE.as_secs();
        let pushed: f64 = (oldest + 1..7_000).map(stays).sum();
        assert_eq!(change.cells, vec![(&route("/"), count(pushed))]);

        // "Try again" can read faster than the pace. Two hours of reads 1 s apart keep the bound,
        // and the figures.
        let burst = PACE * 7_000;
        for n in 0..7_200 {
            let reading = reading(&[(route("/"), count(total + n as f64))]);
            store.push(burst + secs(n), reading).unwrap();
            assert!(store.len() <= 520);
        }
        let change = store.change(secs(60)).expect("a change");
        assert_eq!(change.cells[0].1.count, change.covered.as_secs_f64());

        // The read that starts a run is never replaced: after a gap, two reads 1 s apart, in one
        // step, give a rate.
        let after = burst + secs(7_300);
        for n in 0..2 {
            let reading = reading(&[(route("/"), count(total + 7_200.0 + n as f64))]);
            store.push(after + secs(n), reading).unwrap();
        }
        assert_eq!(
            store.change(secs(60)).map(|change| change.covered),
            Some(secs(1))
        );
        assert!(store.len() <= 520);
        assert!(started.elapsed() < secs(1), "took {:?}", started.elapsed());
    }

    #[test]
    fn too_many_series_are_refused_as_a_whole() {
        let jobs = |range: std::ops::Range<usize>| {
            let mut text = format!("# TYPE {JOBS} histogram\n");
            for job in range {
                text.push_str(&format!("{JOBS}_count{{laravel_job_name=\"J{job}\"}} 1\n"));
            }
            text
        };
        // 3 numbers per job.
        let metrics = LiveMetrics::with_clock(Arc::new(|| Duration::ZERO));
        let mut sink = metrics.sink();
        sink(Ok(jobs(0..MAX_ROW / 3 + 1)));
        let too_many = Some(Err(NotKept::TooManySeries { limit: MAX_ROW }));
        assert_eq!(metrics.state().last, too_many);
        assert_eq!(metrics.lock().0.len(), 0);

        // The store counts every series of its kept reads.
        let mut store = MetricsStore::new(PACE);
        let half = MAX_ROW / 6 + 1;
        store
            .push(secs(0), Reading::of(&jobs(0..half)).unwrap())
            .unwrap();
        let other = || Reading::of(&jobs(half..2 * half)).unwrap();
        assert_eq!(store.push(secs(15), other()), Err(TooMany));
        assert_eq!(store.len(), 1);
        // Series that no kept read holds count for nothing: once the read of the first half is a
        // day old, the other half fits.
        assert_eq!(store.push(WINDOW + secs(15), other()), Ok(()));
        assert_eq!(store.len(), 1);

        // Long labels count too: the labels and the subject of each series.
        let named = |name: String| {
            Reading::of(&format!(
                "# TYPE {JOBS} histogram\n{JOBS}_count{{laravel_job_name=\"{name}\"}} 1\n"
            ))
        };
        assert_eq!(named("J".repeat(MAX_KEY_BYTES / 2)), Err(TooMany));
        let mut store = MetricsStore::new(PACE);
        let quarter = MAX_KEY_BYTES / 4;
        store
            .push(secs(0), named("A".repeat(quarter)).unwrap())
            .unwrap();
        let longer = named("B".repeat(quarter)).unwrap();
        assert_eq!(store.push(secs(15), longer), Err(TooMany));
    }

    /// An answer of `modules` modules, each with 10 routes and one job, in the shape of the recorded
    /// lines. The last route of each module answers 500.
    fn large_answer(modules: usize) -> String {
        use std::fmt::Write;
        let histogram = |text: &mut String, family: &str, bounds: &[&str], labels: &str| {
            for (at, le) in bounds.iter().enumerate() {
                writeln!(text, "{family}_bucket{{{labels},le=\"{le}\"}} {at}").unwrap();
            }
            writeln!(text, "{family}_sum{{{labels}}} 0.25").unwrap();
            writeln!(text, "{family}_count{{{labels}}} {}", bounds.len() - 1).unwrap();
        };
        let seconds = [
            "0.005", "0.01", "0.025", "0.05", "0.075", "0.1", "0.25", "0.5", "0.75", "1", "2.5",
            "5", "7.5", "10", "+Inf",
        ];
        let queries = [
            "0", "1", "2", "5", "10", "25", "50", "100", "250", "500", "1000", "+Inf",
        ];
        let scope = r#"otel_scope_name="nwidart/laravel-metrics""#;
        let route = |module: usize, route: usize| format!("/module-{module}/route-{route}/{{id}}");
        let mut text = String::from("# TYPE http_server_request_duration_seconds histogram\n");
        for (module, at) in (0..modules).flat_map(|module| (0..10).map(move |at| (module, at))) {
            let status = if at == 9 { 500 } else { 200 };
            let labels = format!(
                r#"http_request_method="GET",http_response_status_code="{status}",http_route="{}",network_protocol_version="1.1",{scope},url_scheme="http""#,
                route(module, at)
            );
            histogram(&mut text, REQUESTS, &seconds, &labels);
        }
        text.push_str("# TYPE laravel_db_queries histogram\n");
        for (module, at) in (0..modules).flat_map(|module| (0..10).map(move |at| (module, at))) {
            let labels = format!(r#"http_route="{}",{scope}"#, route(module, at));
            histogram(&mut text, "laravel_db_queries", &queries, &labels);
        }
        text.push_str("# TYPE messaging_process_duration_seconds histogram\n");
        for module in 0..modules {
            let labels = format!(
                r#"laravel_job_name="Modules\\Module{module}\\Jobs\\Work",messaging_destination_name="default",messaging_operation_name="process",messaging_system="database",{scope}"#
            );
            histogram(&mut text, JOBS, &seconds, &labels);
        }
        text
    }

    #[test]
    fn a_large_answer_is_folded_within_the_budget() {
        let text = large_answer(60);
        let started = Instant::now();
        let reading = Reading::of(&text).unwrap();
        let took = started.elapsed();
        println!("folded {} bytes in {took:?}", text.len());

        assert_eq!(reading.series.len(), 660);
        assert_eq!(reading.bounds.len(), 14);
        let errors: f64 = reading.series.values().map(|cell| cell.errors).sum();
        assert_eq!(errors, 60.0 * 14.0);
        let job = Subject::Job {
            module: None,
            class: r"Modules\Module7\Jobs\Work".to_owned(),
        };
        let of = |subject: &Subject| {
            let mut cells = reading
                .series
                .iter()
                .filter(|((kept, _), _)| kept == subject);
            let (_, cell) = cells.next().unwrap();
            assert!(cells.next().is_none());
            cell
        };
        assert_eq!(of(&job).count, 14.0);
        let request = Subject::Request {
            module: None,
            route: Some("/module-7/route-0/{id}".to_owned()),
            method: "GET".to_owned(),
        };
        let folded = of(&request);
        assert_eq!((folded.count, folded.errors, folded.sum), (14.0, 0.0, 0.25));
        assert_eq!(folded.buckets, (0..14).map(f64::from).collect::<Vec<_>>());
        assert!(took < secs(1), "took {took:?}");
    }

    /// 26 hours of reads of 8 modules of 10 routes and 8 jobs, 15 s apart (design D1 of the
    /// hardening change). 8 modules run in under 2 s in a debug build; the 60 of `large_answer`
    /// take 13 s.
    #[test]
    fn a_full_window_of_a_large_app_holds_its_bound_and_stays_flat() {
        let template = Reading::of(&large_answer(8)).unwrap();
        let subjects = template.series.len();
        let row = subjects * (FIXED + template.bounds.len()) * size_of::<f64>();
        // Each subject is held twice, in its column and in the index; its labels once.
        let identity: usize = template
            .series
            .keys()
            .map(|(subject, labels)| 2 * subject.bytes() + labels.len())
            .sum();
        // Per subject: its column, its entry in the index, its map of bases with room for 3 and
        // its one base. The two queues have room for 768 reads: 512 coarse and 256 fine.
        let per_subject = size_of::<Column>()
            + size_of::<(Subject, usize)>()
            + 3 * size_of::<(String, Base)>()
            + row / subjects;
        let maps = subjects * per_subject + 768 * size_of::<Read>();
        let bound = 520 * row + identity + maps;
        // Every counter grows by one each read.
        let read = |n: u32| {
            let mut reading = template.clone();
            for cell in reading.series.values_mut() {
                for counter in [&mut cell.count, &mut cell.errors, &mut cell.sum]
                    .into_iter()
                    .chain(&mut cell.buckets)
                {
                    *counter += f64::from(n);
                }
            }
            reading
        };
        let mut store = MetricsStore::new(PACE);
        let empty = store.bytes_held();
        let mut full = 0;
        for n in 0..6_240 {
            store.push(PACE * n, read(n)).unwrap();
            let held = store.bytes_held();
            assert!(held <= bound, "read {n} holds {held} bytes, over {bound}");
            match n + 1 {
                1 => assert!(empty < held),
                5_760 => full = held,
                pushes if pushes > 5_760 => assert!(held <= full + row, "read {n} holds {held}"),
                _ => {}
            }
        }
        println!("{subjects} subjects hold {full} bytes, under {bound}");
    }

    #[test]
    fn the_real_clock_adds_the_time_asleep_and_never_goes_back() {
        // What `Instant` and the wall clock ran between calls: awake, a night asleep, the wall clock
        // set back an hour, awake.
        let calls = [(15, 15), (15, 8 * 3600), (15, 0), (15, 15)];
        let (mut instant, mut offset) = (Duration::ZERO, Duration::ZERO);
        let times: Vec<Duration> = calls
            .into_iter()
            .map(|(instant_ran, wall_ran)| {
                offset = ahead(offset, secs(instant_ran), secs(wall_ran));
                instant += secs(instant_ran);
                instant + offset
            })
            .collect();

        let night = 8 * 3600 - 15;
        assert_eq!(
            times,
            [
                secs(15),
                secs(30 + night),
                secs(45 + night),
                secs(60 + night)
            ]
        );
    }
}
