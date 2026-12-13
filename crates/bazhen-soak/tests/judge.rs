//! The judge against a run that meets every bar, and that run broken one promise at a time: each
//! break fails its own criterion and no other.

use bazhen_soak::event::{Event, HolderSample, Sample};
use bazhen_soak::judge::{Status, Verdict, judge, report};
use bazhen_soak::profile::{Options, options};
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const MIB: f64 = 1_048_576.0;
const SEC: f64 = 1_000.0;
const MIN: f64 = 60.0 * SEC;
const HOUR: f64 = 60.0 * MIN;
const MEASURE: f64 = 10.0 * MIN;
const END: f64 = 130.0 * MIN;
const LIFE: f64 = 10.0 * MIN;
const WORKERS: [&str; 4] = ["r1", "f1", "i1", "e1"];
/// Each terminal's name, load, holder pid, RSS in MiB, fds and engine bytes in MiB.
const HOLDERS: [(&str, &str, f64, f64, f64, f64); 5] = [
    ("r1", "replay", 101.0, 10.0, 8.0, 2.0),
    ("f1", "flood", 102.0, 12.0, 8.0, 3.0),
    ("i1", "idle", 103.0, 6.0, 7.0, 1.0),
    ("e1", "echo", 104.0, 6.0, 9.0, 1.0),
    ("a1", "agent", 105.0, 9.0, 8.0, 2.0),
];

/// The gate's bars over a two-hour run, with seams at a rate a test can list.
fn gate() -> Result<Options> {
    let gate = options("gate", 2.0).ok_or("no gate profile")?;
    Ok(Options {
        seams_per_hour: 10.0,
        ..gate
    })
}

fn profile(name: &str) -> Result<Options> {
    Ok(options(name, 2.0).ok_or("no such profile")?)
}

fn event(value: Value) -> Result<Event> {
    Ok(serde_json::from_value(value)?)
}

fn holders() -> Value {
    HOLDERS
        .iter()
        .map(|(name, load, pid, rss, fds, engine)| {
            json!({
                "name": name, "pid": pid, "load": load, "rss": rss * MIB, "fds": fds,
                "engineBytes": engine * MIB, "engineResets": 0,
            })
        })
        .collect()
}

fn terminals() -> Value {
    HOLDERS
        .iter()
        .map(|(name, load, ..)| json!({ "name": name, "load": load, "state": "running" }))
        .collect()
}

/// An attach at `t` that saw markers moving on a minute's worth since the last.
fn attach_at(t: f64, name: &str) -> Result<Event> {
    let n = t / MIN * 10.0;
    event(json!({
        "kind": "attach", "t": t, "until": t + 3.0 * SEC, "name": name,
        "snapshot": [[n + 1.0, n + 3.0]], "stream": [[n + 4.0, n + 5.0]],
    }))
}

/// Every whole minute from `from` to `to`.
fn minutes(from: f64, to: f64) -> impl Iterator<Item = f64> {
    (0..)
        .map(move |i| from + f64::from(i) * MIN)
        .take_while(move |t| *t <= to)
}

/// A run that meets every bar: a sample a minute, one more while each restart has the daemon down,
/// a daemon killed and restarted every 10 minutes, each worker probing every 10 s and attached
/// every minute, a seam and a flooded keystroke every minute.
fn clean_run() -> Result<Vec<Event>> {
    let mut events = vec![
        event(json!({ "kind": "window", "t": MEASURE, "phase": "measure" }))?,
        event(json!({ "kind": "window", "t": END, "phase": "end" }))?,
    ];
    for (name, load, ..) in HOLDERS {
        events.push(event(
            json!({ "kind": "open", "t": 0, "name": name, "load": load }),
        )?);
    }
    for (i, name) in (200..).zip(WORKERS) {
        events.push(event(
            json!({ "kind": "start", "t": 0, "name": name, "pid": i }),
        )?);
    }
    for t in minutes(0.0, END) {
        let life = (t / LIFE).floor();
        events.push(event(json!({
            "kind": "sample", "t": t, "listed": t, "settled": true,
            "daemon": { "pid": 1000.0 + life, "rss": 100.0 * MIB, "fds": 40, "ageMs": t - life * LIFE },
            "holders": holders(), "terminals": terminals(), "ptys": 5,
        }))?);
    }
    for start in minutes(LIFE, END).filter(|t| t % LIFE == 0.0) {
        events.extend([
            event(json!({ "kind": "daemon", "t": start - 2.0 * SEC, "up": false }))?,
            event(json!({
                "kind": "sample", "t": start - SEC, "listed": start - SEC, "settled": false,
                "daemon": null, "holders": holders(), "terminals": [], "ptys": 5,
            }))?,
            event(json!({ "kind": "daemon", "t": start, "up": true }))?,
            event(json!({ "kind": "step", "t": start, "step": "restart", "ok": true }))?,
        ]);
    }
    for t in minutes(MIN, END) {
        events.push(event(
            json!({ "kind": "step", "t": t, "step": "idle", "ok": true }),
        )?);
        if t % (5.0 * MIN) == 0.0 {
            events.push(event(
                json!({ "kind": "step", "t": t, "step": "agent", "ok": true }),
            )?);
        }
    }
    for tick in (0..)
        .map(|i| f64::from(i) * 10.0 * SEC)
        .take_while(|t| *t <= END)
    {
        for (i, name) in (0..).zip(WORKERS) {
            let t = tick + f64::from(i) * 500.0;
            events.push(event(
                json!({ "kind": "probe", "t": t, "name": name, "ms": 4 }),
            )?);
        }
    }
    for t in minutes(0.0, END) {
        for name in WORKERS {
            events.push(attach_at(t, name)?);
        }
        if t < END {
            let n = (t / MIN).floor() * 10.0 + 5.0;
            for name in WORKERS {
                events.push(event(
                    json!({ "kind": "marker", "t": t + 30.0 * SEC, "name": name, "n": n }),
                )?);
            }
        }
        events.extend([
            event(json!({ "kind": "seam", "t": t, "name": "f1", "equal": true }))?,
            event(json!({ "kind": "echo", "t": t, "ms": 6, "flooding": true }))?,
        ]);
    }
    Ok(events)
}

fn samples(events: &mut [Event], mut change: impl FnMut(&mut Sample)) {
    for e in events {
        if let Event::Sample(sample) = e {
            change(sample);
        }
    }
}

fn holder<'a>(sample: &'a mut Sample, name: &str) -> Option<&'a mut HolderSample> {
    sample.holders.iter_mut().find(|h| h.name == name)
}

/// Each criterion that didn't pass, as `name: status`.
fn not_passing(verdict: &Verdict) -> Vec<String> {
    verdict
        .criteria
        .iter()
        .filter(|c| c.status != Status::Pass)
        .map(|c| format!("{}: {:?}", c.name, c.status))
        .collect()
}

/// That `events` fail `name` alone under the gate's bars, with a detail that says `why`.
fn fails_only(events: &[Event], name: &str, why: &str) -> Result<()> {
    let verdict = judge(events, &gate()?);
    assert_eq!(not_passing(&verdict), [format!("{name}: Fail")]);
    let detail = detail(&verdict, name)?;
    assert!(detail.contains(why), "{detail}");
    assert!(!verdict.pass);
    Ok(())
}

fn detail<'a>(verdict: &'a Verdict, name: &str) -> Result<&'a str> {
    let criterion = verdict.criteria.iter().find(|c| c.name == name);
    Ok(&criterion.ok_or("no such criterion")?.detail)
}

#[test]
fn passes_a_run_that_meets_every_bar() -> Result<()> {
    let verdict = judge(&clean_run()?, &gate()?);
    assert_eq!(not_passing(&verdict), Vec::<String>::new());
    assert!(verdict.pass);
    assert_eq!(verdict.criteria.len(), 14);
    Ok(())
}

#[test]
fn fails_a_run_measured_for_less_than_its_profile_asks_on_duration_alone() -> Result<()> {
    let verdict = judge(
        &clean_run()?,
        &Options {
            min_measured_ms: 3.0 * HOUR,
            ..gate()?
        },
    );
    assert_eq!(not_passing(&verdict), ["duration: Fail"]);
    let detail = detail(&verdict, "duration")?;
    assert_eq!(detail, "measured 2.00 h of 3 h");
    Ok(())
}

#[test]
fn fails_a_holder_replaced_unasked_on_holder_deaths_alone() -> Result<()> {
    let mut events = clean_run()?;
    samples(&mut events, |s| {
        if s.t >= HOUR
            && let Some(i1) = holder(s, "i1")
        {
            i1.pid = 999.0;
        }
    });
    fails_only(
        &events,
        "holder-deaths",
        "i1's holder 103 was replaced unasked",
    )
}

#[test]
fn fails_a_program_that_exited_with_its_terminal_open_on_children_alone() -> Result<()> {
    let mut events = clean_run()?;
    events.push(event(
        json!({ "kind": "exit", "t": HOUR, "name": "i1", "why": "signal 9" }),
    )?);
    fails_only(&events, "children", "i1 exited unasked (signal 9)")
}

#[test]
fn fails_a_worker_whose_probes_stopped_on_children_alone() -> Result<()> {
    let mut events = clean_run()?;
    events.retain(|e| !matches!(e, Event::Probe { t, name, .. } if name == "i1" && *t > HOUR));
    fails_only(&events, "children", "i1 went silent after")
}

#[test]
fn fails_a_shell_terminal_the_daemon_shows_exited_on_terminal_states_alone() -> Result<()> {
    let mut events = clean_run()?;
    samples(&mut events, |s| {
        if s.t == HOUR
            && let Some(e1) = s.terminals.iter_mut().find(|t| t.name == "e1")
        {
            e1.state = "exited".to_owned();
        }
    });
    fails_only(&events, "terminal-states", "e1 was exited")
}

#[test]
fn fails_an_attach_that_skipped_markers_on_output_loss_alone() -> Result<()> {
    let mut events = clean_run()?;
    events.push(event(json!({
        "kind": "attach", "t": HOUR + SEC, "until": HOUR + 2.0 * SEC, "name": "r1",
        "snapshot": [[581, 583]], "stream": [[585, 605]],
    }))?);
    fails_only(&events, "output-loss", "584..584 missing")
}

#[test]
fn fails_a_view_that_trailed_its_worker_on_output_loss_alone() -> Result<()> {
    let mut events = clean_run()?;
    events.push(event(json!({
        "kind": "attach", "t": HOUR + SEC, "until": HOUR + 40.0 * SEC, "name": "r1",
        "snapshot": [[1, 600]], "stream": [],
    }))?);
    fails_only(
        &events,
        "output-loss",
        "saw up to 600, of 605 written 10000 ms before it closed",
    )
}

#[test]
fn fails_a_seam_that_differs_on_seams_alone() -> Result<()> {
    let mut events = clean_run()?;
    events.push(event(
        json!({ "kind": "seam", "t": HOUR, "name": "f1", "equal": false }),
    )?);
    fails_only(&events, "seams", "f1 at 3600000 differs")
}

#[test]
fn fails_a_probe_answered_late_on_probes_alone() -> Result<()> {
    let mut events = clean_run()?;
    events.push(event(
        json!({ "kind": "probe", "t": HOUR, "name": "r1", "ms": 80 }),
    )?);
    fails_only(&events, "probes", "r1 at 3600000: 80 ms")
}

#[test]
fn fails_a_holder_whose_memory_grows_on_holder_memory_alone() -> Result<()> {
    let mut events = clean_run()?;
    samples(&mut events, |s| {
        let t = s.t;
        if let Some(r1) = holder(s, "r1") {
            r1.rss = r1.rss.map(|rss| rss + t / HOUR * MIB);
        }
    });
    fails_only(&events, "holder-memory", "r1's holder grew 1.00 MiB/h")
}

#[test]
fn fails_an_engine_over_its_budget_on_engine_budget_alone() -> Result<()> {
    let mut events = clean_run()?;
    samples(&mut events, |s| {
        if s.t == HOUR
            && let Some(r1) = holder(s, "r1")
        {
            r1.engine_bytes = 9.0 * MIB;
        }
    });
    fails_only(
        &events,
        "engine-budget",
        "r1's engine held 9437184 bytes, over 8388608",
    )
}

#[test]
fn fails_a_daemon_fd_over_its_lifes_baseline_on_counts_alone() -> Result<()> {
    let mut events = clean_run()?;
    samples(&mut events, |s| {
        if s.t == HOUR + 5.0 * MIN
            && let Some(daemon) = &mut s.daemon
        {
            daemon.fds = 41.0;
        }
    });
    fails_only(
        &events,
        "counts",
        "the daemon held 41 fds at 3900000, not 40",
    )
}

#[test]
fn fails_a_daemon_whose_memory_grows_across_lives_on_daemon_memory_alone() -> Result<()> {
    let mut events = clean_run()?;
    samples(&mut events, |s| {
        let t = s.t;
        if let Some(daemon) = &mut s.daemon {
            daemon.rss += t / HOUR * 2.0 * MIB;
        }
    });
    fails_only(
        &events,
        "daemon-memory",
        "the daemon grew 2.00 MiB/h across lives",
    )
}

/// A large block the driver saw the daemon hold, `mib` MiB at `start`.
fn mapping(start: &str, mib: f64, head: &Value) -> Result<Event> {
    let mut record = json!({
        "kind": "mapping",
        "t": 2.0 * HOUR,
        "pid": 300,
        "start": start,
        "bytes": mib * MIB,
        "rss": mib * MIB,
        "ageMs": 1.5 * HOUR,
    });
    if let (Some(record), Some(head)) = (record.as_object_mut(), head.as_object()) {
        record.extend(head.clone());
    }
    event(record)
}

#[test]
fn names_the_large_blocks_the_daemon_held_without_judging_them() -> Result<()> {
    let clean = judge(&clean_run()?, &gate()?);
    let mut events = clean_run()?;
    events.push(mapping(
        "7a42f1480000",
        9.453_125,
        &json!({ "head": "/h/300-7a42f1480000.bin" }),
    )?);
    events.push(mapping(
        "7a42f2000000",
        4.0,
        &json!({ "why": "not asked" }),
    )?);
    let verdict = judge(&events, &gate()?);
    assert_eq!(not_passing(&verdict), Vec::<String>::new());
    assert_eq!(
        detail(&verdict, "daemon-memory")?,
        format!(
            "{}; held a 9.5 MiB block at 7a42f1480000 in pid 300, 1.50 h into its life, head in \
             /h/300-7a42f1480000.bin; a 4.0 MiB block at 7a42f2000000 in pid 300, 1.50 h \
             into its life, no head: not asked",
            detail(&clean, "daemon-memory")?
        )
    );
    Ok(())
}

#[test]
fn names_only_the_largest_blocks_and_counts_the_rest() -> Result<()> {
    let mut events = clean_run()?;
    for (i, mib) in [4.0, 9.0, 5.0, 8.0, 6.0, 7.0, 4.5].into_iter().enumerate() {
        events.push(mapping(&format!("7a42f{i}000000"), mib, &json!({}))?);
    }
    let verdict = judge(&events, &gate()?);
    let named = detail(&verdict, "daemon-memory")?;
    let sizes: Vec<&str> = named
        .split("; a ")
        .skip(1)
        .filter_map(|block| block.split(' ').next())
        .collect();
    assert_eq!(sizes, ["8.0", "7.0", "6.0", "5.0"], "{named}");
    assert!(named.contains("held a 9.0 MiB block"), "{named}");
    assert!(named.ends_with("no head; 2 more"), "{named}");
    Ok(())
}

#[test]
fn fails_a_keystroke_never_echoed_on_echo_alone() -> Result<()> {
    let mut events = clean_run()?;
    events.push(event(
        json!({ "kind": "echo", "t": HOUR, "ms": null, "flooding": true }),
    )?);
    fails_only(&events, "echo", "1 keystrokes never echoed")
}

#[test]
fn fails_a_churn_step_that_failed_on_churn_alone() -> Result<()> {
    let mut events = clean_run()?;
    events.push(event(json!({
        "kind": "step", "t": HOUR, "step": "agent", "ok": false, "why": "no agent",
    }))?);
    fails_only(&events, "churn", "agent failed at 3600000: no agent")
}

#[test]
fn fails_a_holder_that_logged_a_panic_on_engine_alone() -> Result<()> {
    let mut events = clean_run()?;
    events.push(event(
        json!({ "kind": "panic", "t": HOUR, "name": "r1", "line": "boom" }),
    )?);
    fails_only(&events, "engine", "r1's holder logged: boom")
}

#[test]
fn calls_a_window_too_short_for_a_slope_unmeasured_which_fails_only_where_all_is_required()
-> Result<()> {
    let short = 40.0 * MIN;
    let mut events: Vec<Event> = clean_run()?
        .into_iter()
        .filter(|e| e.t() <= short && !matches!(e, Event::Window { .. }))
        .collect();
    events.extend([
        event(json!({ "kind": "window", "t": MEASURE, "phase": "measure" }))?,
        event(json!({ "kind": "window", "t": short, "phase": "end" }))?,
    ]);
    let unmeasured = ["holder-memory: Unmeasured", "daemon-memory: Unmeasured"];
    let gated = judge(
        &events,
        &Options {
            min_measured_ms: 0.0,
            ..gate()?
        },
    );
    assert_eq!(not_passing(&gated), unmeasured);
    assert!(!gated.pass);
    let let_pass = judge(
        &events,
        &Options {
            min_measured_ms: 0.0,
            require_all: false,
            ..gate()?
        },
    );
    assert_eq!(not_passing(&let_pass), unmeasured);
    assert!(let_pass.pass);
    Ok(())
}

#[test]
fn calls_echo_unmeasured_where_no_keystroke_was_timed_during_a_flood() -> Result<()> {
    let mut events = clean_run()?;
    for e in &mut events {
        if let Event::Echo { flooding, .. } = e {
            *flooding = false;
        }
    }
    let verdict = judge(&events, &gate()?);
    assert_eq!(not_passing(&verdict), ["echo: Unmeasured"]);
    assert_eq!(
        detail(&verdict, "echo")?,
        "no keystroke was timed during a flood"
    );
    Ok(())
}

#[test]
fn fails_a_one_life_daemon_that_went_down_where_many_lives_are_left_unmeasured() -> Result<()> {
    let events = [event(
        json!({ "kind": "daemon", "t": 0, "up": false, "why": "it was killed by SIGKILL" }),
    )?];
    let long = judge(&events, &profile("long-life")?);
    assert_eq!(
        detail(&long, "daemon-memory")?,
        "the daemon went down at 1970-01-01T00:00:00.000Z: it was killed by SIGKILL"
    );
    let gated = judge(&events, &profile("gate")?);
    let memory = gated.criteria.iter().find(|c| c.name == "daemon-memory");
    assert_eq!(memory.map(|c| c.status), Some(Status::Unmeasured));
    Ok(())
}

#[test]
fn passes_nothing_on_no_evidence_even_where_unmeasured_is_let_pass() -> Result<()> {
    let verdict = judge(&[], &profile("smoke")?);
    assert!(!verdict.pass);
    let failed: Vec<&str> = verdict
        .criteria
        .iter()
        .filter(|c| c.status == Status::Fail)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(
        failed,
        [
            "holder-deaths",
            "children",
            "terminal-states",
            "probes",
            "engine-budget",
            "engine"
        ]
    );
    Ok(())
}

#[test]
fn reports_failures_first_then_what_was_unmeasured_then_the_passes() -> Result<()> {
    let mut events = clean_run()?;
    events.push(event(
        json!({ "kind": "panic", "t": HOUR, "name": "r1", "line": "boom" }),
    )?);
    for e in &mut events {
        if let Event::Echo { flooding, .. } = e {
            *flooding = false;
        }
    }
    let text = report(&judge(&events, &gate()?));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines.first(),
        Some(&"FAIL       engine           r1's holder logged: boom")
    );
    assert_eq!(
        lines.get(1),
        Some(&"UNMEASURED echo             no keystroke was timed during a flood")
    );
    assert_eq!(
        lines.get(2),
        Some(&"PASS       duration         measured 2.00 h")
    );
    assert_eq!(lines.last(), Some(&"soak failed"));
    assert_eq!(lines.len(), 15);
    Ok(())
}
