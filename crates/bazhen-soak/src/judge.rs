//! The verdict on a soak run, from what its driver and workers recorded: one result per criterion,
//! each judged on its own signal, so a run that fails says which promise it broke. Discrete faults
//! (a death, a hang-up, a lost line, a seam that differs) count over the whole run, warm-up
//! included; slopes, baselines and echo latency only over the measured window.
//!
//! Nothing passes for want of data. Each criterion needs evidence that it was exercised: the
//! terminals the driver opened are what every program, holder, state and attach is checked
//! against, so one that never started or was never seen fails. A criterion only a longer run could
//! judge, such as a slope over a window shorter than a slope needs, is `unmeasured`, which fails
//! the gate and not the smoke run.
//!
//! Loss is judged on what each attach saw against what the worker had written by then: an attach
//! must see every marker written a moment before it last read, in order, and every worker terminal
//! is attached at least twice over its life. Lines that scroll out of a holder's history between
//! two attaches are gone by design, and no attach is asked for them.
//!
//! Each detail reads as the judge first written in TypeScript wrote it, number for number, so a run
//! judged again compares with its first verdict by text.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::event::{DaemonSample, Event, HolderSample, MarkerRun, Phase, Sample, TerminalSample};
use crate::profile::{HOUR, Lives, MIB, Options, SEC};

/// Probe intervals a worker may miss before it counts as stopped: one slow reply isn't silence.
const SILENT_PROBES: f64 = 3.0;
/// The fewest points a slope is fitted to, after the readings are pooled.
const MIN_SLOPE_POINTS: usize = 6;
/// The part of the measured window a slope's points must span.
const SLOPE_COVERAGE: f64 = 0.8;
/// How many pools a slope window's readings fall into, each fitted as its median.
const POOLS_PER_SLOPE_WINDOW: f64 = 12.0;
/// How long a worker shorter-lived than this may go unchecked, and the least it may live.
const MIN_CHECKED_MS: f64 = 30_000.0;
/// How far a view's markers may trail its worker's when the view closes: an attach must see every
/// marker written longer ago. A worker counts a marker written once the OS has taken the bytes, so
/// the holder is behind by one PTY buffer and one flood batch at most, which a holder still reading
/// drains in milliseconds. One that hasn't in a second has stalled, which is a fault; the worst
/// tail is reported either way.
const WRITE_LAG_MS: f64 = 1_000.0;
/// The fewest daemon lives whose baselines are fitted for growth across lives.
const MIN_LIVES: usize = 3;
/// The end of a one-life window whose slope is judged again on its own: over a day, a leak that
/// starts late moves the whole window's robust slope hardly at all.
const TAIL_MS: f64 = 6.0 * HOUR;
/// What a float may be off by and still sit on a bar: 1 MiB/h fitted is not 0.9999999.
const EPSILON: f64 = 1e-9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Fail,
    Unmeasured,
}

impl Status {
    fn rank(self) -> u8 {
        match self {
            Self::Fail => 0,
            Self::Unmeasured => 1,
            Self::Pass => 2,
        }
    }

    fn shout(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Unmeasured => "UNMEASURED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Criterion {
    pub name: String,
    pub status: Status,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub pass: bool,
    pub criteria: Vec<Criterion>,
}

/// `x` as a verdict writes it: the shortest digits that read back as `x`.
fn num(x: f64) -> String {
    x.to_string()
}

/// `x` to `digits` places.
fn fixed(x: f64, digits: usize) -> String {
    format!("{x:.digits$}")
}

/// `t`, milliseconds since the epoch, as a UTC time to the millisecond.
fn iso(t: f64) -> String {
    // Written whole, the time reads back as an i64 with no cast that could wrap.
    format!("{:.0}", t.trunc())
        .parse::<i64>()
        .ok()
        .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
        .map_or_else(
            || "an invalid time".to_owned(),
            |at| at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        )
}

fn result(name: &str, faults: &[String], measured: &str) -> Criterion {
    if faults.is_empty() {
        Criterion {
            name: name.to_owned(),
            status: Status::Pass,
            detail: measured.to_owned(),
        }
    } else {
        Criterion {
            name: name.to_owned(),
            status: Status::Fail,
            detail: faults.join("; "),
        }
    }
}

fn unmeasured(name: &str, why: &str) -> Criterion {
    Criterion {
        name: name.to_owned(),
        status: Status::Unmeasured,
        detail: why.to_owned(),
    }
}

fn at_least(value: f64, bar: f64) -> bool {
    value >= bar - EPSILON
}

/// Whether two numbers are equal as JavaScript's `===` has it: never for NaN, and 0 is -0.
fn same(a: f64, b: f64) -> bool {
    a.partial_cmp(&b) == Some(Ordering::Equal)
}

fn ascending(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

/// A count as a number to divide or compare with one. Counts here are far below 2^32.
fn count(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

/// The median of `values`, NaN for none.
fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| ascending(*a, *b));
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted.get(mid).copied().unwrap_or(f64::NAN)
    } else {
        let below = mid.checked_sub(1).and_then(|i| sorted.get(i)).copied();
        f64::midpoint(
            below.unwrap_or(f64::NAN),
            sorted.get(mid).copied().unwrap_or(f64::NAN),
        )
    }
}

type Point = (f64, f64);

/// The Theil–Sen slope of `points`, in y per x: the median of the slopes between every two points
/// at different x. One reading far off the rest moves it hardly at all, where it would drag a
/// least-squares line. Zero when no two points differ in x.
pub fn theil_sen(points: &[Point]) -> f64 {
    let mut slopes = Vec::new();
    for (i, (x1, y1)) in points.iter().enumerate() {
        for (x2, y2) in points.iter().skip(i + 1) {
            if !same(*x1, *x2) {
                slopes.push((y2 - y1) / (x2 - x1));
            }
        }
    }
    if slopes.is_empty() {
        0.0
    } else {
        median(&slopes)
    }
}

/// The pairs of `items` grouped by `key`, the groups in the order each key was first seen.
fn group_by<T, K: Eq + std::hash::Hash + Clone>(
    items: impl IntoIterator<Item = T>,
    key: impl Fn(&T) -> K,
) -> Vec<(K, Vec<T>)> {
    let mut at: HashMap<K, usize> = HashMap::new();
    let mut groups: Vec<(K, Vec<T>)> = Vec::new();
    for item in items {
        let k = key(&item);
        if let Some(group) = at.get(&k).and_then(|&i| groups.get_mut(i)) {
            group.1.push(item);
        } else {
            at.insert(k.clone(), groups.len());
            groups.push((k, vec![item]));
        }
    }
    groups
}

/// The bits of a number, as a key that groups as JavaScript's `Map` does a number, for numbers
/// that are never NaN or -0 here.
fn bits(x: f64) -> u64 {
    x.to_bits()
}

/// `points` pooled by x into spans of `width`, each pool as its medians: a day of readings every
/// 30 s, fitted pair by pair, would be millions of slopes.
fn pooled(points: &[Point], width: f64) -> Vec<Point> {
    group_by(points.iter().copied(), |(x, _)| bits((x / width).floor()))
        .into_iter()
        .map(|(_, pool)| {
            let xs: Vec<f64> = pool.iter().map(|p| p.0).collect();
            let ys: Vec<f64> = pool.iter().map(|p| p.1).collect();
            (median(&xs), median(&ys))
        })
        .collect()
}

/// The nearest-rank percentile `p` (0–100) of `values`, NaN for none.
pub fn percentile(values: &[f64], p: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| ascending(*a, *b));
    let rank = ((p / 100.0) * count(sorted.len())).ceil() - 1.0;
    let index = format!("{:.0}", rank.max(0.0)).parse::<usize>().ok();
    index
        .and_then(|i| sorted.get(i))
        .copied()
        .unwrap_or(f64::NAN)
}

fn largest(values: impl IntoIterator<Item = f64>) -> f64 {
    values
        .into_iter()
        .fold(f64::NEG_INFINITY, |a, b| if b > a { b } else { a })
}

/// What the run recorded, as each criterion reads it.
struct Run<'a> {
    events: Vec<&'a Event>,
    opens: Vec<Open<'a>>,
    samples: Vec<&'a Sample>,
    /// When each terminal's close was recorded.
    closes: HashMap<&'a str, f64>,
    /// The measured window; infinite where the run recorded none.
    from: f64,
    to: f64,
    /// The last thing the run recorded.
    end: f64,
    options: &'a Options,
}

#[derive(Clone, Copy)]
struct Open<'a> {
    t: f64,
    name: &'a str,
    load: &'a str,
}

impl Run<'_> {
    fn closed_by(&self, name: &str, t: f64) -> bool {
        self.closes.get(name).copied().unwrap_or(f64::INFINITY) <= t
    }

    fn has_window(&self) -> bool {
        self.from.is_finite() && self.to.is_finite()
    }

    fn in_window(&self, t: f64) -> bool {
        t >= self.from && t <= self.to
    }

    /// Whether the measured window is long enough to fit a slope over.
    fn slope_fits(&self) -> bool {
        self.has_window() && self.to - self.from >= self.options.slope_window_ms
    }

    fn workers(&self) -> Vec<Open<'_>> {
        self.opens
            .iter()
            .filter(|o| o.load != "agent")
            .copied()
            .collect()
    }
}

fn duration(run: &Run<'_>) -> Criterion {
    if !run.has_window() {
        return unmeasured("duration", "the run recorded no measured window");
    }
    let hours = (run.to - run.from) / HOUR;
    let needed = run.options.min_measured_ms / HOUR;
    let faults = if run.to - run.from < run.options.min_measured_ms {
        vec![format!(
            "measured {} h of {} h",
            fixed(hours, 2),
            num(needed)
        )]
    } else {
        vec![]
    };
    result(
        "duration",
        &faults,
        &format!("measured {} h", fixed(hours, 2)),
    )
}

/// A map in the order its keys were first set, where setting a key it holds keeps its place, as
/// JavaScript's `Map` is.
#[derive(Default)]
struct Ordered<V> {
    entries: Vec<(String, V)>,
}

impl<V: Copy> Ordered<V> {
    fn get(&self, key: &str) -> Option<V> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
    }

    fn set(&mut self, key: &str, value: V) {
        match self.entries.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = value,
            None => self.entries.push((key.to_owned(), value)),
        }
    }

    fn delete(&mut self, key: &str) {
        self.entries.retain(|(k, _)| k != key);
    }
}

fn holder_deaths(run: &Run<'_>) -> Criterion {
    if run.samples.is_empty() {
        return result("holder-deaths", &["no sample was taken".to_owned()], "");
    }
    let mut alive: Ordered<f64> = Ordered::default();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut faults = Vec::new();
    for sample in &run.samples {
        let mut now: Ordered<f64> = Ordered::default();
        for h in &sample.holders {
            now.set(&h.name, h.pid);
            seen.insert(&h.name);
        }
        for (name, pid) in alive.entries.clone() {
            let there = now.get(&name);
            if there.is_some_and(|p| same(p, pid)) || run.closed_by(&name, sample.t) {
                continue;
            }
            let what = if there.is_some() {
                "was replaced"
            } else {
                "died"
            };
            faults.push(format!("{name}'s holder {} {what} unasked", num(pid)));
            alive.delete(&name);
        }
        for (name, pid) in &now.entries {
            if !run.closed_by(name, sample.t) {
                alive.set(name, *pid);
            }
        }
    }
    for open in &run.opens {
        let sampled_open = run
            .samples
            .iter()
            .any(|s| s.listed > open.t && !run.closed_by(open.name, s.t));
        if sampled_open && !seen.contains(open.name) {
            faults.push(format!("{} never had a holder", open.name));
        }
    }
    let measured = format!("{} samples, no holder died unasked", run.samples.len());
    result("holder-deaths", &faults, &measured)
}

/// Workers that never started, or whose probes stopped with their terminal open: blocked, or
/// killed with no word.
fn silences(run: &Run<'_>) -> Vec<String> {
    let silent_ms = SILENT_PROBES * run.options.probe_every_ms;
    let mut start_of: HashMap<&str, f64> = HashMap::new();
    let mut probes_of: HashMap<&str, Vec<f64>> = HashMap::new();
    for event in &run.events {
        match event {
            Event::Start { t, name, .. } => {
                start_of.insert(name, *t);
            }
            Event::Probe { t, name, .. } => probes_of.entry(name).or_default().push(*t),
            _ => {}
        }
    }
    let mut faults = Vec::new();
    for open in run.workers() {
        let until = run
            .closes
            .get(open.name)
            .copied()
            .unwrap_or(run.end)
            .min(run.end);
        let Some(started) = start_of.get(open.name).copied() else {
            if until - open.t > silent_ms {
                faults.push(format!("{} never started", open.name));
            }
            continue;
        };
        let mut times = vec![open.t, started];
        times.extend(probes_of.get(open.name).into_iter().flatten().copied());
        times.push(until);
        if let Some(pair) = times.windows(2).find(|pair| match pair {
            [before, after] => after - before > silent_ms,
            _ => false,
        }) && let Some(before) = pair.first()
        {
            faults.push(format!("{} went silent after {}", open.name, num(*before)));
        }
    }
    faults
}

fn children(run: &Run<'_>) -> Criterion {
    let starts = group_by(
        run.events.iter().filter_map(|e| match e {
            Event::Start { name, .. } => Some(name.as_str()),
            _ => None,
        }),
        |name| *name,
    );
    let opened: HashSet<&str> = run.opens.iter().map(|o| o.name).collect();
    let mut faults = Vec::new();
    if run.workers().is_empty() {
        faults.push("no worker terminal was opened".to_owned());
    }
    for (name, started) in &starts {
        if started.len() > 1 {
            faults.push(format!("{name} was started twice"));
        }
    }
    for (name, _) in &starts {
        if !opened.contains(name) {
            faults.push(format!("{name} started in a terminal never opened"));
        }
    }
    for event in &run.events {
        if let Event::Hup { t, name } = event
            && !run.closed_by(name, *t)
        {
            faults.push(format!("{name} was hung up unasked"));
        }
    }
    for event in &run.events {
        if let Event::Exit { t, name, why } = event
            && !run.closed_by(name, *t)
        {
            faults.push(format!("{name} exited unasked ({why})"));
        }
    }
    faults.extend(silences(run));
    for event in &run.events {
        if let Event::Orphan { name, pid, .. } = event {
            faults.push(format!(
                "{name}'s program {} outlived its holder",
                num(*pid)
            ));
        }
    }
    let measured = format!("{} programs, each ended only by its close", starts.len());
    result("children", &faults, &measured)
}

/// Whether a terminal not closed may show its state for a while, on its way to running: a daemon
/// just started knows its terminals only once it has found their holders again, and the soak makes
/// its agent exit, to respawn it. A shell exits only if it broke.
fn passing(terminal: &TerminalSample, settled: bool) -> bool {
    let state = terminal.state.as_str();
    state == "creating"
        || state == "starting"
        || (state == "unknown" && !settled)
        || (state == "exited" && terminal.load == "agent")
}

/// Faults in the order first found, each once.
#[derive(Default)]
struct Faults {
    list: Vec<String>,
}

impl Faults {
    fn add(&mut self, fault: String) {
        if !self.list.contains(&fault) {
            self.list.push(fault);
        }
    }
}

fn terminal_states(run: &Run<'_>) -> Criterion {
    let up: Vec<&&Sample> = run.samples.iter().filter(|s| s.daemon.is_some()).collect();
    if up.is_empty() {
        return result(
            "terminal-states",
            &["no sample saw the daemon up".to_owned()],
            "",
        );
    }
    let mut faults = Faults::default();
    let mut since: HashMap<&str, f64> = HashMap::new();
    for sample in up {
        let shown: HashSet<&str> = sample.terminals.iter().map(|t| t.name.as_str()).collect();
        for open in &run.opens {
            if open.t < sample.listed
                && !shown.contains(open.name)
                && !run.closed_by(open.name, sample.t)
            {
                faults.add(format!("{} was missing from the daemon's state", open.name));
            }
        }
        for terminal in &sample.terminals {
            let name = terminal.name.as_str();
            if run.closed_by(name, sample.t) || terminal.state == "running" {
                since.remove(name);
            } else if passing(terminal, sample.settled) {
                let from = *since.entry(name).or_insert(sample.t);
                if sample.t - from > run.options.starting_ms {
                    faults.add(format!("{name} was stuck {}", terminal.state));
                }
            } else {
                faults.add(format!("{name} was {}", terminal.state));
            }
        }
    }
    let measured = format!("{} terminals, none lost or broken", run.opens.len());
    result("terminal-states", &faults.list, &measured)
}

/// Where the numbers `runs` hold skip or repeat: each two in a row that aren't n, n + 1.
fn breaks(runs: &[MarkerRun]) -> Vec<String> {
    runs.windows(2)
        .filter_map(|pair| match pair {
            [[_, a], [b, _]] if !same(*b, a + 1.0) => Some(if b <= a {
                format!("{} after {}", num(*b), num(*a))
            } else {
                format!("{}..{} missing", num(a + 1.0), num(b - 1.0))
            }),
            _ => None,
        })
        .collect()
}

fn newest(runs: &[MarkerRun]) -> f64 {
    largest(runs.iter().map(|[_, last]| *last))
}

fn how_many(runs: &[MarkerRun]) -> f64 {
    runs.iter().map(|[first, last]| last - first + 1.0).sum()
}

/// How far a view that saw markers up to `up_to` trailed its worker when it closed at `until`:
/// since the first of the worker's records, by then, of markers past `up_to`, with that record's
/// count. None for a view that trailed no record. `written` is in time order, its counts only
/// rising.
fn tail_at(written: &[(f64, f64)], until: f64, up_to: f64) -> (f64, f64) {
    let mut tail = (0.0, up_to);
    for (t, n) in written.iter().rev() {
        if *t > until {
            continue;
        }
        if *n <= up_to {
            break;
        }
        tail = (until - t, *n);
    }
    tail
}

/// `ms` in seconds, to the hundredth.
fn secs(ms: f64) -> String {
    format!("{} s", fixed(ms / SEC, 2))
}

struct Seen<'a> {
    t: f64,
    until: f64,
    name: &'a str,
    runs: Vec<MarkerRun>,
}

/// Every attach whole and in order, and holding every marker its worker had written a moment
/// before its stream was last read; and every worker terminal open long enough attached at least
/// twice over its life, its markers moving on from the attach that ended first to the one that
/// ended last: a terminal whose output stopped, or that no attach saw, proves nothing about loss.
/// One closed sooner than it could be checked is a fault of the run's.
fn output_loss(run: &Run<'_>) -> Criterion {
    let seen: Vec<Seen<'_>> = run
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Attach {
                t,
                until,
                name,
                snapshot,
                stream,
            } => Some(Seen {
                t: *t,
                until: *until,
                name,
                runs: snapshot.iter().chain(stream).copied().collect(),
            }),
            _ => None,
        })
        .collect();
    let (mut faults, worst_tail) = views(run, &seen);
    let tails = format!(
        "the worst tail at a view's close {}, of {}",
        secs(worst_tail),
        secs(WRITE_LAG_MS)
    );
    if !run.has_window() {
        return if faults.is_empty() {
            unmeasured("output-loss", "the run recorded no measured window")
        } else {
            result("output-loss", &faults, "")
        };
    }
    let watched = watched(run, &seen, &mut faults);
    if watched == 0 {
        faults.push("no worker terminal was open 30 s of the window to check".to_owned());
    }
    let measured = format!(
        "{watched} terminals, every marker written seen once, in order, and moving on; {tails}"
    );
    result("output-loss", &faults, &measured)
}

/// Each attach's breaks, and its tail at its close where that was too long; and the worst tail.
fn views(run: &Run<'_>, seen: &[Seen<'_>]) -> (Vec<String>, f64) {
    let mut faults: Vec<String> = seen
        .iter()
        .flat_map(|a| {
            breaks(&a.runs)
                .into_iter()
                .map(move |b| format!("{} at {}: {b}", a.name, num(a.t)))
        })
        .collect();
    let mut written: HashMap<&str, Vec<(f64, f64)>> = HashMap::new();
    for event in &run.events {
        if let Event::Marker { t, name, n } = event {
            written.entry(name).or_default().push((*t, *n));
        }
    }
    let mut worst_tail: f64 = 0.0;
    for a in seen {
        let up_to = newest(&a.runs);
        let (ms, n) = tail_at(
            written.get(a.name).map_or(&[][..], Vec::as_slice),
            a.until,
            up_to,
        );
        worst_tail = worst_tail.max(ms);
        if ms >= WRITE_LAG_MS {
            faults.push(format!(
                "{} at {} saw up to {}, of {} written {} ms before it closed",
                a.name,
                num(a.t),
                num(up_to),
                num(n),
                num(ms)
            ));
        }
    }
    (faults, worst_tail)
}

/// How many worker terminals were open long enough in the window to check, each checked against
/// the attaches that saw it.
fn watched(run: &Run<'_>, seen: &[Seen<'_>], faults: &mut Vec<String>) -> usize {
    let workers = run.workers();
    if workers.is_empty() {
        faults.push("no worker terminal was opened".to_owned());
    }
    let mut checkable: Vec<&Seen<'_>> = seen.iter().filter(|a| how_many(&a.runs) >= 2.0).collect();
    checkable.sort_by(|a, b| ascending(a.until, b.until));
    let checkable = group_by(checkable, |a| a.name);
    let mut watched = 0;
    for Open {
        name, t: opened, ..
    } in workers
    {
        let closed = run.closes.get(name).copied().unwrap_or(f64::INFINITY);
        // A close after the window is the run's teardown, which closes whatever is open.
        if closed - opened < MIN_CHECKED_MS && closed <= run.to {
            faults.push(format!(
                "{name} was closed {} ms after it opened, too soon to check",
                num(closed - opened)
            ));
            continue;
        }
        if closed.min(run.to) - opened.max(run.from) < MIN_CHECKED_MS {
            continue;
        }
        watched += 1;
        let checked: Vec<&&Seen<'_>> =
            checkable
                .iter()
                .find(|(n, _)| *n == name)
                .map_or_else(Vec::new, |(_, list)| {
                    list.iter()
                        .filter(|a| a.t >= opened && a.t <= closed)
                        .collect()
                });
        match (checked.first(), checked.last()) {
            (Some(first), Some(last)) if checked.len() > 1 => {
                if newest(&last.runs) <= newest(&first.runs) {
                    faults.push(format!(
                        "{name}'s markers stopped at {}",
                        num(newest(&last.runs))
                    ));
                }
            }
            _ => faults.push(format!(
                "{name} was checked {} times, not twice",
                checked.len()
            )),
        }
    }
    watched
}

fn seams(run: &Run<'_>) -> Criterion {
    let mut faults = Vec::new();
    let mut measured = 0;
    let mut tries = 0;
    for event in &run.events {
        match event {
            Event::Seam { t, name, equal } => {
                if !equal {
                    faults.push(format!("{name} at {} differs", num(*t)));
                }
                if run.in_window(*t) {
                    measured += 1;
                    tries += 1;
                }
            }
            Event::Unpaused { t, .. } if run.in_window(*t) => tries += 1,
            _ => {}
        }
    }
    let hours = if run.has_window() {
        (run.to - run.from) / HOUR
    } else {
        0.0
    };
    let rate_per_hour = if hours == 0.0 {
        0.0
    } else {
        (count(measured) / hours).round()
    };
    let rate = format!(
        "{measured} seams in {} measured hours, {} an hour, of {tries} tries",
        fixed(hours, 2),
        num(rate_per_hour)
    );
    if faults.is_empty() && (hours == 0.0 || count(measured) / hours < run.options.seams_per_hour) {
        return unmeasured("seams", &rate);
    }
    result(
        "seams",
        &faults,
        &format!("{rate}; each equal cell by cell"),
    )
}

/// The spans the daemon was down, from its `daemon` events.
fn down_spans(run: &Run<'_>) -> Vec<Point> {
    let mut spans = Vec::new();
    let mut down_at = None;
    for event in &run.events {
        if let Event::Daemon { t, up, .. } = event {
            match (up, down_at) {
                (false, None) => down_at = Some(*t),
                (true, Some(from)) => {
                    spans.push((from, *t));
                    down_at = None;
                }
                _ => {}
            }
        }
    }
    if let Some(from) = down_at {
        spans.push((from, f64::INFINITY));
    }
    spans
}

fn worst(list: &[(f64, &str, Option<f64>)]) -> String {
    if list.is_empty() {
        "none".to_owned()
    } else {
        format!(
            "{} ms",
            num(largest(list.iter().map(|p| p.2.unwrap_or(f64::INFINITY))))
        )
    }
}

/// Every probe answered in time. With a daemon restarted as churn, some must have been taken while
/// it was down, since a holder must answer without it; with one daemon life there is no such time.
fn probes(run: &Run<'_>) -> Criterion {
    let all: Vec<(f64, &str, Option<f64>)> = run
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Probe { t, name, ms } => Some((*t, name.as_str(), *ms)),
            _ => None,
        })
        .collect();
    if all.is_empty() {
        return result("probes", &["no probe was recorded".to_owned()], "");
    }
    let faults: Vec<String> = all
        .iter()
        .filter(|p| p.2.is_none_or(|ms| ms > run.options.probe_ms))
        .map(|(t, name, ms)| {
            let what = ms.map_or_else(|| "no reply".to_owned(), |ms| format!("{} ms", num(ms)));
            format!("{name} at {}: {what}", num(*t))
        })
        .collect();
    if run.options.daemon == Lives::One {
        let measured = format!("{} probes, worst {}", all.len(), worst(&all));
        return result("probes", &faults, &measured);
    }
    let spans = down_spans(run);
    let down: Vec<(f64, &str, Option<f64>)> = all
        .iter()
        .filter(|p| spans.iter().any(|(from, to)| p.0 >= *from && p.0 <= *to))
        .copied()
        .collect();
    if faults.is_empty() && down.is_empty() {
        return unmeasured("probes", "no probe was taken while the daemon was down");
    }
    let measured = format!(
        "{} probes, worst {}; {} while the daemon was down, worst {}",
        all.len(),
        worst(&all),
        down.len(),
        worst(&down)
    );
    result("probes", &faults, &measured)
}

/// Why `points`, in hours, can't carry a slope over the window: too few of them, or spanning too
/// little of it. None when they can.
fn thin(points: &[Point], window: f64) -> Option<String> {
    if points.len() < MIN_SLOPE_POINTS {
        return Some(format!("{} points", points.len()));
    }
    let first = points.first().map_or(0.0, |p| p.0);
    let last = points.last().map_or(0.0, |p| p.0);
    let span = (last - first) * HOUR;
    (span < SLOPE_COVERAGE * window).then(|| {
        format!(
            "points over {} h of {}",
            fixed(span / HOUR, 2),
            fixed(window / HOUR, 2)
        )
    })
}

/// The slope of RSS `readings`, each a time and bytes, in MiB an hour, over a span `window` long,
/// and why they can't carry one, where they can't.
fn rss_slope(readings: &[Point], run: &Run<'_>, window: f64) -> (f64, Option<String>) {
    let pool_ms = run.options.slope_window_ms / POOLS_PER_SLOPE_WINDOW;
    let points: Vec<Point> = pooled(readings, pool_ms)
        .into_iter()
        .map(|(t, rss)| (t / HOUR, rss / MIB))
        .collect();
    (theil_sen(&points), thin(&points, window))
}

fn holder_slopes(run: &Run<'_>) -> Criterion {
    if !run.slope_fits() {
        return unmeasured(
            "holder-memory",
            "the measured window is shorter than a slope needs",
        );
    }
    let samples: Vec<&&Sample> = run.samples.iter().filter(|s| run.in_window(s.t)).collect();
    let last = samples.last();
    let kept: Vec<&HolderSample> = samples
        .first()
        .map(|s| s.holders.iter())
        .into_iter()
        .flatten()
        .filter(|h| {
            last.is_some_and(|l| {
                l.holders
                    .iter()
                    .any(|o| o.name == h.name && same(o.pid, h.pid))
            })
        })
        .collect();
    let mut faults = Vec::new();
    if kept.is_empty() {
        faults.push("no holder was read at both ends of the window".to_owned());
    }
    for holder in &kept {
        let readings: Vec<Point> = samples
            .iter()
            .filter_map(|s| {
                s.holders
                    .iter()
                    .find(|h| h.name == holder.name && same(h.pid, holder.pid))
                    .and_then(|h| h.rss)
                    .map(|rss| (s.t, rss))
            })
            .collect();
        let (per_hour, why) = rss_slope(&readings, run, run.to - run.from);
        if let Some(why) = why {
            faults.push(format!(
                "{}'s holder had too few RSS readings: {why}",
                holder.name
            ));
        } else if at_least(per_hour, run.options.holder_slope) {
            faults.push(format!(
                "{}'s holder grew {} MiB/h",
                holder.name,
                fixed(per_hour, 2)
            ));
        }
    }
    let measured = format!(
        "{} holders, each under {} MiB/h",
        kept.len(),
        num(run.options.holder_slope)
    );
    result("holder-memory", &faults, &measured)
}

fn engine_budget(run: &Run<'_>) -> Criterion {
    let mut over: Vec<(&str, String)> = Vec::new();
    let mut readings = 0;
    for sample in &run.samples {
        for h in &sample.holders {
            readings += 1;
            if over.iter().any(|(name, _)| *name == h.name) {
                continue;
            }
            let budget = run
                .options
                .engine_budget
                .iter()
                .find(|(load, _)| *load == h.load)
                .map(|(_, bytes)| *bytes);
            match budget {
                None => over.push((
                    &h.name,
                    format!("{} runs {}, which has no budget", h.name, h.load),
                )),
                Some(budget)
                    if !matches!(
                        h.engine_bytes.partial_cmp(&budget),
                        Some(Ordering::Less | Ordering::Equal)
                    ) =>
                {
                    over.push((
                        &h.name,
                        format!(
                            "{}'s engine held {} bytes, over {}",
                            h.name,
                            num(h.engine_bytes),
                            num(budget)
                        ),
                    ));
                }
                Some(_) => {}
            }
        }
    }
    let faults: Vec<String> = if readings == 0 {
        vec!["no holder's engine was read".to_owned()]
    } else {
        over.into_iter().map(|(_, fault)| fault).collect()
    };
    let measured = format!("{readings} readings, every engine within its budget");
    result("engine-budget", &faults, &measured)
}

/// A settled count of a process's fds, less the daemon's pidfds where a sample counts them.
#[derive(Clone)]
struct Counted<'a> {
    t: f64,
    fds: f64,
    pidfds: Option<f64>,
    /// A daemon sample whose children came or went during every read.
    unsteady: bool,
    kinds: Option<&'a std::collections::BTreeMap<String, f64>>,
    peers_unknown: Option<&'a str>,
}

/// The kind `fdKinds` counts the daemon's pidfds under, which counts already names apart.
const PIDFD_KIND: &str = "pidfd";
/// The daemon's database, and its write-ahead log, as `fdKinds` names them.
const DB_KIND: &str = "<home>/data/bazhen.db";
const WAL_KIND: &str = "<home>/data/bazhen.db-wal";

/// The most database fds of closed connections a daemon sample may hold. Nothing in the daemon
/// bounds how many reads it runs at once, so this is the soak's load: at its busiest no life of two
/// 24 h runs held more than 3. More is either a busier moment than the soak has made, or a
/// database fd with no log beside it that isn't a closed connection's, and either is worth a look:
/// a sample over it fails.
const MOST_CLOSED_CONNECTIONS: f64 = 3.0;

/// The daemon's fds on its database that belong to connections already closed. `SQLite` won't close
/// a connection's database fd while another connection in the process holds a lock on the file,
/// since closing any fd drops every lock the process holds on it; it keeps the fd for the next
/// connection to open the file. A connection that has read holds its write-ahead log open as well,
/// which one closed doesn't: they are its database fds past its log's.
fn closed_connections(daemon: &DaemonSample) -> f64 {
    daemon.fd_kinds.as_ref().map_or(0.0, |kinds| {
        let db = kinds.get(DB_KIND).copied().unwrap_or(0.0);
        let wal = kinds.get(WAL_KIND).copied().unwrap_or(0.0);
        (db - wal).max(0.0)
    })
}

/// How `later`'s fds differ by kind from `baseline`'s, pidfds aside, where both have kinds.
fn kinds_delta(baseline: &Counted<'_>, later: &Counted<'_>) -> String {
    let (Some(was), Some(now)) = (baseline.kinds, later.kinds) else {
        return String::new();
    };
    let mut names: Vec<&String> = was.keys().chain(now.keys()).collect();
    // As JavaScript's `toSorted()` orders strings: by UTF-16 code unit.
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    names.dedup();
    let mut changes: Vec<String> = names
        .into_iter()
        .filter(|name| *name != PIDFD_KIND)
        .filter_map(|name| {
            let by = now.get(name).copied().unwrap_or(0.0) - was.get(name).copied().unwrap_or(0.0);
            if by == 0.0 {
                None
            } else {
                let sign = if by > 0.0 { "+" } else { "" };
                Some(format!("{sign}{} {name}", num(by)))
            }
        })
        .collect();
    if let Some(unknown) = later.peers_unknown.or(baseline.peers_unknown) {
        changes.push(format!("peers unknown: {unknown}"));
    }
    if changes.is_empty() {
        String::new()
    } else {
        format!(" ({})", changes.join(", "))
    }
}

/// The most of the daemon's samples that may have no steady read of its children.
const MAX_UNSTEADY_SHARE: f64 = 0.5;
const NOT_STEADY: &str = "no steady read of its children";

/// Each process's settled counts, by daemon life, both in the order first seen.
type Lifetimes<'a> = Vec<(String, Vec<(f64, Vec<Counted<'a>>)>)>;

fn tally<'a>(lives: &mut Lifetimes<'a>, process: &str, life: f64, counted: Counted<'a>) {
    let by_life = if let Some(found) = lives.iter_mut().position(|(p, _)| p == process) {
        lives.get_mut(found).map(|(_, by)| by)
    } else {
        lives.push((process.to_owned(), Vec::new()));
        lives.last_mut().map(|(_, by)| by)
    };
    let Some(by_life) = by_life else { return };
    if let Some((_, list)) = by_life.iter_mut().find(|(pid, _)| same(*pid, life)) {
        list.push(counted);
    } else {
        by_life.push((life, vec![counted]));
    }
}

/// Settled counts against their baselines. The machine's PTYs stay at the first settled sample's.
/// The daemon's fds, and each holder's, stay at each daemon life's baseline: its second settled
/// count, since a restart is a new daemon, which opens some of what it needs on first use, and a
/// holder's fds include its daemon's connections. The first settled count of a life, before that
/// first use, is its warm-up.
///
/// The daemon also holds a pidfd for each child it hasn't reaped. Where a sample counts them, the
/// daemon's other fds must stay at the baseline of its other fds; where its children held still
/// through a read, its pidfds must equal them, and each must be a holder the sample answered for.
/// At most half its samples may lack that read, so churn can't stop the check unseen. The daemon's
/// are counted without the database fds of its closed connections, and the most it had is
/// reported. A fault of the daemon's names the kinds of fd that differ from its baseline's, so a
/// leak names itself without a rerun. Across lives the baselines must not climb: a robust slope
/// over them, one point a life, above zero is a leak each restart adds to.
fn counts(run: &Run<'_>) -> Criterion {
    let settled: Vec<&&Sample> = run
        .samples
        .iter()
        .filter(|s| run.in_window(s.t) && s.settled)
        .collect();
    let (Some(base), true) = (settled.first(), settled.len() >= 2) else {
        return unmeasured(
            "counts",
            "fewer than two settled samples in the measured window",
        );
    };
    let mut tallied = Tallied::default();
    for sample in &settled {
        if !same(sample.ptys, base.ptys) {
            tallied.faults.push(format!(
                "{} PTYs at {}, not {}",
                num(sample.ptys),
                num(sample.t),
                num(base.ptys)
            ));
        }
        if let Some(daemon) = &sample.daemon {
            tallied.daemon(sample, daemon);
            for h in &sample.holders {
                if let Some(fds) = h.fds {
                    let counted = Counted {
                        t: sample.t,
                        fds,
                        pidfds: None,
                        unsteady: false,
                        kinds: None,
                        peers_unknown: None,
                    };
                    tally(
                        &mut tallied.lives,
                        &format!("{}'s holder", h.name),
                        daemon.pid,
                        counted,
                    );
                }
            }
        }
    }
    let Tallied {
        lives,
        mut faults,
        with_pidfds,
        unsteady,
        most_closed,
    } = tallied;
    if count(unsteady) > count(with_pidfds) * MAX_UNSTEADY_SHARE {
        faults.push(format!(
            "the daemon had {NOT_STEADY} at {unsteady} of {with_pidfds} samples"
        ));
    }
    let compared = against_baselines(&lives, &mut faults);
    if faults.is_empty() && compared == 0 {
        return unmeasured(
            "counts",
            "no daemon life had a settled count past its baseline",
        );
    }
    let measured = format!(
        "{compared} settled counts, each at its life's baseline; the daemon's database fds of \
         closed connections at most {}, of {}",
        num(most_closed),
        num(MOST_CLOSED_CONNECTIONS)
    );
    result("counts", &faults, &measured)
}

/// The settled samples' counts, by process and daemon life, and what was wrong with them as read.
#[derive(Default)]
struct Tallied<'a> {
    lives: Lifetimes<'a>,
    faults: Vec<String>,
    with_pidfds: usize,
    unsteady: usize,
    most_closed: f64,
}

impl<'a> Tallied<'a> {
    fn daemon(&mut self, sample: &Sample, daemon: &'a DaemonSample) {
        let closed = closed_connections(daemon);
        self.most_closed = self.most_closed.max(closed);
        if closed > MOST_CLOSED_CONNECTIONS {
            self.faults.push(format!(
                "the daemon held {} database fds past its log's at {}, not {} at most",
                num(closed),
                num(sample.t),
                num(MOST_CLOSED_CONNECTIONS)
            ));
        }
        let fds = daemon.fds - closed;
        let counted = |fds: f64, pidfds: Option<f64>, unsteady: bool| Counted {
            t: sample.t,
            fds,
            pidfds,
            unsteady,
            kinds: daemon.fd_kinds.as_ref(),
            peers_unknown: daemon
                .fd_kinds
                .as_ref()
                .and(daemon.peers_unknown.as_deref()),
        };
        let counted = match (daemon.pidfds, &daemon.children) {
            (None, _) => counted(fds, None, false),
            (Some(pidfds), None) => {
                self.with_pidfds += 1;
                self.unsteady += 1;
                counted(fds - pidfds, Some(pidfds), true)
            }
            (Some(pidfds), Some(kids)) => {
                self.with_pidfds += 1;
                self.children(sample, pidfds, kids);
                counted(fds - pidfds, Some(pidfds), false)
            }
        };
        tally(&mut self.lives, "the daemon", daemon.pid, counted);
    }

    /// The daemon's pidfds against its children read with them, each a holder the sample answered
    /// for.
    fn children(&mut self, sample: &Sample, pidfds: f64, kids: &[f64]) {
        if !same(pidfds, count(kids.len())) {
            let named = if kids.len() == 1 { "child" } else { "children" };
            self.faults.push(format!(
                "the daemon held {} pidfds at {}, for {} {named}",
                num(pidfds),
                num(sample.t),
                kids.len()
            ));
        }
        for kid in kids {
            if !sample.holders.iter().any(|h| same(h.pid, *kid)) {
                self.faults.push(format!(
                    "the daemon's child {} at {} is no holder the sample answered for",
                    num(*kid),
                    num(sample.t)
                ));
            }
        }
    }
}

/// Each process's later counts against its life's baseline, and its baselines across lives; how
/// many counts were compared.
fn against_baselines(lives: &Lifetimes<'_>, faults: &mut Vec<String>) -> usize {
    let mut compared = 0;
    for (process, by_life) in lives {
        let mut baselines: Vec<Point> = Vec::new();
        for (_, list) in by_life {
            let (Some(_warm_up), Some(baseline)) = (list.first(), list.get(1)) else {
                continue;
            };
            baselines.push((count(baselines.len()), baseline.fds));
            for later in list.iter().skip(2) {
                compared += 1;
                if !same(later.fds, baseline.fds) {
                    let besides = later
                        .pidfds
                        .map_or_else(String::new, |p| format!(" besides its {} pidfds", num(p)));
                    let which = if later.unsteady {
                        format!(" ({NOT_STEADY})")
                    } else {
                        String::new()
                    };
                    let was = if baseline.unsteady {
                        format!(" (its baseline: {NOT_STEADY})")
                    } else {
                        String::new()
                    };
                    faults.push(format!(
                        "{process} held {} fds{besides} at {}{which}, not {}{was}{}",
                        num(later.fds),
                        num(later.t),
                        num(baseline.fds),
                        kinds_delta(baseline, later)
                    ));
                }
            }
        }
        let per_life = theil_sen(&baselines);
        if baselines.len() >= MIN_LIVES && per_life > 0.0 {
            faults.push(format!(
                "{process}'s fds grew {} a daemon life",
                fixed(per_life, 2)
            ));
        }
    }
    compared
}

fn daemon_memory(run: &Run<'_>) -> Criterion {
    let mut criterion = match run.options.daemon {
        Lives::One => daemon_in_one_life(run),
        Lives::Many { age_ms } => daemon_across_lives(run, age_ms),
    };
    if let Some(blocks) = large_blocks(run) {
        if criterion.detail.is_empty() {
            criterion.detail = blocks;
        } else {
            let _ = write!(criterion.detail, "; {blocks}");
        }
    }
    criterion
}

/// The most large blocks the verdict names; the rest it counts.
const BLOCKS_NAMED: usize = 5;

/// The largest blocks the daemon was seen to hold, each with what to read of its first bytes: what
/// to look at when its memory steps up, which a slope alone can't say.
fn large_blocks(run: &Run<'_>) -> Option<String> {
    let mut blocks: Vec<(f64, String)> = run
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Mapping {
                pid,
                start,
                bytes,
                age_ms,
                head,
                why,
                ..
            } => {
                let head = match (head, why) {
                    (Some(head), _) => format!("head in {head}"),
                    (None, Some(why)) => format!("no head: {why}"),
                    (None, None) => "no head".to_owned(),
                };
                Some((
                    *bytes,
                    format!(
                        "a {} MiB block at {start} in pid {}, {} h into its life, {head}",
                        mib(*bytes),
                        num(*pid),
                        fixed(age_ms / HOUR, 2)
                    ),
                ))
            }
            _ => None,
        })
        .collect();
    if blocks.is_empty() {
        return None;
    }
    blocks.sort_by(|a, b| b.0.total_cmp(&a.0));
    let more = blocks.len().saturating_sub(BLOCKS_NAMED);
    let mut named: Vec<String> = blocks
        .into_iter()
        .take(BLOCKS_NAMED)
        .map(|(_, block)| block)
        .collect();
    if more > 0 {
        named.push(format!("{more} more"));
    }
    Some(format!("held {}", named.join("; ")))
}

/// The daemon's RSS read once in each life that began in the window, at the same age, so lives
/// compare like with like: a life already running when the window opened was started at no age the
/// window saw, and one read well past the age has grown for longer.
fn daemon_across_lives(run: &Run<'_>, age_ms: f64) -> Criterion {
    if !run.slope_fits() {
        return unmeasured(
            "daemon-memory",
            "the measured window is shorter than a slope needs",
        );
    }
    let mut at_age: Vec<(f64, Point)> = Vec::new();
    for s in run.samples.iter().filter(|s| run.in_window(s.t)) {
        let Some(d) = &s.daemon else { continue };
        let readable = s.t - d.age_ms >= run.from
            && d.age_ms >= age_ms
            && d.age_ms <= age_ms + run.options.sample_every_ms;
        if readable && !at_age.iter().any(|(pid, _)| same(*pid, d.pid)) {
            at_age.push((d.pid, (s.t / HOUR, d.rss / MIB)));
        }
    }
    let points: Vec<Point> = at_age.into_iter().map(|(_, p)| p).collect();
    if let Some(why) = thin(&points, run.to - run.from) {
        return result(
            "daemon-memory",
            &[format!("too few daemon lives read at their age: {why}")],
            "",
        );
    }
    let per_hour = theil_sen(&points);
    let faults = if at_least(per_hour, run.options.daemon_slope) {
        vec![format!(
            "the daemon grew {} MiB/h across lives",
            fixed(per_hour, 2)
        )]
    } else {
        vec![]
    };
    let measured = format!("{} lives, {} MiB/h", points.len(), fixed(per_hour, 2));
    result("daemon-memory", &faults, &measured)
}

fn mib(bytes: f64) -> String {
    fixed(bytes / MIB, 1)
}

/// The one daemon's RSS over the whole window, fitted as a holder's is. The run is premised on that
/// daemon living throughout, so its going down at any time, a sample it didn't answer in the
/// window, or a second pid there, is a fault, and the driver ends a run whose daemon died.
fn daemon_in_one_life(run: &Run<'_>) -> Criterion {
    let mut faults: Vec<String> = run
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Daemon { t, up: false, why } => Some(format!(
                "the daemon went down at {}{}",
                iso(*t),
                why.as_ref()
                    .map_or_else(String::new, |why| format!(": {why}"))
            )),
            _ => None,
        })
        .collect();
    if faults.is_empty() && !run.slope_fits() {
        return unmeasured(
            "daemon-memory",
            "the measured window is shorter than a slope needs",
        );
    }
    let samples: Vec<&&Sample> = run.samples.iter().filter(|s| run.in_window(s.t)).collect();
    let unanswered: Vec<&&&Sample> = samples.iter().filter(|s| s.daemon.is_none()).collect();
    if let Some(first) = unanswered.first() {
        faults.push(format!(
            "the daemon went unread in {} of the window's {} samples, first at {}",
            unanswered.len(),
            samples.len(),
            iso(first.t)
        ));
    }
    let readings: Vec<Point> = samples
        .iter()
        .filter_map(|s| s.daemon.as_ref().map(|d| (s.t, d.rss)))
        .collect();
    faults.extend(processes(&samples));
    if !run.slope_fits() {
        return result("daemon-memory", &faults, "");
    }
    let (per_hour, why) = rss_slope(&readings, run, run.to - run.from);
    if let Some(why) = why {
        faults.push(format!("too few daemon RSS readings: {why}"));
        return result("daemon-memory", &faults, "");
    }
    if at_least(per_hour, run.options.daemon_slope) {
        faults.push(format!(
            "the daemon grew {} MiB/h in its one life",
            fixed(per_hour, 2)
        ));
    }
    let mut slopes = format!("{} MiB/h", fixed(per_hour, 2));
    if run.to - run.from > TAIL_MS {
        let tail_per_hour = tail_slope(run, &readings, &mut faults);
        let _ = write!(
            slopes,
            ", {} over the last {} h",
            fixed(tail_per_hour, 2),
            num(TAIL_MS / HOUR)
        );
    }
    let rss: Vec<f64> = readings.iter().map(|(_, bytes)| *bytes).collect();
    let measured = format!(
        "one life, {slopes}; RSS {} MiB at the window's start, {} at its end, {} at most",
        mib(rss.first().copied().unwrap_or(0.0)),
        mib(rss.last().copied().unwrap_or(0.0)),
        mib(largest(rss.iter().copied()))
    );
    if faults.is_empty() {
        result("daemon-memory", &[], &measured)
    } else {
        faults.push(measured);
        // The baseline the run is for, reported beside whatever else failed.
        Criterion {
            name: "daemon-memory".to_owned(),
            status: Status::Fail,
            detail: faults.join("; "),
        }
    }
}

/// The one daemon as more than one process, where the window's samples read it as more.
fn processes(samples: &[&&Sample]) -> Option<String> {
    let mut pids: Vec<f64> = Vec::new();
    for d in samples.iter().filter_map(|s| s.daemon.as_ref()) {
        if !pids.iter().any(|p| same(*p, d.pid)) {
            pids.push(d.pid);
        }
    }
    let list: Vec<String> = pids.iter().map(|p| num(*p)).collect();
    (pids.len() > 1).then(|| {
        format!(
            "the daemon ran as {} processes: {}",
            pids.len(),
            list.join(", ")
        )
    })
}

/// The slope of the daemon's RSS over the window's last hours, judged on its own.
fn tail_slope(run: &Run<'_>, readings: &[Point], faults: &mut Vec<String>) -> f64 {
    let tail_from = run.to - TAIL_MS;
    let tail: Vec<Point> = readings
        .iter()
        .filter(|(t, _)| *t >= tail_from)
        .copied()
        .collect();
    let (per_hour, thin) = rss_slope(&tail, run, TAIL_MS);
    let hours = num(TAIL_MS / HOUR);
    if let Some(why) = thin {
        faults.push(format!(
            "too few daemon RSS readings in the last {hours} h: {why}"
        ));
    } else if at_least(per_hour, run.options.daemon_slope) {
        faults.push(format!(
            "the daemon grew {} MiB/h over the last {hours} h",
            fixed(per_hour, 2)
        ));
    }
    per_hour
}

fn p99_of(echoes: &[(f64, Option<f64>)]) -> f64 {
    let ms: Vec<f64> = echoes
        .iter()
        .map(|(_, ms)| ms.unwrap_or(f64::INFINITY))
        .collect();
    percentile(&ms, 99.0)
}

fn echo(run: &Run<'_>) -> Criterion {
    let mut lost = 0;
    let mut flooded: Vec<(f64, Option<f64>)> = Vec::new();
    for event in &run.events {
        if let Event::Echo { t, ms, flooding } = event {
            if ms.is_none() {
                lost += 1;
            }
            if run.in_window(*t) && *flooding {
                flooded.push((*t, *ms));
            }
        }
    }
    let p99 = if flooded.is_empty() {
        0.0
    } else {
        p99_of(&flooded)
    };
    let mut faults = Vec::new();
    if lost > 0 {
        faults.push(format!("{lost} keystrokes never echoed"));
    }
    if !flooded.is_empty() && at_least(p99, run.options.echo_p99_ms) {
        faults.push(format!("echo p99 {} ms during floods", num(p99)));
    }
    if faults.is_empty() && flooded.is_empty() {
        return unmeasured("echo", "no keystroke was timed during a flood");
    }
    let measured = format!(
        "{} keystrokes during floods, p99 {} ms",
        flooded.len(),
        num(p99)
    );
    let hours = if run.has_window() {
        ((run.to - run.from) / HOUR).floor()
    } else {
        0.0
    };
    if matches!(run.options.daemon, Lives::Many { .. }) || hours == 0.0 {
        return result("echo", &faults, &measured);
    }
    let by_hour = group_by(flooded, |(t, _)| bits(((t - run.from) / HOUR).floor()));
    let mut worst_hour: f64 = 0.0;
    let mut hour = 0.0;
    while hour < hours {
        let echoes = by_hour
            .iter()
            .find(|(key, _)| *key == bits(hour))
            .map_or(&[][..], |(_, list)| list.as_slice());
        let ordinal = num(hour + 1.0);
        if echoes.is_empty() {
            faults.push(format!(
                "no keystroke was timed during a flood in hour {ordinal}"
            ));
        } else {
            let hourly = p99_of(echoes);
            worst_hour = worst_hour.max(hourly);
            if at_least(hourly, run.options.echo_p99_ms) {
                faults.push(format!(
                    "echo p99 {} ms during floods in hour {ordinal}",
                    num(hourly)
                ));
            }
        }
        hour += 1.0;
    }
    let measured = format!("{measured}; worst hour's p99 {} ms", num(worst_hour));
    result("echo", &faults, &measured)
}

/// The churn itself: every step the driver took went through, and the window holds as many of each
/// required step as its cadence fits. A soak whose churn stopped judges a quiet machine.
fn churn(run: &Run<'_>) -> Criterion {
    let steps: Vec<(f64, &str, bool, Option<&str>)> = run
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Step { t, step, ok, why } => Some((*t, step.as_str(), *ok, why.as_deref())),
            _ => None,
        })
        .collect();
    let mut faults: Vec<String> = steps
        .iter()
        .filter(|s| !s.2)
        .map(|(t, step, _, why)| {
            let why = why.map_or_else(String::new, |why| format!(": {why}"));
            format!("{step} failed at {}{why}", num(*t))
        })
        .collect();
    if !run.has_window() {
        return if faults.is_empty() {
            unmeasured("churn", "the run recorded no measured window")
        } else {
            result("churn", &faults, "")
        };
    }
    let done: Vec<&(f64, &str, bool, Option<&str>)> =
        steps.iter().filter(|s| run.in_window(s.0) && s.2).collect();
    for (step, every_ms) in &run.options.churn_every_ms {
        let expected = ((run.to - run.from) / every_ms).floor() - 1.0;
        let took = done.iter().filter(|s| s.1 == step).count();
        if count(took) < expected {
            faults.push(format!(
                "{took} {step} steps in the window, not {}",
                num(expected)
            ));
        }
    }
    let measured = format!("{} churn steps in the window, none failed", done.len());
    result("churn", &faults, &measured)
}

fn engine(run: &Run<'_>) -> Criterion {
    let read = run.samples.iter().any(|s| !s.holders.is_empty());
    let mut faults = Vec::new();
    if !read {
        faults.push("no holder's stats were read".to_owned());
    }
    for event in &run.events {
        if let Event::Panic { name, line, .. } = event {
            faults.push(format!("{name}'s holder logged: {line}"));
        }
    }
    let mut reset = Faults::default();
    for sample in &run.samples {
        for h in sample.holders.iter().filter(|h| h.engine_resets > 0.0) {
            reset.add(format!("{}'s engine was reset", h.name));
        }
    }
    faults.extend(reset.list);
    result("engine", &faults, "no panic logged, no engine reset")
}

/// The verdict on `events` under `options`.
pub fn judge(events: &[Event], options: &Options) -> Verdict {
    let mut ordered: Vec<&Event> = events.iter().collect();
    ordered.sort_by(|a, b| ascending(a.t(), b.t()));
    let mut opens = Vec::new();
    let mut samples = Vec::new();
    let mut closes = HashMap::new();
    let mut from = None;
    let mut to = None;
    for event in &ordered {
        match event {
            Event::Open { t, name, load } => opens.push(Open { t: *t, name, load }),
            Event::Sample(sample) => samples.push(sample.as_ref()),
            Event::Close { t, name } => {
                closes.insert(name.as_str(), *t);
            }
            Event::Window { t, phase } => match phase {
                Phase::Measure => {
                    from.get_or_insert(*t);
                }
                Phase::End => {
                    to.get_or_insert(*t);
                }
            },
            _ => {}
        }
    }
    let end = ordered.last().map_or(0.0, |e| e.t());
    let run = Run {
        events: ordered,
        opens,
        samples,
        closes,
        from: from.unwrap_or(f64::INFINITY),
        to: to.unwrap_or(f64::INFINITY),
        end,
        options,
    };
    let criteria = vec![
        duration(&run),
        holder_deaths(&run),
        children(&run),
        terminal_states(&run),
        output_loss(&run),
        seams(&run),
        probes(&run),
        holder_slopes(&run),
        engine_budget(&run),
        counts(&run),
        daemon_memory(&run),
        echo(&run),
        churn(&run),
        engine(&run),
    ];
    let pass = criteria.iter().all(|c| {
        c.status == Status::Pass || (c.status == Status::Unmeasured && !options.require_all)
    });
    Verdict { pass, criteria }
}

/// The verdict as lines a person reads, failures first.
pub fn report(verdict: &Verdict) -> String {
    let mut criteria: Vec<&Criterion> = verdict.criteria.iter().collect();
    criteria.sort_by_key(|c| c.status.rank());
    let mut lines: Vec<String> = criteria
        .iter()
        .map(|c| format!("{:<10} {:<16} {}", c.status.shout(), c.name, c.detail))
        .collect();
    lines.push(
        if verdict.pass {
            "soak passed"
        } else {
            "soak failed"
        }
        .to_owned(),
    );
    lines.join("\n")
}
