//! The bars a run is judged against, by the profile it ran: the gate's (design §12.4's rates
//! over a warm-up hour and the hours measured), the long-life one (the gate's with the daemon never
//! restarted), or the smoke run's (the same load with the churn compressed, over minutes).

use crate::js;

pub(crate) const SEC: f64 = 1_000.0;
pub(crate) const MIN: f64 = 60.0 * SEC;
pub(crate) const HOUR: f64 = 60.0 * MIN;
pub(crate) const MIB: f64 = 1_048_576.0;

/// How many daemon processes a run has, which decides how its memory is read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lives {
    /// Killed and restarted as churn: each life's RSS is read at `age_ms`, so lives compare.
    Many { age_ms: f64 },
    /// One process throughout: its RSS is fitted over the window, and going down is a fault.
    One,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// The shortest measured window that counts: the gate's whole duration.
    pub min_measured_ms: f64,
    /// A probe answered after this many milliseconds fails.
    pub probe_ms: f64,
    /// How often each worker probes: a worker silent for several of these has stopped.
    pub probe_every_ms: f64,
    /// How often the driver samples, which bounds how far past its age a daemon is read.
    pub sample_every_ms: f64,
    /// Echo's p99 during floods fails at this many milliseconds or more: over the window, and with
    /// one daemon life, in each of its whole hours too.
    pub echo_p99_ms: f64,
    /// A holder's RSS slope fails at this many MiB an hour or more.
    pub holder_slope: f64,
    /// The daemon's RSS slope, across lives or within its one, fails at this many MiB an hour or
    /// more.
    pub daemon_slope: f64,
    pub daemon: Lives,
    /// The shortest window a slope is judged over: over minutes, noise is all a slope shows.
    pub slope_window_ms: f64,
    /// How long a terminal may go without running before it counts as stuck.
    pub starting_ms: f64,
    /// Each load's engine budget in bytes.
    pub engine_budget: Vec<(String, f64)>,
    pub seams_per_hour: f64,
    /// How often the driver takes each churn step that must happen, in the order they're judged.
    pub churn_every_ms: Vec<(String, f64)>,
    /// Whether `unmeasured` fails the run, as it does for the gate.
    pub require_all: bool,
}

/// The profiles a run can be made with.
pub const PROFILES: [&str; 3] = ["gate", "long-life", "smoke"];

/// The smoke run's echo bar. The gate's 25 ms is for a host that runs the soak and nothing else;
/// the smoke run shares a test container's CPUs, so it judges echo only against a bar a broken or
/// stalled echo path misses.
const SMOKE_ECHO_P99_MS: f64 = 250.0;

fn table(rows: &[(&str, f64)]) -> Vec<(String, f64)> {
    rows.iter()
        .map(|(key, value)| ((*key).to_owned(), *value))
        .collect()
}

/// The gate's bars (design §12.4; the engine budgets D1 set).
fn gate() -> Options {
    Options {
        min_measured_ms: 24.0 * HOUR,
        probe_ms: 50.0,
        probe_every_ms: 10_000.0,
        sample_every_ms: 30_000.0,
        echo_p99_ms: 25.0,
        holder_slope: 0.5,
        daemon_slope: 1.0,
        daemon: Lives::Many { age_ms: 9.0 * MIN },
        slope_window_ms: HOUR,
        starting_ms: 2.0 * MIN,
        engine_budget: table(&[
            ("replay", 8.0 * MIB),
            ("agent", 8.0 * MIB),
            ("idle", 8.0 * MIB),
            ("echo", 8.0 * MIB),
            ("flood", 15.0 * MIB),
        ]),
        seams_per_hour: 100.0,
        churn_every_ms: table(&[("restart", 10.0 * MIN), ("agent", 5.0 * MIN), ("idle", MIN)]),
        require_all: true,
    }
}

/// The bars for a run of profile `name` that measured `hours`, or none for a profile there is no
/// such.
pub fn options(name: &str, hours: f64) -> Option<Options> {
    let min_measured_ms = js::round(hours * HOUR);
    match name {
        "gate" => Some(Options {
            min_measured_ms,
            ..gate()
        }),
        "long-life" => Some(Options {
            min_measured_ms,
            daemon: Lives::One,
            churn_every_ms: table(&[("agent", 5.0 * MIN), ("idle", MIN)]),
            ..gate()
        }),
        "smoke" => Some(Options {
            min_measured_ms,
            sample_every_ms: 15.0 * SEC,
            echo_p99_ms: SMOKE_ECHO_P99_MS,
            churn_every_ms: table(&[
                ("restart", 3.0 * MIN),
                ("agent", 2.0 * MIN),
                ("idle", 30.0 * SEC),
            ]),
            require_all: false,
            ..gate()
        }),
        _ => None,
    }
}
