//! A day's fleet on one daemon: Claude Code and Codex agents that message each other, the daemon
//! killed under them, and what Bazhen costs beside them. It runs alone, on release builds, through
//! `make test-real ARGS=fleet`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bazhen_protocol::agents::{AgentState, LaunchAgentResponse};
use bazhen_protocol::mail::{AgentMessage, AgentMessagesResponse, MailboxState, MessageSender};
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{Daemon, Res, wait_within};

const FLEET: usize = 25;

/// How long after an agent sends a message the other may take to have it.
const DELIVERED_WITHIN: Duration = Duration::from_secs(30);
/// Past every agent's turn, all of them taking one at once.
const ROUND: Duration = Duration::from_secs(180);

const BAZHEN_MIB: u64 = 512;
const DAEMON_MIB: u64 = 256;

/// How long the fleet is left alone to see what it costs doing nothing.
const IDLE: Duration = Duration::from_secs(20);

const HOOK_PAIRS: usize = 100;
const HOOK_FASTEST_MS: f64 = 10.0;
const HOOK_MEDIAN_MS: f64 = 30.0;
const HOOK_INPUT: &str = r#"{"session_id":"3f0c1a4e-5b6d-4c7e-8f90-a1b2c3d4e5f6","hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"ls -la","description":"List files"}}"#;

struct Member {
    launched: LaunchAgentResponse,
    codex: bool,
}

impl Member {
    fn id(&self) -> &str {
        self.launched.agent_id.as_str()
    }
}

/// Each process that must outlive the daemon: every agent's own, and each Codex agent's helper.
fn processes(daemon: &Daemon, fleet: &[Member]) -> Res<Vec<(u64, Option<String>)>> {
    fleet
        .iter()
        .map(|m| {
            let helper = m.codex.then(|| daemon.mcp_helper(m.id())).transpose()?;
            Ok((daemon.agent_pid(m.id())?, helper))
        })
        .collect()
}

fn all_running(daemon: &Daemon, fleet: &[Member]) -> Res<()> {
    wait_within("every agent running", ROUND, || {
        let state = daemon.state()?;
        Ok(fleet.iter().all(|m| {
            state
                .agents
                .iter()
                .any(|a| a.id.as_str() == m.id() && a.state == AgentState::Running)
        }))
    })
}

/// The turn that has `from` send `to` the text `text` with its own Bazhen command.
fn sending(from: &Member, to: &Member, text: &str) -> String {
    if from.codex {
        format!(
            "[[fake:mcp:agents_send {}]]",
            json!({ "agent": to.id(), "text": text })
        )
    } else {
        format!("[[fake:bash:bazhen agents send {} '{text}']]", to.id())
    }
}

/// The message `to` was sent that says `text`.
fn received(daemon: &Daemon, to: &Member, text: &str) -> Res<Option<AgentMessage>> {
    let path = format!("/v1/agents/{}/messages", to.id());
    let sent: AgentMessagesResponse = daemon.call("GET", &path, None::<&()>)?.json()?;
    Ok(sent.messages.into_iter().find(|m| m.text == text))
}

fn seconds_to_deliver(message: &AgentMessage) -> Res<f64> {
    let settled = message.settled_at.as_deref().ok_or("not settled")?;
    let (sent, settled): (jiff::Timestamp, jiff::Timestamp) =
        (message.sent_at.parse()?, settled.parse()?);
    Ok(settled.duration_since(sent).as_secs_f64())
}

/// Messages asked for: who sends each, to whom, and what it says.
type Sent<'a> = Vec<(&'a Member, &'a Member, String)>;

/// Has every agent send one message to an agent of the other harness.
fn send<'a>(daemon: &Daemon, fleet: &'a [Member], tag: &str) -> Res<Sent<'a>> {
    let (claudes, codexes): (Vec<_>, Vec<_>) = fleet.iter().partition(|m| !m.codex);
    let pairs: Sent<'_> = claudes
        .iter()
        .zip(codexes.iter().cycle())
        .chain(codexes.iter().zip(claudes.iter().cycle()))
        .enumerate()
        .map(|(n, (from, to))| (*from, *to, format!("{tag} {n}")))
        .collect();
    for (from, to, text) in &pairs {
        daemon.mail(from.id(), &format!("tell {text}"), &sending(from, to, text))?;
    }
    Ok(pairs)
}

/// Waits for what was `sent`: what went wrong, one line a message, and how long the slowest took.
fn settled(daemon: &Daemon, sent: &Sent<'_>) -> Res<(Vec<String>, f64)> {
    let arrived = wait_within("every message delivered", ROUND, || {
        for (_, to, text) in sent {
            let there = received(daemon, to, text)?;
            if there.is_none_or(|m| m.state != MailboxState::Delivered) {
                return Ok(false);
            }
        }
        Ok(true)
    });
    let mut wrong: Vec<String> = arrived.err().map(|e| e.to_string()).into_iter().collect();
    let mut slowest = 0.0_f64;
    for (from, to, text) in sent {
        let Some(message) = received(daemon, to, text)? else {
            wrong.push(format!("{text}: never sent"));
            continue;
        };
        if !matches!(&message.sender, MessageSender::Agent { agent_id } if agent_id.as_str() == from.id())
        {
            wrong.push(format!("{text}: from {:?}", message.sender));
        }
        match seconds_to_deliver(&message) {
            Ok(took) => {
                slowest = slowest.max(took);
                if took > DELIVERED_WITHIN.as_secs_f64() {
                    wrong.push(format!("{text}: took {took:.1} s"));
                }
            }
            Err(e) => wrong.push(format!("{text}: {e}")),
        }
    }
    Ok((wrong, slowest))
}

/// What a program's processes use: how many run it, their memory in KiB, a page several share split
/// between them, and the CPU they have used, in clock ticks of 10 ms.
#[derive(Debug, Default, Clone, Copy)]
struct Use {
    count: usize,
    kib: u64,
    ticks: u64,
}

fn programs() -> Res<BTreeMap<String, Use>> {
    let mut programs: BTreeMap<String, Use> = BTreeMap::new();
    for entry in fs::read_dir("/proc")?.flatten() {
        let read = |name| fs::read_to_string(entry.path().join(name));
        let (Ok(exe), Ok(rollup), Ok(stat)) = (
            fs::read_link(entry.path().join("exe")),
            read("smaps_rollup"),
            read("stat"),
        ) else {
            continue;
        };
        let kib: u64 = rollup
            .lines()
            .find_map(|line| line.strip_prefix("Pss:"))
            .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
            .unwrap_or(0);
        // After the name in parentheses, utime and stime are the 12th and 13th fields.
        let ticks = stat.rsplit_once(')').map_or(0, |(_, rest)| {
            rest.split_whitespace()
                .skip(11)
                .take(2)
                .filter_map(|n| n.parse::<u64>().ok())
                .sum()
        });
        let name = exe.file_name().unwrap_or_default().to_string_lossy();
        let program = programs.entry(name.into_owned()).or_default();
        program.count += 1;
        program.kib += kib;
        program.ticks += ticks;
    }
    Ok(programs)
}

fn counts(programs: &BTreeMap<String, Use>) -> BTreeMap<String, usize> {
    programs
        .iter()
        .map(|(name, used)| (name.clone(), used.count))
        .collect()
}

fn timed(command: &mut Command) -> Res<f64> {
    let input = tempfile_with(HOOK_INPUT)?;
    let started = Instant::now();
    let status = command
        .stdin(fs::File::open(&input)?)
        .stdout(Stdio::null())
        .status()?;
    let took = started.elapsed().as_secs_f64() * 1000.0;
    fs::remove_file(input)?;
    if status.success() {
        Ok(took)
    } else {
        Err(format!("{command:?} ended {status}").into())
    }
}

fn tempfile_with(text: &str) -> Res<PathBuf> {
    let path = std::env::temp_dir().join(format!("bazhen-fleet-hook-{}", std::process::id()));
    fs::write(&path, text)?;
    Ok(path)
}

/// What the hook client adds to a hook of `agent`, over a shell that does nothing: the fastest run
/// over the fastest, and the median over the median, in ms.
fn hook_cost(daemon: &Daemon, agent: &Member) -> Res<(f64, f64)> {
    let env = daemon.agent_env(agent.id())?;
    let client = format!("'{}' PreToolUse", daemon.hook_client()?.display());
    let run = |script: &str| {
        timed(
            Command::new("sh")
                .args(["-c", script])
                .env_clear()
                .envs(&env),
        )
    };
    let (mut floor, mut with) = (Vec::new(), Vec::new());
    for _ in 0..HOOK_PAIRS {
        floor.push(run("true")?);
        with.push(run(&client)?);
    }
    floor.sort_by(f64::total_cmp);
    with.sort_by(f64::total_cmp);
    let at = |runs: &[f64], n: usize| runs.get(n).copied().unwrap_or(f64::NAN);
    Ok((
        at(&with, 0) - at(&floor, 0),
        at(&with, HOOK_PAIRS / 2) - at(&floor, HOOK_PAIRS / 2),
    ))
}

/// What the run found: each step as it ended, printed, and everything that went wrong.
struct Report {
    started: Instant,
    wrong: Vec<String>,
}

impl Report {
    fn say(&self, what: &str) {
        writeln!(
            io::stderr(),
            "[{:>4} s] {what}",
            self.started.elapsed().as_secs()
        )
        .ok();
    }

    fn round(&mut self, daemon: &Daemon, fleet: &[Member], tag: &str) -> Res<()> {
        let sent = send(daemon, fleet, tag)?;
        self.settle(daemon, &sent, tag)
    }

    fn settle(&mut self, daemon: &Daemon, sent: &Sent<'_>, tag: &str) -> Res<()> {
        let (wrong, slowest) = settled(daemon, sent)?;
        self.wrong.extend(wrong);
        self.say(&format!("a message each {tag}, the slowest {slowest:.1} s"));
        Ok(())
    }
}

fn launched(daemon: &Daemon) -> Res<Vec<Member>> {
    let fleet = (0..FLEET)
        .map(|n| {
            let (codex, key) = (n % 2 == 1, format!("fleet-{n}"));
            let launched = if codex {
                daemon.launch_codex_in(&key, "auto")?
            } else {
                daemon.launch_up(&key)?
            };
            Ok(Member { launched, codex })
        })
        .collect::<Res<Vec<_>>>()?;
    all_running(daemon, &fleet)?;
    Ok(fleet)
}

/// The CPU each program used since `before`, `took` ago, and the processors that comes to.
fn cpu_since(before: &BTreeMap<String, Use>, took: Duration) -> Res<String> {
    let seconds = |ticks: u64| Duration::from_millis(ticks * 10).as_secs_f64();
    let mut all = 0.0;
    let mut parts = Vec::new();
    for (name, now) in programs()? {
        let was = before.get(&name).map_or(0, |u| u.ticks);
        let used = seconds(now.ticks.saturating_sub(was));
        all += used;
        if used > 0.0 {
            parts.push(format!("{name} {used:.2} s"));
        }
    }
    let took = took.as_secs_f64();
    Ok(format!(
        "CPU over {took:.1} s, {:.1} processors: {}",
        all / took,
        parts.join(", ")
    ))
}

/// What the container's limits did so far: how often and how long its processors ran out, and its
/// memory's peak.
fn limits() -> String {
    let read = |name: &str| {
        fs::read_to_string(format!("/sys/fs/cgroup/{name}")).unwrap_or_else(|e| e.to_string())
    };
    let throttled: Vec<String> = read("cpu.stat")
        .lines()
        .filter(|line| line.contains("throttled"))
        .map(str::to_owned)
        .collect();
    format!(
        "container: {}, memory peak {} bytes",
        throttled.join(", "),
        read("memory.peak").trim()
    )
}

/// The text of the note sent to `member` while it is busy.
fn note(tag: &str, member: &Member) -> String {
    format!("a note {tag} for {}", member.id())
}

/// Sends each agent its note. Mail that reaches an agent mid-turn comes with a tool's result, where
/// the test model takes no orders, so a note only has to be read.
fn send_notes(daemon: &Daemon, fleet: &[Member], tag: &str) -> Res<Vec<String>> {
    fleet
        .iter()
        .map(|m| daemon.mail(m.id(), &note(tag, m), &note(tag, m)))
        .collect()
}

/// The test models the fleet runs on.
struct Models {
    claude: FakeAnthropic,
    codex: FakeResponses,
}

impl Models {
    /// Every request either was sent.
    fn requests(&self) -> Vec<String> {
        [self.claude.requests(), self.codex.requests()].concat()
    }
}

/// Where `text` first reached a model: right after a tool's result, so mid-turn, or not.
fn read_mid_turn(requests: &[String], text: &str) -> Option<bool> {
    let request = requests.iter().find(|request| request.contains(text))?;
    let request: Value = serde_json::from_str(request).ok()?;
    let said = request.get("messages").or_else(|| request.get("input"))?;
    let said: Vec<String> = said.as_array()?.iter().map(Value::to_string).collect();
    let at = said.iter().position(|m| m.contains(text))?;
    Some(
        said.get(at.saturating_sub(1)..=at)?
            .iter()
            .any(|m| m.contains("\"tool_result\"") || m.contains("\"function_call_output\"")),
    )
}

/// Waits until each agent's note, `notes` in the fleet's order, is delivered and in a request to
/// its model, and reports each that isn't with its agent's mail and latest requests.
fn read_all(
    report: &mut Report,
    daemon: &Daemon,
    models: &Models,
    fleet: &[Member],
    (tag, notes): (&str, &[String]),
) -> Res<()> {
    let delivered = |member: &Member, note: &str| -> Res<bool> {
        let path = format!("/v1/agents/{}/messages", member.id());
        let got: AgentMessagesResponse = daemon.call("GET", &path, None::<&()>)?.json()?;
        Ok(got
            .messages
            .iter()
            .any(|m| m.id.as_str() == note && m.state == MailboxState::Delivered))
    };
    let missing = || -> Res<Vec<&Member>> {
        let requests = models.requests();
        let mut missing = Vec::new();
        for (member, id) in fleet.iter().zip(notes) {
            if !delivered(member, id)? || read_mid_turn(&requests, &note(tag, member)).is_none() {
                missing.push(member);
            }
        }
        Ok(missing)
    };
    let waited = wait_within("every note read", ROUND, || Ok(missing()?.is_empty()));
    let requests = models.requests();
    if let Err(e) = waited {
        report.wrong.push(e.to_string());
        for member in missing()? {
            let path = format!("/v1/agents/{}/messages", member.id());
            let mail = daemon.call("GET", &path, None::<&()>)?.text();
            let own: Vec<&str> = requests
                .iter()
                .filter(|request| request.contains(member.id()))
                .map(|r| r.get(r.len().saturating_sub(4000)..).unwrap_or(r))
                .collect();
            let latest = own.get(own.len().saturating_sub(3)..).unwrap_or_default();
            report.wrong.push(format!(
                "{} never read its note\nits mail: {mail}\nthe ends of its latest requests: {}",
                member.id(),
                latest.join("\n")
            ));
        }
    }
    let places: Vec<Option<bool>> = fleet
        .iter()
        .map(|m| read_mid_turn(&requests, &note(tag, m)))
        .collect();
    let mid_turn = |codex: bool| {
        fleet
            .iter()
            .zip(&places)
            .filter(|(m, at)| m.codex == codex && **at == Some(true))
            .count()
    };
    report.say(&format!(
        "{} notes {tag}, {} read, mid-turn {} by Claude Code and {} by Codex",
        notes.len(),
        places.iter().flatten().count(),
        mid_turn(false),
        mid_turn(true)
    ));
    Ok(())
}

/// Sends two agents what `measure` sends them all, so a fault in it shows before the rest runs.
fn try_notes(report: &mut Report, daemon: &Daemon, models: &Models, pair: &[Member]) -> Res<()> {
    let tag = "on trial";
    let sent = send(daemon, pair, tag)?;
    let notes = send_notes(daemon, pair, tag)?;
    report.settle(daemon, &sent, tag)?;
    read_all(report, daemon, models, pair, (tag, &notes))?;
    if report.wrong.is_empty() {
        Ok(())
    } else {
        Err("two agents failed, so the rest was not tried".into())
    }
}

fn measure(report: &mut Report, daemon: &Daemon, models: &Models, fleet: &[Member]) -> Res<()> {
    let agent = fleet.first().ok_or("no agents")?;
    let quiet = programs()?;
    let started = Instant::now();
    std::thread::sleep(IDLE);
    report.say(&format!("idle, {}", cpu_since(&quiet, started.elapsed())?));
    let used = programs()?;
    for (name, now) in &used {
        report.say(&format!(
            "{name}: {} running, {} MiB",
            now.count,
            now.kib / 1024
        ));
    }
    let of = |name: &str| used.get(name).map_or(0, |u| u.kib) / 1024;
    let daemons = of("bazhen-daemon");
    let bazhen = daemons + of("bazhen") + of("bazhen-holder") + of("bazhen-hook");
    let memory = format!("memory: all of Bazhen {bazhen} MiB, the daemon {daemons}");
    report.say(&memory);
    if bazhen > BAZHEN_MIB || daemons > DAEMON_MIB {
        report.wrong.push(memory);
    }
    let (fastest, median) = hook_cost(daemon, agent)?;
    let hook = format!("hook, agents idle: {fastest:.1} ms fastest, {median:.1} ms median");
    report.say(&hook);
    if !(fastest < HOOK_FASTEST_MS && median < HOOK_MEDIAN_MS) {
        report.wrong.push(hook);
    }
    report.say(&limits());

    let sent = send(daemon, fleet, "while busy")?;
    let notes = send_notes(daemon, fleet, "while busy")?;
    let (before, started) = (programs()?, Instant::now());
    let (fastest, median) = hook_cost(daemon, agent)?;
    report.say(&format!(
        "hook, agents busy: {fastest:.1} ms fastest, {median:.1} ms median; {}",
        cpu_since(&before, started.elapsed())?
    ));
    report.settle(daemon, &sent, "while busy")?;
    read_all(report, daemon, models, fleet, ("while busy", &notes))?;
    report.say(&limits());
    Ok(())
}

/// Kills the daemon with one agent mid-turn and a message waiting for it, and starts it again.
fn kill(report: &mut Report, daemon: &mut Daemon, models: &Models, fleet: &[Member]) -> Res<()> {
    let agent = fleet.first().ok_or("no agents")?.id();
    let before = processes(daemon, fleet)?;
    let busy = daemon.mail(agent, "busy", "[[fake:slow:8000]] keep busy")?;
    wait_within("the model asked to keep busy", ROUND, || {
        Ok(models
            .claude
            .requests()
            .iter()
            .any(|r| r.contains("keep busy")))
    })?;
    let caught = daemon.mail(agent, "caught", "sent mid-turn")?;
    daemon.crash()?;
    let started = Instant::now();
    daemon.restart()?;
    let answered = started.elapsed().as_secs_f64();
    all_running(daemon, fleet)?;
    report.say(&format!(
        "started again: answering after {answered:.2} s, every agent running after {:.2} s",
        started.elapsed().as_secs_f64()
    ));
    let after = daemon.mail(agent, "after", "sent after the restart")?;
    for message in [&busy, &caught, &after] {
        daemon.message_becomes(message, MailboxState::Delivered, ROUND)?;
    }
    all_running(daemon, fleet)?;
    if processes(daemon, fleet)? != before {
        report
            .wrong
            .push("the kill cost an agent or a helper its process".to_owned());
    }
    let running = counts(&programs()?);
    report.say(&format!("killed and restarted, running {running:?}"));
    Ok(())
}

fn close(report: &mut Report, daemon: &Daemon, fleet: &[Member]) -> Res<()> {
    for member in fleet {
        let (id, generation) = (member.id(), json!({ "generation": 0 }));
        let closed = daemon.agent_verb(id, "close", &format!("close {id}"), generation)?;
        if closed != 200 {
            report.wrong.push(format!("closing {id} answered {closed}"));
        }
    }
    let gone = wait_within("every closed agent's processes to end", ROUND, || {
        let left = counts(&programs()?);
        Ok(!left.contains_key("bazhen-holder") && !left.contains_key("bazhen"))
    });
    report.wrong.extend(gone.err().map(|e| e.to_string()));
    let running = counts(&programs()?);
    report.say(&format!("all closed, running {running:?}"));
    report.say(&limits());
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_a_fleet_that_messages_itself_across_a_kill_within_bazhen_s_budgets() {
    bazhen_test_signal::require_sandbox().unwrap();
    let models = Models {
        claude: FakeAnthropic::start().unwrap(),
        codex: FakeResponses::start().unwrap(),
    };
    let env = [("ANTHROPIC_BASE_URL", models.claude.url())];
    let mut daemon = Daemon::released_codex_on_with(&models.codex, &env).unwrap();
    let mut report = Report {
        started: Instant::now(),
        wrong: Vec::new(),
    };
    let run = |report: &mut Report, daemon: &mut Daemon| -> Res<()> {
        let fleet = launched(daemon)?;
        report.say(&format!("{FLEET} agents running"));
        try_notes(report, daemon, &models, fleet.get(..2).ok_or("no agents")?)?;
        report.round(daemon, &fleet, "before the kill")?;
        measure(report, daemon, &models, &fleet)?;
        kill(report, daemon, &models, &fleet)?;
        report.round(daemon, &fleet, "after the kill")?;
        close(report, daemon, &fleet)
    };
    let done = run(&mut report, &mut daemon);
    report.wrong.extend(done.err().map(|e| e.to_string()));
    let wrong = report.wrong;
    assert!(
        wrong.is_empty(),
        "{}\n{}",
        wrong.join("\n"),
        daemon.explanation()
    );
}
