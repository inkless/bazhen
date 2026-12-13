//! What a run does, by the profile it runs: the load and the churn's cadence. The bars the judge
//! holds the run to are `crate::profile`'s, read from the same name and hours.

use std::path::PathBuf;
use std::time::Duration;

use crate::worker::Mode;

const SEC: Duration = Duration::from_secs(1);
const MIN: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// The worker modes, in the order their terminals are opened.
pub(crate) const MODES: [Mode; 4] = [Mode::Replay, Mode::Flood, Mode::Idle, Mode::Echo];

/// How often the daemon is killed and restarted, and how long it stays down each time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Restart {
    pub(crate) every: Duration,
    pub(crate) down: Duration,
}

/// What each worker is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WorkerRates {
    pub(crate) probe_every: Duration,
    pub(crate) lines_per_second: u64,
    pub(crate) flood_on: Duration,
    pub(crate) flood_off: Duration,
    pub(crate) marker_every: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Profile {
    pub(crate) name: &'static str,
    pub(crate) hours: f64,
    pub(crate) warmup: Duration,
    pub(crate) measure: Duration,
    /// None for a daemon that lives the whole run.
    pub(crate) restart: Option<Restart>,
    pub(crate) rotate_every: Duration,
    /// How long an attach reads the stream after its snapshot.
    pub(crate) attach_hold: Duration,
    pub(crate) idle_churn_every: Duration,
    pub(crate) agent_cycle_every: Duration,
    pub(crate) sample_every: Duration,
    pub(crate) settle_every: Duration,
    pub(crate) seam_every: Duration,
    pub(crate) echo_every: Duration,
    pub(crate) worker: WorkerRates,
}

impl Profile {
    /// How many terminals run each worker mode; one agent runs beside them.
    pub(crate) fn load(mode: Mode) -> usize {
        match mode {
            Mode::Replay => 15,
            Mode::Flood => 5,
            Mode::Idle => 3,
            Mode::Echo => 1,
        }
    }
}

/// The gate's profile, §12.4's rates over a warm-up hour and `hours` measured; the long-life one,
/// the gate's with the daemon never restarted; or the smoke run's, the same load with the churn
/// compressed, over minutes. None for a name that is none of them.
pub(crate) fn profile(name: &str, hours: f64) -> Option<Profile> {
    let measure = Duration::try_from_secs_f64(hours * 3600.0).ok()?;
    let gate = Profile {
        name: "gate",
        hours,
        warmup: HOUR,
        measure,
        restart: Some(Restart {
            every: 10 * MIN,
            down: 5 * SEC,
        }),
        rotate_every: 5 * SEC,
        attach_hold: 3 * SEC,
        idle_churn_every: MIN,
        agent_cycle_every: 5 * MIN,
        sample_every: 30 * SEC,
        settle_every: 150 * SEC,
        seam_every: 15 * SEC,
        echo_every: SEC,
        worker: WorkerRates {
            probe_every: 10 * SEC,
            lines_per_second: 50,
            flood_on: MIN,
            flood_off: 5 * MIN,
            marker_every: SEC,
        },
    };
    match name {
        "gate" => Some(gate),
        "long-life" => Some(Profile {
            name: "long-life",
            restart: None,
            ..gate
        }),
        "smoke" => Some(Profile {
            name: "smoke",
            warmup: 2 * MIN,
            restart: Some(Restart {
                every: 3 * MIN,
                down: 5 * SEC,
            }),
            idle_churn_every: 30 * SEC,
            agent_cycle_every: 2 * MIN,
            sample_every: 15 * SEC,
            settle_every: 45 * SEC,
            seam_every: 10 * SEC,
            worker: WorkerRates {
                flood_on: 20 * SEC,
                flood_off: MIN,
                ..gate.worker
            },
            ..gate
        }),
        _ => None,
    }
}

/// A fault the run injects, for the judge to catch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// Closes a replay's holder behind the daemon's back, halfway through the warm-up.
    CloseHolder,
    /// Has a replay's worker read its probe replies late.
    SlowProbe,
}

impl Fault {
    fn named(name: &str) -> Option<Self> {
        match name {
            "close-holder" => Some(Self::CloseHolder),
            "slow-probe" => Some(Self::SlowProbe),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::CloseHolder => "close-holder",
            Self::SlowProbe => "slow-probe",
        }
    }
}

/// A run, or a finished run's directory to judge again.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Asked {
    Run {
        profile: Box<Profile>,
        out: PathBuf,
        faults: Vec<Fault>,
        /// Where the daemon's large blocks have their first bytes copied, if anywhere: never the
        /// run's directory, which is collected and uploaded whole.
        heads: Option<PathBuf>,
    },
    Judge(PathBuf),
}

pub(crate) const USAGE: &str = "usage: bazhen-soak run [--profile gate|long-life|smoke] \
     [--hours n] [--out dir] [--fault close-holder|slow-probe]… [--mapping-heads dir]";

/// The command line's run, its directory named for `stamp` unless `--out` names one, and refused
/// with a heads directory inside it.
pub(crate) fn parse(args: &[String], stamp: &str) -> Result<Asked, String> {
    let mut name = "gate".to_owned();
    let mut hours = None;
    let mut out = None;
    let mut faults = Vec::new();
    let mut heads = None;
    let mut words = args.iter();
    while let Some(flag) = words.next() {
        let value = words
            .next()
            .ok_or_else(|| format!("{flag} takes a value; {USAGE}"));
        match flag.as_str() {
            "--profile" => name.clone_from(value?),
            "--hours" => hours = Some(value?.clone()),
            "--out" => out = Some(PathBuf::from(value?)),
            "--mapping-heads" => heads = Some(PathBuf::from(value?)),
            "--fault" => {
                let fault = value?;
                faults
                    .push(Fault::named(fault).ok_or_else(|| format!("no fault {fault}; {USAGE}"))?);
            }
            "--judge" => return Ok(Asked::Judge(PathBuf::from(value?))),
            _ => return Err(USAGE.to_owned()),
        }
    }
    let default = if name == "smoke" { "0.2" } else { "24" };
    let hours: f64 = hours
        .as_deref()
        .unwrap_or(default)
        .parse()
        .ok()
        .filter(|h: &f64| h.is_finite() && *h > 0.0)
        .ok_or("--hours takes a positive number")?;
    let profile = profile(&name, hours).ok_or_else(|| format!("no profile {name}; {USAGE}"))?;
    let out = out.unwrap_or_else(|| PathBuf::from(format!("soak-{name}-{stamp}")));
    let heads = heads
        .map(|heads| super::outside_the_run(&out, &heads))
        .transpose()?;
    Ok(Asked::Run {
        profile: Box::new(profile),
        out,
        faults,
        heads,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::options;

    fn ms(d: Duration) -> f64 {
        d.as_secs_f64() * 1000.0
    }

    #[test]
    fn runs_the_churn_at_the_cadence_the_judge_holds_it_to_and_seams_twice_as_often_as_it_needs() {
        for (name, hours) in [("gate", 24.0), ("long-life", 72.0), ("smoke", 0.2)] {
            let p = profile(name, hours).unwrap();
            let judged = options(name, hours).unwrap();
            let mut ran = vec![
                ("agent".to_owned(), ms(p.agent_cycle_every)),
                ("idle".to_owned(), ms(p.idle_churn_every)),
            ];
            ran.extend(p.restart.map(|r| ("restart".to_owned(), ms(r.every))));
            let mut wanted = judged.churn_every_ms.clone();
            ran.sort_by(|a, b| a.0.cmp(&b.0));
            wanted.sort_by(|a, b| a.0.cmp(&b.0));
            assert_eq!(ran, wanted, "{name}");
            assert!(
                3_600_000.0 / ms(p.seam_every) >= 2.0 * judged.seams_per_hour,
                "{name}"
            );
            assert_eq!(ms(p.measure), hours * 3_600_000.0, "{name}");
            // Four settled samples a daemon life: a warm-up, a baseline and two held to it.
            if let Some(restart) = p.restart {
                assert!(restart.every >= 4 * p.settle_every, "{name}");
            }
        }
        // Each idle shell is checked twice before it closes.
        let smoke = profile("smoke", 0.2).unwrap();
        assert!(smoke.idle_churn_every * 3 > 30 * SEC);
    }

    #[test]
    fn takes_a_profile_hours_a_directory_and_faults_or_a_directory_to_judge() {
        let parse = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
            parse(&args, "T")
        };
        let Ok(Asked::Run {
            profile,
            out,
            faults,
            heads,
        }) = parse(&[])
        else {
            panic!("no default run");
        };
        assert_eq!((profile.name, profile.hours), ("gate", 24.0));
        assert_eq!(out, PathBuf::from("soak-gate-T"));
        assert_eq!(faults, []);
        assert_eq!(heads, None, "heads copied unasked");
        let Ok(Asked::Run {
            profile,
            out,
            faults,
            heads,
        }) = parse(&[
            "--profile",
            "smoke",
            "--mapping-heads",
            "h",
            "--out",
            "d",
            "--fault",
            "slow-probe",
            "--fault",
            "close-holder",
        ])
        else {
            panic!("no smoke run");
        };
        assert_eq!((profile.name, profile.hours), ("smoke", 0.2));
        assert_eq!(out, PathBuf::from("d"));
        assert_eq!(faults, [Fault::SlowProbe, Fault::CloseHolder]);
        assert_eq!(heads, std::path::absolute("h").ok());
        assert_eq!(parse(&["--judge", "d"]), Ok(Asked::Judge("d".into())));
        for refused in [
            &["--profile", "nightly"][..],
            &["--fault", "crash"],
            &["--hours", "0"],
            &["--hours", "x"],
            &["--hours"],
            &["--out", "d", "--mapping-heads", "d/h"],
            &["stray"],
        ] {
            assert!(parse(refused).is_err(), "{refused:?}");
        }
    }
}
