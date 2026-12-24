//! A day's fleet on one daemon: Claude Code and Codex agents that message each other, the daemon
//! killed under them, and what Bazhen costs beside them. It runs alone, on release builds, through
//! `make test-real ARGS=fleet`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bazhen_protocol::agents::{ActivityValue, AgentState, LaunchAgentResponse};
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
const HOOK_TAKEN_WITHIN: Duration = Duration::from_secs(5);

struct Member {
    launched: LaunchAgentResponse,
    codex: bool,
    /// Its Claude Code session or Codex thread, which its requests to its model name.
    session: String,
}

impl Member {
    fn id(&self) -> &str {
        self.launched.agent_id.as_str()
    }
}

/// The processes that must outlive the daemon, by agent: its own, its holder and a Codex agent's
/// helper, each with when it started.
fn processes(daemon: &Daemon, fleet: &[Member]) -> Res<BTreeMap<String, String>> {
    fleet
        .iter()
        .map(|m| {
            let hello = daemon.agent_holder(m.id())?;
            let helper = if m.codex {
                let pid = daemon.mcp_helper(m.id())?;
                let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
                // After the name in parentheses, the start is the 20th field.
                let began = stat
                    .rsplit_once(')')
                    .and_then(|(_, rest)| rest.split_whitespace().nth(19));
                format!("{pid} {began:?}")
            } else {
                "none".to_owned()
            };
            let all = format!(
                "itself {:?} {:?}, its holder {:?} {:?}, its helper {helper}",
                hello.child_pid, hello.child_start, hello.holder_pid, hello.holder_start
            );
            Ok((m.id().to_owned(), all))
        })
        .collect()
}

/// Each agent whose processes aren't the ones it had `before`.
fn replaced(
    daemon: &Daemon,
    fleet: &[Member],
    before: &BTreeMap<String, String>,
    when: &str,
) -> Res<Vec<String>> {
    Ok(processes(daemon, fleet)?
        .into_iter()
        .filter_map(|(id, now)| {
            let was = before.get(&id).map_or("unknown", String::as_str);
            (now != was).then(|| format!("{id}'s processes {when}: {now}; before the kill: {was}"))
        })
        .collect())
}

/// Waits until exactly the fleet runs: one daemon, a holder and a harness an agent, a helper a Codex
/// agent, and the app-server they share.
fn whole(fleet: &[Member]) -> Res<()> {
    let helpers = fleet.iter().filter(|m| m.codex).count();
    let expected = [
        ("bazhen-daemon", 1),
        ("bazhen-holder", fleet.len()),
        ("bazhen", helpers),
        ("claude.exe", fleet.len() - helpers),
        ("codex", helpers + 1),
    ];
    let mut found = BTreeMap::new();
    wait_within("the whole fleet's processes", DELIVERED_WITHIN, || {
        found = counts(&programs()?);
        Ok(expected
            .iter()
            .all(|(name, n)| found.get(*name).copied().unwrap_or(0) == *n))
    })
    .map_err(|e| format!("{e}: expected {expected:?}, found {found:?}").into())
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

/// Every message `to` was sent that says `text`.
fn received(daemon: &Daemon, to: &Member, text: &str) -> Res<Vec<AgentMessage>> {
    let path = format!("/v1/agents/{}/messages", to.id());
    let mut sent: AgentMessagesResponse = daemon.call("GET", &path, None::<&()>)?.json()?;
    sent.messages.retain(|m| m.text == text);
    Ok(sent.messages)
}

fn seconds_to_deliver(message: &AgentMessage) -> Res<f64> {
    let settled = message.settled_at.as_deref().ok_or("not settled")?;
    let (sent, settled): (jiff::Timestamp, jiff::Timestamp) =
        (message.sent_at.parse()?, settled.parse()?);
    Ok(settled.duration_since(sent).as_secs_f64())
}

/// A message asked for: the agent that sends it, or none where the human does, to whom, and what it
/// says, which nothing else sent to that agent says.
#[derive(Clone)]
struct Sent<'a> {
    from: Option<&'a Member>,
    to: &'a Member,
    text: String,
    /// Whether the daemon is killed while its reader works on it: it may then come again, saying so.
    cut_short: bool,
}

/// Has every agent send one message to an agent of the other harness.
fn send<'a>(daemon: &Daemon, fleet: &'a [Member], tag: &str) -> Res<Vec<Sent<'a>>> {
    let (claudes, codexes): (Vec<_>, Vec<_>) = fleet.iter().partition(|m| !m.codex);
    let pairs = claudes
        .iter()
        .zip(codexes.iter().cycle())
        .chain(codexes.iter().zip(claudes.iter().cycle()));
    let mut sent = Vec::new();
    for (n, (from, to)) in pairs.enumerate() {
        let text = format!("{tag}, number {n:02}");
        daemon.mail(
            from.id(),
            &format!("tell {text}"),
            &sending(from, to, &text),
        )?;
        sent.push(Sent {
            from: Some(*from),
            to,
            text,
            cut_short: false,
        });
    }
    Ok(sent)
}

/// How Bazhen introduces the message `id` to its reader.
fn label(id: &str) -> String {
    format!("Message for you from Bazhen ({id}):")
}

/// What is wrong with how `sent` reached its agent's own model: it must be there once in the
/// conversation, under its label, naming the agent that sent it.
fn unread(models: &Models, sent: &Sent<'_>, id: &str) -> Option<String> {
    let label = label(id);
    let requests = models.requests_of(sent.to);
    let times = |request: &String| request.matches(&label).count();
    let Some(request) = requests.iter().max_by_key(|request| times(request)) else {
        return Some("its reader's model was asked nothing".to_owned());
    };
    let copies = times(request);
    let again = format!("(possible re-delivery of {id},");
    let repeated = sent.cut_short && copies == 2 && request.matches(&again).count() == 1;
    if copies != 1 && !repeated {
        return Some(format!("in its reader's conversation {copies} times"));
    }
    let after = request.split_once(&label).map_or("", |(_, after)| after);
    let own = after
        .split_once("Message for you from Bazhen (")
        .map_or(after, |(own, _)| own);
    let Some((introduction, _)) = own.split_once(&sent.text) else {
        return Some("its reader's model got its label without its text".to_owned());
    };
    let named = sent
        .from
        .is_none_or(|from| introduction.contains(&format!("({},", from.id())));
    (!named).then(|| "its reader's model wasn't told who sent it".to_owned())
}

/// What is wrong with one message, if anything, and how long it took.
fn fault(daemon: &Daemon, models: &Models, sent: &Sent<'_>) -> Res<(Option<String>, f64)> {
    let messages = received(daemon, sent.to, &sent.text)?;
    let [message] = messages.as_slice() else {
        return Ok((Some(format!("there {} times", messages.len())), 0.0));
    };
    if message.state != MailboxState::Delivered {
        return Ok((Some(format!("still {:?}", message.state)), 0.0));
    }
    let sender = match (&message.sender, sent.from) {
        (MessageSender::Agent { agent_id }, Some(from)) => agent_id.as_str() == from.id(),
        (MessageSender::Agent { .. }, None) | (_, Some(_)) => false,
        (_, None) => true,
    };
    if !sender {
        return Ok((Some(format!("from {:?}", message.sender)), 0.0));
    }
    let took = seconds_to_deliver(message)?;
    if sent.from.is_some() && took > DELIVERED_WITHIN.as_secs_f64() {
        return Ok((Some(format!("took {took:.1} s")), took));
    }
    Ok((unread(models, sent, message.id.as_str()), took))
}

/// What is wrong with what was `sent`, a line a message, and how long the slowest took.
fn faults(daemon: &Daemon, models: &Models, sent: &[Sent<'_>]) -> Res<(Vec<String>, f64)> {
    let (mut wrong, mut slowest) = (Vec::new(), 0.0_f64);
    for message in sent {
        let (fault, took) = fault(daemon, models, message)?;
        slowest = slowest.max(took);
        wrong.extend(fault.map(|fault| {
            let from = message.from.map_or("the human", Member::id);
            format!(
                "{:?} from {from} to {}: {fault}",
                message.text,
                message.to.id()
            )
        }));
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

fn timed(command: &mut Command, input: &str) -> Res<f64> {
    let path = std::env::temp_dir().join(format!("bazhen-fleet-hook-{}", std::process::id()));
    fs::write(&path, input)?;
    let started = Instant::now();
    let status = command
        .stdin(fs::File::open(&path)?)
        .stdout(Stdio::null())
        .status()?;
    let took = started.elapsed().as_secs_f64() * 1000.0;
    fs::remove_file(path)?;
    if status.success() {
        Ok(took)
    } else {
        Err(format!("{command:?} ended {status}").into())
    }
}

/// What the hook client adds to a hook of `agent`, over a shell that does nothing: the fastest run
/// over the fastest, and the median over the median, in ms. The client ends well even when the
/// daemon refuses it, so an `idle` agent must be seen to start work at each hook, and is put back
/// to idle after it. Ending a busy agent's turn would change what the fleet does, so there the
/// daemon must only have dropped none.
fn hook_cost(daemon: &Daemon, agent: &Member, idle: bool) -> Res<(f64, f64)> {
    let env = daemon.agent_env(agent.id())?;
    let client = daemon.hook_client()?;
    let run = |script: &str, input: &str| {
        timed(
            Command::new("sh")
                .args(["-c", script])
                .env_clear()
                .envs(&env),
            input,
        )
    };
    let hook = |event: &str, input: &Value| {
        run(
            &format!("'{}' {event}", client.display()),
            &input.to_string(),
        )
    };
    let works = |n: usize, working: bool| {
        let what = format!("hook {n} to leave {} working: {working}", agent.id());
        wait_within(&what, HOOK_TAKEN_WITHIN, || {
            let activity = daemon.agent(agent.id())?.and_then(|a| a.activity);
            Ok(activity.is_some_and(|a| (a.value == ActivityValue::Working) == working))
        })
    };
    let dropped = || daemon.log().matches("dropped the ").count();
    let before = dropped();
    let (mut floor, mut with) = (Vec::new(), Vec::new());
    for n in 0..HOOK_PAIRS {
        let started = json!({
            "session_id": agent.session,
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "tool_use_id": format!("toolu_timed_{idle}_{n}"),
            "tool_input": { "command": "ls -la", "description": "List files" },
        });
        if idle {
            works(n, false)?;
        }
        floor.push(run("true", &started.to_string())?);
        with.push(hook("PreToolUse", &started)?);
        if idle {
            works(n, true)?;
            let ended = json!({ "session_id": agent.session, "hook_event_name": "Stop" });
            hook("Stop", &ended)?;
        }
    }
    let now = dropped();
    if now != before {
        return Err(format!("the daemon dropped {} hooks", now - before).into());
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
struct Report<'a> {
    models: &'a Models,
    started: Instant,
    wrong: Vec<String>,
}

impl Report<'_> {
    fn say(&self, what: &str) {
        writeln!(
            io::stderr(),
            "[{:>4} s] {what}",
            self.started.elapsed().as_secs()
        )
        .ok();
    }

    /// Sends a round of messages and waits for them, and gives back what it sent.
    fn round<'f>(&mut self, daemon: &Daemon, fleet: &'f [Member], tag: &str) -> Res<Vec<Sent<'f>>> {
        let sent = send(daemon, fleet, tag)?;
        self.settle(daemon, &sent, tag)?;
        Ok(sent)
    }

    /// Waits until nothing is wrong with what was `sent`, and reports what still is, with the
    /// reader's mail and the ends of its latest requests.
    fn settle(&mut self, daemon: &Daemon, sent: &[Sent<'_>], tag: &str) -> Res<()> {
        let mut found = (Vec::new(), 0.0);
        let waited = wait_within(&format!("every message {tag} read"), ROUND, || {
            found = faults(daemon, self.models, sent)?;
            Ok(found.0.is_empty())
        });
        let (wrong, slowest) = found;
        if let Err(e) = waited {
            self.wrong.push(e.to_string());
            self.wrong.extend(wrong);
            for message in sent {
                if fault(daemon, self.models, message)?.0.is_some() {
                    self.wrong.push(self.models.latest(daemon, message.to)?);
                }
            }
        }
        self.say(&format!(
            "{} messages {tag}, the slowest {slowest:.1} s",
            sent.len()
        ));
        Ok(())
    }
}

fn launched(daemon: &Daemon) -> Res<Vec<Member>> {
    let mut fleet = (0..FLEET)
        .map(|n| {
            let (codex, key) = (n % 2 == 1, format!("fleet-{n}"));
            let launched = if codex {
                daemon.launch_codex_in(&key, "auto")?
            } else {
                daemon.launch_up(&key)?
            };
            Ok(Member {
                launched,
                codex,
                session: String::new(),
            })
        })
        .collect::<Res<Vec<_>>>()?;
    all_running(daemon, &fleet)?;
    for member in &mut fleet {
        let agent = daemon.agent(member.id())?;
        member.session = agent
            .and_then(|a| a.external_ref)
            .ok_or_else(|| format!("{} has no session", member.id()))?
            .id;
    }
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

/// Sends each agent a note. Mail that reaches an agent mid-turn comes with a tool's result, where
/// the test model takes no orders, so a note only has to be read.
fn send_notes<'a>(daemon: &Daemon, fleet: &'a [Member], tag: &str) -> Res<Vec<Sent<'a>>> {
    fleet
        .iter()
        .map(|to| {
            let text = format!("a note {tag} for {}", to.id());
            daemon.mail(to.id(), &text, &text)?;
            Ok(Sent {
                from: None,
                to,
                text,
                cut_short: false,
            })
        })
        .collect()
}

/// The test models the fleet runs on.
struct Models {
    claude: FakeAnthropic,
    codex: FakeResponses,
}

impl Models {
    /// The requests `member` itself made, by the session or thread each names.
    fn requests_of(&self, member: &Member) -> Vec<String> {
        let mut requests = if member.codex {
            self.codex.requests()
        } else {
            self.claude.requests()
        };
        requests.retain(|request| request.contains(&member.session));
        requests
    }

    /// `member`'s mail and the ends of its latest requests, for a failure.
    fn latest(&self, daemon: &Daemon, member: &Member) -> Res<String> {
        let path = format!("/v1/agents/{}/messages", member.id());
        let mail = daemon.call("GET", &path, None::<&()>)?.text();
        let requests = self.requests_of(member);
        let ends: Vec<&str> = requests
            .iter()
            .rev()
            .take(3)
            .map(|r| r.get(r.len().saturating_sub(4000)..).unwrap_or(r))
            .collect();
        Ok(format!(
            "{}'s mail: {mail}\nthe ends of its latest requests, newest first: {}",
            member.id(),
            ends.join("\n")
        ))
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

/// Waits until every agent has read its note, and counts those that came mid-turn.
fn read_all(report: &mut Report<'_>, daemon: &Daemon, notes: &[Sent<'_>], tag: &str) -> Res<usize> {
    report.settle(daemon, notes, &format!("noted {tag}"))?;
    let mid_turn = |codex: bool| {
        notes
            .iter()
            .filter(|note| note.to.codex == codex)
            .filter(|note| {
                let requests = report.models.requests_of(note.to);
                read_mid_turn(&requests, &note.text) == Some(true)
            })
            .count()
    };
    let (claude, codex) = (mid_turn(false), mid_turn(true));
    report.say(&format!(
        "notes {tag} read mid-turn: {claude} by Claude Code and {codex} by Codex"
    ));
    Ok(claude + codex)
}

/// Sends two agents what `measure` sends them all, so a fault in it shows before the rest runs.
fn try_notes<'a>(
    report: &mut Report<'_>,
    daemon: &Daemon,
    pair: &'a [Member],
) -> Res<Vec<Sent<'a>>> {
    let tag = "on trial";
    let mut sent = send(daemon, pair, tag)?;
    let notes = send_notes(daemon, pair, tag)?;
    report.settle(daemon, &sent, tag)?;
    read_all(report, daemon, &notes, tag)?;
    sent.extend(notes);
    if report.wrong.is_empty() {
        Ok(sent)
    } else {
        Err("two agents failed, so the rest was not tried".into())
    }
}

fn measure<'a>(
    report: &mut Report<'_>,
    daemon: &Daemon,
    fleet: &'a [Member],
) -> Res<Vec<Sent<'a>>> {
    let agent = fleet.first().ok_or("no agents")?;
    let quiet = programs()?;
    let started = Instant::now();
    std::thread::sleep(IDLE);
    report.say(&format!("idle, {}", cpu_since(&quiet, started.elapsed())?));
    whole(fleet)?;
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
    let (fastest, median) = hook_cost(daemon, agent, true)?;
    let hook = format!("hook, agents idle: {fastest:.1} ms fastest, {median:.1} ms median");
    report.say(&hook);
    if !(fastest < HOOK_FASTEST_MS && median < HOOK_MEDIAN_MS) {
        report.wrong.push(hook);
    }
    report.say(&limits());

    let mut sent = send(daemon, fleet, "while busy")?;
    let notes = send_notes(daemon, fleet, "while busy")?;
    let (before, started) = (programs()?, Instant::now());
    let (fastest, median) = hook_cost(daemon, agent, false)?;
    report.say(&format!(
        "hook, agents busy: {fastest:.1} ms fastest, {median:.1} ms median; {}",
        cpu_since(&before, started.elapsed())?
    ));
    report.settle(daemon, &sent, "while busy")?;
    if read_all(report, daemon, &notes, "while busy")? == 0 {
        report
            .wrong
            .push("no note reached an agent mid-turn".to_owned());
    }
    sent.extend(notes);
    report.say(&limits());
    Ok(sent)
}

/// Kills the daemon with one agent mid-turn and a message waiting for it, and starts it again.
fn kill<'a>(
    report: &mut Report<'_>,
    daemon: &mut Daemon,
    fleet: &'a [Member],
    before: &BTreeMap<String, String>,
) -> Res<Vec<Sent<'a>>> {
    let agent = fleet.first().ok_or("no agents")?;
    let mail = |daemon: &Daemon, text: &str| -> Res<Sent<'a>> {
        daemon.mail(agent.id(), text, text)?;
        Ok(Sent {
            from: None,
            to: agent,
            text: text.to_owned(),
            cut_short: false,
        })
    };
    let mut sent = vec![Sent {
        cut_short: true,
        ..mail(daemon, "[[fake:slow:8000]] keep busy")?
    }];
    wait_within("the model asked to keep busy", ROUND, || {
        let requests = report.models.requests_of(agent);
        Ok(requests.iter().any(|r| r.contains("keep busy")))
    })?;
    sent.push(mail(daemon, "sent mid-turn")?);
    daemon.crash()?;
    let started = Instant::now();
    daemon.restart()?;
    let answered = started.elapsed().as_secs_f64();
    all_running(daemon, fleet)?;
    report.say(&format!(
        "started again: answering after {answered:.2} s, every agent running after {:.2} s",
        started.elapsed().as_secs_f64()
    ));
    sent.push(mail(daemon, "sent after the restart")?);
    report.settle(daemon, &sent, "around the kill")?;
    all_running(daemon, fleet)?;
    let lost = replaced(daemon, fleet, before, "after the restart")?;
    report.wrong.extend(lost);
    let running = counts(&programs()?);
    report.say(&format!("killed and restarted, running {running:?}"));
    Ok(sent)
}

fn close(report: &mut Report<'_>, daemon: &Daemon, fleet: &[Member]) -> Res<()> {
    whole(fleet)?;
    for member in fleet {
        let (id, generation) = (member.id(), json!({ "generation": 0 }));
        let closed = daemon.agent_verb(id, "close", &format!("close {id}"), generation)?;
        if closed != 200 {
            report.wrong.push(format!("closing {id} answered {closed}"));
        }
    }
    let gone = wait_within("every closed agent's processes to end", ROUND, || {
        let left = counts(&programs()?);
        // The Codex agents share one app-server, which the daemon keeps.
        Ok(["bazhen-holder", "bazhen", "bazhen-hook", "claude.exe"]
            .iter()
            .all(|name| !left.contains_key(*name))
            && left.get("codex") == Some(&1)
            && daemon.codex_server_env().is_ok())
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
        models: &models,
        started: Instant::now(),
        wrong: Vec::new(),
    };
    let run = |report: &mut Report<'_>, daemon: &mut Daemon| -> Res<()> {
        let fleet = launched(daemon)?;
        report.say(&format!("{FLEET} agents running"));
        let mut sent = try_notes(report, daemon, fleet.get(..2).ok_or("no agents")?)?;
        sent.extend(report.round(daemon, &fleet, "before the kill")?);
        sent.extend(measure(report, daemon, &fleet)?);
        let before = processes(daemon, &fleet)?;
        sent.extend(kill(report, daemon, &fleet, &before)?);
        sent.extend(report.round(daemon, &fleet, "after the kill")?);
        let lost = replaced(daemon, &fleet, &before, "after the last round")?;
        report.wrong.extend(lost);
        let (wrong, _) = faults(daemon, &models, &sent)?;
        report.say(&format!("{} messages checked again", sent.len()));
        report.wrong.extend(wrong);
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
