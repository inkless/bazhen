//! The verdict on a client's timed runs, and the excuses a developer machine may take from it.

/// What the client may add over a bare `sh -c true` (foundation-design §5.6).
pub(crate) const BUDGET_MS: f64 = 10.0;
/// Pairs timed before any verdict, so a floor slowed in the first few can't pass a slow client.
pub(crate) const MIN_PAIRS: usize = 40;
/// Pairs a client over budget is timed for before it fails: one really over budget is over in
/// every pair, while a healthy one on a busy machine only needs one unhindered run of each side.
pub(crate) const MAX_PAIRS: usize = 200;
/// The typical pair's difference may be this many budgets before the client fails, whatever its
/// fastest run: a regression in most runs (a retry, a cold path) but not all must not pass. Loose,
/// so that load, which slows the floor beside the client, doesn't trip it.
const MEDIAN_BUDGETS: f64 = 3.0;
/// The whole measurement, priming included, stops by this: a machine too slow to settle the
/// verdict by then gets no verdict.
pub(crate) const MEASURE_SECS: u64 = 75;

/// Wall times, in milliseconds, of the floor and the client, timed alternately, a pair at a time.
#[derive(Debug, Default)]
pub(crate) struct Samples {
    pub(crate) floor: Vec<f64>,
    pub(crate) client: Vec<f64>,
}

/// One side's fastest, median and 90th percentile run, in ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spread {
    pub(crate) min: f64,
    pub(crate) median: f64,
    pub(crate) p90: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Verdict {
    pub(crate) pairs: usize,
    pub(crate) floor: Spread,
    pub(crate) client: Spread,
    pub(crate) overhead_ms: f64,
    /// The median of the pairs' differences.
    pub(crate) typical_overhead_ms: f64,
    pub(crate) within_budget: bool,
    /// Within budget after the minimum pairs, or timed to the maximum.
    pub(crate) conclusive: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Pairs {
    pub(crate) min: usize,
    pub(crate) max: usize,
}

pub(crate) const PAIRS: Pairs = Pairs {
    min: MIN_PAIRS,
    max: MAX_PAIRS,
};

/// The run at `numerator / denominator` of the way from fastest to slowest, rounded down, or NaN
/// for no runs.
fn quantile(xs: &[f64], numerator: usize, denominator: usize) -> f64 {
    let mut sorted = xs.to_vec();
    sorted.sort_by(f64::total_cmp);
    let Some(last) = sorted.len().checked_sub(1) else {
        return f64::NAN;
    };
    sorted
        .get(last * numerator / denominator)
        .copied()
        .unwrap_or(f64::NAN)
}

fn spread(xs: &[f64]) -> Spread {
    Spread {
        min: quantile(xs, 0, 1),
        median: quantile(xs, 1, 2),
        p90: quantile(xs, 9, 10),
    }
}

/// Judges the client by its fastest run over the floor's fastest. Load only ever adds wall time,
/// and a real regression (more work, a sleep, a retry, another round trip) is in every run, the
/// fastest included. The minima are per side: the fastest of the pairs' differences would take a
/// slowed floor beside a quick client run as the client's cost, and pass a slow client.
pub(crate) fn judge(samples: &Samples, pairs: Pairs) -> Verdict {
    let floor = spread(&samples.floor);
    let client = spread(&samples.client);
    let overhead_ms = client.min - floor.min;
    let differences: Vec<f64> = samples
        .client
        .iter()
        .zip(&samples.floor)
        .map(|(c, f)| c - f)
        .collect();
    let typical_overhead_ms = quantile(&differences, 1, 2);
    let timed = samples.floor.len().min(samples.client.len());
    let within_budget = overhead_ms < BUDGET_MS && typical_overhead_ms < MEDIAN_BUDGETS * BUDGET_MS;
    Verdict {
        pairs: timed,
        floor,
        client,
        overhead_ms,
        typical_overhead_ms,
        within_budget,
        conclusive: timed >= pairs.max || (timed >= pairs.min && within_budget),
    }
}

fn side(s: Spread) -> String {
    format!(
        "min {:.1}, median {:.1}, p90 {:.1} ms",
        s.min, s.median, s.p90
    )
}

pub(crate) fn report(v: &Verdict) -> String {
    format!(
        "floor {}; client {}; overhead {:.1} ms, fastest over fastest of {} pairs (budget {} ms); \
         median difference {:.1} ms (limit {} ms){}",
        side(v.floor),
        side(v.client),
        v.overhead_ms,
        v.pairs,
        BUDGET_MS,
        v.typical_overhead_ms,
        MEDIAN_BUDGETS * BUDGET_MS,
        if v.conclusive { "" } else { "; inconclusive" }
    )
}

/// The report of a verdict that fails the gate, for the failure to show what it judged.
pub(crate) fn failure(v: &Verdict) -> Option<String> {
    (!(v.within_budget && v.conclusive)).then(|| report(v))
}

/// Why a developer machine gets no verdict this run: one too slow to settle it in
/// `MEASURE_SECS`. CI, where `on_ci`, is never excused, so a real regression always fails there.
pub(crate) fn inconclusive(v: &Verdict, on_ci: bool) -> Option<String> {
    (!on_ci && !v.conclusive).then(|| format!("no verdict in {MEASURE_SECS} s: {}", report(v)))
}

/// Why this host can't time the client fairly right now: on a developer machine running more
/// work than it has cores, wall-clock times measure the load. CI is never excused.
pub(crate) fn overloaded(on_ci: bool, load: f64, cores: usize) -> Option<String> {
    let cores_f = f64::from(u32::try_from(cores).unwrap_or(u32::MAX));
    (!on_ci && load > cores_f).then(|| format!("load average {load:.1} exceeds {cores} cores"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` pairs: a floor of 3 ms and a client of 6 ms, each run slowed by what `load` adds to it.
    fn pairs(n: usize, load: impl Fn(usize) -> (f64, f64)) -> Samples {
        let mut samples = Samples::default();
        for i in 0..n {
            let (floor, client) = load(i);
            samples.floor.push(3.0 + floor);
            samples.client.push(6.0 + client);
        }
        samples
    }

    fn healthy(n: usize) -> Samples {
        pairs(n, |_| (0.0, 0.0))
    }

    fn slow(n: usize) -> Samples {
        pairs(n, |_| (0.0, 20.0))
    }

    #[test]
    fn passes_a_healthy_client_whose_runs_were_nearly_all_slowed_by_load() {
        let busy = pairs(40, |i| if i == 17 { (0.0, 0.0) } else { (2.0, 12.0) });
        let v = judge(&busy, PAIRS);
        assert_eq!(
            (v.overhead_ms, v.typical_overhead_ms, v.within_budget),
            (3.0, 13.0, true)
        );
    }

    #[test]
    fn fails_a_client_slow_in_most_runs_however_quick_its_fastest() {
        let mostly = pairs(40, |i| if i % 10 == 0 { (0.0, 0.0) } else { (0.0, 40.0) });
        let v = judge(&mostly, PAIRS);
        assert_eq!((v.overhead_ms, v.within_budget), (3.0, false));
    }

    #[test]
    fn fails_a_client_over_budget_in_every_run() {
        let v = judge(&slow(40), PAIRS);
        assert_eq!((v.overhead_ms, v.within_budget), (23.0, false));
    }

    #[test]
    fn fails_a_client_over_budget_even_beside_a_floor_run_that_load_slowed() {
        // Pair 0's difference is 26 - 25 = 1 ms; the client is never under 26 ms.
        let beside = pairs(40, |i| if i == 0 { (22.0, 20.0) } else { (0.0, 25.0) });
        assert!(!judge(&beside, PAIRS).within_budget);
    }

    #[test]
    fn reports_the_spread_of_each_side_beside_the_verdict() {
        let client = vec![10.0, 3.0, 8.0, 1.0, 6.0, 9.0, 2.0, 7.0, 5.0, 4.0];
        let floor = vec![1.0; client.len()];
        let v = judge(&Samples { floor, client }, PAIRS);
        let want = Spread {
            min: 1.0,
            median: 5.0,
            p90: 9.0,
        };
        assert_eq!((v.client, v.pairs), (want, 10));
    }

    #[test]
    fn takes_no_verdict_before_the_minimum_pairs_however_good_they_look() {
        assert!(!judge(&healthy(39), PAIRS).conclusive);
    }

    #[test]
    fn stops_at_the_minimum_for_a_client_within_budget() {
        assert!(judge(&healthy(40), PAIRS).conclusive);
    }

    #[test]
    fn keeps_timing_a_client_over_budget_until_the_maximum() {
        assert_eq!(
            [
                judge(&slow(40), PAIRS).conclusive,
                judge(&slow(200), PAIRS).conclusive
            ],
            [false, true]
        );
    }

    #[test]
    fn fails_a_client_the_deadline_cut_short_even_within_budget_so_far() {
        let said = failure(&judge(&healthy(5), PAIRS));
        assert!(
            said.as_deref()
                .is_some_and(|s| s.ends_with("; inconclusive")),
            "{said:?}"
        );
    }

    #[test]
    fn passes_a_client_within_budget_over_the_minimum_pairs() {
        assert_eq!(failure(&judge(&healthy(40), PAIRS)), None);
    }

    #[test]
    fn excuses_a_developer_machine_too_slow_to_settle_the_verdict_but_never_ci_or_a_settled_one() {
        let short = judge(&healthy(5), PAIRS);
        let said = inconclusive(&short, false);
        assert!(
            said.as_deref()
                .is_some_and(|s| s.starts_with("no verdict in 75 s: ")),
            "{said:?}"
        );
        assert_eq!(inconclusive(&short, true), None);
        assert_eq!(inconclusive(&judge(&slow(200), PAIRS), false), None);
    }

    #[test]
    fn excuses_a_developer_machine_running_more_work_than_it_has_cores_but_never_ci() {
        assert_eq!(
            [
                overloaded(false, 12.5, 8),
                overloaded(false, 7.9, 8),
                overloaded(true, 40.0, 2)
            ],
            [
                Some("load average 12.5 exceeds 8 cores".to_owned()),
                None,
                None
            ]
        );
    }

    #[test]
    fn a_report_names_both_sides_the_overhead_and_the_limits() {
        let v = judge(&healthy(40), PAIRS);
        assert_eq!(
            report(&v),
            "floor min 3.0, median 3.0, p90 3.0 ms; client min 6.0, median 6.0, p90 6.0 ms; \
             overhead 3.0 ms, fastest over fastest of 40 pairs (budget 10 ms); median difference \
             3.0 ms (limit 30 ms)"
        );
    }
}
