//! What `bazhen status` and `bazhen doctor` say of the daemon, as lines.

use bazhen_client::layout::{Reader, broken};
use bazhen_protocol::agents::{LaunchersResponse, typed};
use bazhen_protocol::daemon::{
    AgentCli, AgentShell, AskedShell, CapturedEnv, CommandSocket, Containment, DoctorResponse,
    EnvSource, Holder, HookClient, Installed, InstalledBy, MemoryCap, Notifications, OriginsFrom,
    Refusing, RunningHolder, RuntimeHealthReport, RuntimeReportState, ServerDown,
    SocketConnections, StartedInside, StoreHealth, Terminals, ToolCalls, Web,
};
use bazhen_protocol::id;
use bazhen_protocol::nullable::Nullable;
use bazhen_protocol::updates::{Looking, Updates};

use crate::call::ANOTHER_BUILD;
use crate::fmt::{gib, local, mib, printable};
use crate::lifecycle::on_model;

fn state(s: RuntimeReportState) -> &'static str {
    match s {
        RuntimeReportState::Healthy => "healthy",
        RuntimeReportState::Unreachable => "unreachable",
        RuntimeReportState::NotRunning => "not-running",
    }
}

/// A runtime as a line: its kind, its state, and its version when it has one.
pub(crate) fn runtime_line(r: &RuntimeHealthReport) -> String {
    match r.version.as_deref() {
        Some(v) if !v.is_empty() => format!("{}: {} {v}", r.kind, state(r.state)),
        _ => format!("{}: {}", r.kind, state(r.state)),
    }
}

/// What `bazhen status` and `doctor` say of a store the daemon can't open, as when its files were
/// removed from under it: it has to be restarted to open one again.
pub(crate) fn store_line(store: &StoreHealth) -> String {
    format!(
        "store: can't be read ({}); restart the daemon with `bazhen restart`",
        printable(&store.unreadable)
    )
}

/// Whether a runtime can't be read: then doctor fails.
pub(crate) fn any_unreachable(reports: &[RuntimeHealthReport]) -> bool {
    reports
        .iter()
        .any(|r| r.state == RuntimeReportState::Unreachable)
}

/// As much of a protocol id as a person compares by eye.
fn short_id(id: &str) -> &str {
    id.get(..12).unwrap_or(id)
}

/// What `bazhen status` and `doctor` first say of the daemon: its version and protocol, and, when
/// that protocol isn't this build's, that the daemon is another build to restart.
pub(crate) fn build_lines(app_version: &str, protocol_id: &str, state: &str) -> Vec<String> {
    let head = format!(
        "bazhen {app_version} (protocol {}){state}",
        short_id(protocol_id)
    );
    let ours = id::protocol_id();
    if protocol_id == ours {
        return vec![head];
    }
    vec![
        head,
        format!(
            "  warning: this CLI speaks protocol {}; {ANOTHER_BUILD}",
            short_id(ours)
        ),
    ]
}

/// Whether the daemon shows desktop notifications, or what does on a Mac, where it shows none.
fn notifications_line(n: &Notifications, macos: bool) -> String {
    let shown = match (macos, n.desktop) {
        (true, _) => "the desktop app shows them",
        (false, true) => "on",
        (false, false) => "off",
    };
    format!("desktop notifications: {shown}")
}

/// Everything `bazhen doctor` prints of `d`.
pub(crate) fn lines(d: &DoctorResponse, macos: bool, to_agent: bool) -> Vec<String> {
    let reader = if to_agent {
        Reader::Agent
    } else {
        Reader::Person
    };
    let installed = d.installed.as_ref();
    let mut out = build_lines(&d.app_version, &d.protocol_id, "");
    out.extend(
        installed
            .into_iter()
            .flat_map(|i| installed_lines(i, reader)),
    );
    out.extend(
        d.updates
            .iter()
            .flat_map(|u| updates_lines(u, &printable(&d.app_version), reader)),
    );
    for r in &d.runtimes {
        out.push(runtime_line(r));
    }
    out.extend(hook_lines(&d.hook_client, installed, reader));
    if let Some(cli) = &d.agent_cli {
        let login = d.agents.shell == AgentShell::Login;
        out.extend(match (installed, &cli.expected) {
            _ if cli.restart => other_build_lines(cli, reader),
            (Some(installed), None) => missing_cli_lines(cli, installed, reader),
            _ => agent_cli_lines(cli, login),
        });
    }
    out.extend(settings_lines(d));
    out.extend(d.launchers.iter().flat_map(harness_lines));
    out.extend(d.launchers.iter().flat_map(launcher_lines));
    if let Some(codex) = &d.codex {
        let (server, warning) = server_words(codex.daemon.as_deref(), codex.server_down.value());
        let cli = codex.cli.as_deref().unwrap_or("not found");
        out.push(format!("codex: app-server {server}, cli {cli}"));
        out.extend(warning);
        match codex.tool_calls.value() {
            Some(ToolCalls::Unmarked) => out.push(
                "  warning: the peer reader doesn't know this app-server for Codex's, so a live \
                 Codex agent's commands could pass as yours"
                    .to_owned(),
            ),
            Some(ToolCalls::Unread) => out.push(
                "  warning: the peer reader can't read Codex's app-server, so whether a live \
                 Codex agent's commands pass as yours is unknown"
                    .to_owned(),
            ),
            Some(ToolCalls::Marked) | None => {}
        }
        out.extend(command_socket_lines(codex.command_socket.value().copied()));
    }
    if let Some(web) = &d.web {
        out.extend(web_lines(web, installed.map(|_| reader)));
    }
    if let Some(socket) = &d.socket {
        out.extend(socket_lines(socket));
    }
    if let Some(n) = &d.notifications {
        out.push(notifications_line(n, macos));
    }
    if let Some(t) = &d.terminals {
        out.extend(terminal_lines(t));
    }
    if let Some(h) = &d.holder {
        out.extend(holder_lines(h));
    }
    if let Some(c) = &d.containment {
        let holders = d.holder.as_ref().map_or(&[][..], |h| h.holders.as_slice());
        out.extend(containment_lines(c, holders));
    }
    out.extend(d.lingering.into_iter().flat_map(logout_lines));
    out.extend(environment_lines(&d.env, to_agent));
    out
}

/// What a logout ends of a Bazhen that runs under the user's systemd manager, and how to change it
/// where it ends all. Bazhen never does: lingering counts for the whole account.
fn logout_lines(lingering: bool) -> Vec<String> {
    if lingering {
        return vec![
            "logout: Bazhen, your agents and your shells keep running (lingering is on)".to_owned(),
        ];
    }
    vec![
        "logout: ends Bazhen, your agents and your shells, about 10 seconds after your last one"
            .to_owned(),
        "  warning: to keep them running, turn on lingering for your account: \
         `loginctl enable-linger`. To turn it off again: `loginctl disable-linger`"
            .to_owned(),
    ]
}

/// What agents start from: when and where it was taken, and what was removed, by count alone.
/// An agent is given no command that restarts Bazhen: it does what it reads.
fn environment_lines(env: &CapturedEnv, to_agent: bool) -> Vec<String> {
    let mut out = Vec::new();
    let source = match env.source {
        EnvSource::Start => "at start",
        EnvSource::Refresh => "by bazhen env refresh",
    };
    let from = match &env.asked {
        Some(AskedShell {
            shell,
            failed: None,
            ..
        }) => format!(" from your login shell ({shell})"),
        _ => String::new(),
    };
    out.push(format!(
        "environment: captured {} {source}{from}, {} variables kept",
        env.captured_at, env.kept
    ));
    if let Some(AskedShell {
        shell,
        failed: Some(why),
        inside,
    }) = &env.asked
    {
        let whose = match inside {
            Some(StartedInside::Agent) => "the agent",
            Some(StartedInside::Shell) => "the Bazhen shell",
            None => "the terminal",
        };
        let advice = if to_agent {
            "Bazhen has to be restarted. Only the person can do that: ask them."
        } else {
            "restart Bazhen in a new terminal of yours: `bazhen restart`. Agents \
             and shells keep running."
        };
        out.push(format!(
            "  warning: your login shell ({shell}) gave no environment: {why}, so agents get the one \
             of {whose} Bazhen was started in. Once it answers, {advice}"
        ));
    }
    let removed: Vec<String> = env
        .removed
        .entries()
        .iter()
        .map(|(rule, count)| format!("{rule} {count}"))
        .collect();
    let removed = if removed.is_empty() {
        "none".to_owned()
    } else {
        removed.join(", ")
    };
    out.push(format!("  removed: {removed}"));
    out
}

/// A harness's server in doctor's words, by the version last connected and why it is down, and a
/// warning where it failed.
fn server_words(version: Option<&str>, down: Option<&ServerDown>) -> (String, Option<String>) {
    let server = match (version, down) {
        (Some(version), _) => format!("{version} (as last connected)"),
        (None, Some(down)) if down.starting => {
            format!("not connected yet ({})", printable(&down.why))
        }
        (None, Some(_)) => "not connected".to_owned(),
        (None, None) => "not connected yet".to_owned(),
    };
    let failed = down.filter(|down| !down.starting);
    let warning = failed.map(|down| format!("  warning: {}", printable(&down.why)));
    (server, warning)
}

/// What doctor says of a Codex agent's commands keeping `BAZHEN_SOCKET`, as Codex's config is
/// outside any project: nothing where they do, else whose policy drops it, by the kind of layer
/// alone.
fn command_socket_lines(socket: Option<CommandSocket>) -> Vec<String> {
    let layer = match socket {
        None | Some(CommandSocket::Passes) => return Vec::new(),
        Some(CommandSocket::Unread) => {
            return vec![
                "  warning: Codex didn't say what its shell_environment_policy is, so whether a \
                 Codex agent's commands get BAZHEN_SOCKET is unknown, and an agent started now \
                 gets it only where nothing in that policy drops it"
                    .to_owned(),
            ];
        }
        Some(CommandSocket::Enterprise) => "an enterprise's cloud-managed config",
        Some(CommandSocket::Mdm) => "MDM-managed preferences",
        Some(CommandSocket::System) => "the system's Codex config",
        Some(CommandSocket::ManagedConfig) => "a managed_config.toml",
        Some(CommandSocket::Unknown) => "a layer Codex doesn't name",
    };
    vec![format!(
        "  warning: {layer} sets a Codex shell_environment_policy that drops BAZHEN_SOCKET, which \
         Bazhen leaves as it is, so a Codex agent's `bazhen` calls reach the default home's \
         daemon, not necessarily this one. That is Codex's config outside any project: a \
         project's own .codex/config.toml can change it for agents started there"
    )]
}

/// Who installed this Bazhen, and where, with what is wrong with the file that should say who.
fn installed_lines(installed: &Installed, reader: Reader) -> Vec<String> {
    let by = match installed.by {
        Some(InstalledBy::Bazhen) => "Bazhen itself",
        Some(InstalledBy::Homebrew) => "Homebrew",
        Some(InstalledBy::Npm) => "npm",
        Some(InstalledBy::Cargo) => "Cargo",
        Some(InstalledBy::Archive) => "hand, from an archive",
        None => "not known",
    };
    let mut out = vec![format!("installed by: {by}, in {}", installed.folder)];
    let problem = installed.problem.as_deref();
    out.extend(problem.map(|why| format!("  warning: {}", broken(&printable(why), reader))));
    out
}

/// What the daily look for a newer Bazhen last came to, or what keeps it from looking; then the version
/// newer than this one, `ours`, that it knows of, and how the person gets that.
fn updates_lines(updates: &Updates, ours: &str, reader: Reader) -> Vec<String> {
    let at = updates.looked_at.as_ref();
    let looked = at.map(|at| local(at, "%Y-%m-%d %H:%M"));
    let said = match (updates.looking, looked, &updates.failed, &updates.newer) {
        (Looking::Off, ..) => Some("off, in Settings".to_owned()),
        (Looking::On, None, ..) => Some("not looked yet".to_owned()),
        (Looking::On, Some(at), Some(why), _) => {
            Some(format!("the look of {at} failed: {}", printable(why)))
        }
        (Looking::On, Some(at), None, None) => Some(format!("nothing newer (looked {at})")),
        (Looking::Never, ..) | (Looking::On, Some(_), None, Some(_)) => None,
    };
    let mut out: Vec<_> = said.iter().map(|said| format!("updates: {said}")).collect();
    if let Some(newer) = &updates.newer {
        let version = printable(&newer.version);
        out.push(format!("updates: {version} is here, this is {ours}"));
        out.push(match (reader, &newer.command) {
            (Reader::Agent, _) => "  Only the person can do that: ask them.".to_owned(),
            (Reader::Person, Some(command)) => format!(
                "  to update: `{}`, then `bazhen restart`",
                printable(command)
            ),
            (Reader::Person, None) => format!("  to update: {}", printable(&newer.page)),
        });
    }
    out
}

/// The hook client agents report through, with a warning where none was built, or where it is
/// missing from an install.
fn hook_lines(hook: &HookClient, installed: Option<&Installed>, reader: Reader) -> Vec<String> {
    if !hook.fallback {
        return vec![format!("hook client: {}", hook.path)];
    }
    if installed.is_some() {
        let gone = format!("{} isn't there", hook.path);
        return vec![
            "hook client: none".to_owned(),
            format!(
                "  warning: no agent can be started: {}",
                broken(&gone, reader)
            ),
        ];
    }
    vec![
        format!("hook client: {}", hook.path),
        "  warning: bazhen-hook is not built; hooks use the slower curl script".to_owned(),
    ]
}

/// How many connections the socket serves at once, and a warning when the open-file limit leaves
/// it fewer than the most: past them, requests wait, agents' hooks and waits included. The daemon
/// raised its soft limit as far as its hard one lets it as it started, so the hard limit is what
/// to raise. With no limit it serves the most, so only a limit is named.
fn socket_lines(socket: &SocketConnections) -> Vec<String> {
    let mut out = vec![format!(
        "socket: serves {} connections at once (of {})",
        socket.serves, socket.most
    )];
    if let Some(limit) = socket.open_files
        && socket.serves < socket.most
    {
        out.push(format!(
            "  warning: the daemon's open-file limit is {limit}, as far as its hard limit let it \
             raise it, which leaves the socket {} connections; raise the hard limit (ulimit -Hn \
             where it starts, LimitNOFILE under systemd, launchd's maxfiles on macOS) and restart \
             it for up to {}",
            socket.serves, socket.most
        ));
    }
    out
}

/// The `bazhen` agents find on their PATH, and a warning when there is none or it isn't the build
/// beside the daemon. A login shell's rc can add to the PATH after the daemon captured it, so it is said.
fn agent_cli_lines(cli: &AgentCli, login_shell: bool) -> Vec<String> {
    let rc = if login_shell {
        " (agents.shell = login: a PATH its rc adds is not in the one captured, so this may be wrong)"
    } else {
        ""
    };
    match (&cli.on_path, &cli.expected) {
        (Some(found), Some(built)) if found != built => vec![
            format!("agent CLI: {found}"),
            format!(
                "  warning: that is not the bazhen built with this daemon ({built}), so agents may \
                 speak another protocol; link {built} into a directory on the PATH agents start \
                 with{rc}"
            ),
        ],
        (Some(found), _) => vec![format!("agent CLI: {found}")],
        (None, built) => {
            let fix = match built {
                Some(built) => format!("link {built} into a directory on it"),
                None => "run `make build`, then link target/release/bazhen into a directory on it"
                    .to_owned(),
            };
            vec![
                "agent CLI: none".to_owned(),
                format!(
                    "  warning: no bazhen on the PATH agents start with, so they can't run it; \
                     {fix}{rc}"
                ),
            ]
        }
    }
}

/// The `bazhen` agents find where it is another build than the daemon, and so is what is installed by
/// now: Bazhen was updated, or built again, and hasn't been restarted since.
fn other_build_lines(cli: &AgentCli, reader: Reader) -> Vec<String> {
    let restart = match reader {
        Reader::Person => "restart Bazhen: `bazhen restart`",
        Reader::Agent => "Bazhen has to be restarted. Only the person can do that: ask them",
    };
    vec![
        format!("agent CLI: {}", cli.on_path.as_deref().unwrap_or("none")),
        format!(
            "  warning: that is another build of Bazhen than the daemon that runs, so agents may \
             speak another protocol; {restart}"
        ),
    ]
}

/// The `bazhen` agents find where this install has none of its own.
fn missing_cli_lines(cli: &AgentCli, installed: &Installed, reader: Reader) -> Vec<String> {
    let gone = std::path::Path::new(&installed.folder).join("bazhen");
    let gone = format!("{} isn't there", gone.display());
    vec![
        format!("agent CLI: {}", cli.on_path.as_deref().unwrap_or("none")),
        format!("  warning: {}", broken(&gone, reader)),
    ]
}

/// The config file, and the shell agents start through.
fn settings_lines(d: &DoctorResponse) -> Vec<String> {
    let found = if d.config.found {
        ""
    } else {
        " (none; defaults)"
    };
    let shell = match d.agents.shell {
        AgentShell::Direct => "direct",
        AgentShell::Login => "login",
    };
    let login = match d.agents.login_shell.as_deref() {
        Some(s) if !s.is_empty() => format!(" ({s})"),
        _ => String::new(),
    };
    vec![
        format!("config: {}{found}", d.config.path),
        format!("agents.shell: {shell}{login}"),
    ]
}

/// What `config.toml` says of each harness by itself.
fn harness_lines(listed: &LaunchersResponse) -> Vec<String> {
    let own = listed.harnesses.iter().filter_map(|own| {
        let on = on_model(own.model.as_ref(), own.effort.as_ref());
        let starts = format!("harness {}: new sessions start{on}", own.harness.as_str());
        (!on.is_empty()).then_some(starts)
    });
    own.collect()
}

/// Each launcher `config.toml` names with the commands it runs, and why any can't be used.
fn launcher_lines(listed: &LaunchersResponse) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(problem) = &listed.problem {
        out.push(format!("launchers: warning: {}", printable(problem)));
    }
    for launcher in &listed.launchers {
        let runs = launcher.harness.map_or_else(String::new, |harness| {
            let runs = printable(&typed(&launcher.command));
            let connects = launcher
                .connect
                .as_ref()
                .map_or_else(String::new, |connect| {
                    format!(", connects as {}", printable(&typed(connect)))
                });
            format!(" starts {} as {runs}{connects}", harness.as_str())
        });
        out.push(format!("launcher {}:{runs}", launcher.name));
        if let Some(problem) = &launcher.problem {
            out.push(format!(
                "  warning: it can't be used: {}",
                printable(problem)
            ));
        }
    }
    out
}

/// The origins the daemon admits besides loopback, that every browser pairs, and the risks. The page
/// is in an install's program, so one without it is broken, as `of_install`, its reader, is told.
fn web_lines(web: &Web, of_install: Option<Reader>) -> Vec<String> {
    let mut out = vec![match web.from {
        None => "external origins: none (loopback only)".to_owned(),
        Some(from) => {
            let from = match from {
                OriginsFrom::Environment => "BAZHEN_EXTERNAL_ORIGINS",
                OriginsFrom::Config => "config",
            };
            format!(
                "external origins: {} (from {from})",
                web.external_origins.join(", ")
            )
        }
    }];
    if web.from.is_some() {
        out.push(
            "  note: pairing is the only lock behind a proxy; SSH is recommended \
             (bazhen docs other-devices)"
                .to_owned(),
        );
    }
    match &web.app {
        Nullable::Null if let Some(why) = &web.app_refused => {
            let why = of_install.map_or_else(|| why.clone(), |reader| broken(why, reader));
            out.push(format!("web app: not served: {why}"));
        }
        Nullable::Null => out.push(
            "web app: not built; `make build` builds it, and the daemon serves only the API until \
             then"
                .to_owned(),
        ),
        Nullable::Value(app) => out.push(format!("web app: served from {app}")),
        Nullable::Absent => {}
    }
    out.push("pairing: every browser pairs once; `bazhen devices pair`".to_owned());
    out
}

/// The terminal budget and the machine's PTYs behind it.
fn terminal_lines(t: &Terminals) -> Vec<String> {
    let mut out = vec![format!(
        "terminals: {} open, at most {} (terminals.max_open)",
        t.open, t.max
    )];
    match t.refusing {
        Some(Refusing::Budget) => {
            out.push("  new agents and shells are refused until one is closed".to_owned());
        }
        Some(Refusing::Host) => {
            out.push(
                "  new agents and shells are refused: the machine is short of PTYs".to_owned(),
            );
        }
        None => {}
    }
    out.push(match &t.host {
        None => "  machine PTYs: can't be counted here".to_owned(),
        Some(h) if h.exact => format!("  machine PTYs: {} of {} in use", h.used, h.max),
        Some(h) => format!(
            "  machine PTYs: as many as {} of {} in use (the count includes closed ones)",
            h.used, h.max
        ),
    });
    out
}

/// What to know of terminals on an older holder build: a restart starts the agent again on the
/// holder it has.
const ON_AN_OLDER_BUILD: [&str; 2] = [
    "  An older build goes on working, and a restarted agent stays on it. Only a new terminal gets",
    "  the new build, as when you close an agent and start it again on its session.",
];

/// The same of a terminal whose holder this build can't speak to.
const ON_AN_UNSERVED_HOLDER: &str = "shares no protocol with this build, so Bazhen can't show it; \
                                     only a new terminal gets the new build";

/// Holder builds: the one new terminals run, and how many terminals run each.
fn holder_lines(h: &Holder) -> Vec<String> {
    let mut out = vec![match &h.build {
        None => format!(
            "holder: none installed ({})",
            h.reason.as_deref().unwrap_or("no reason given")
        ),
        Some(build) => format!(
            "holder: build {build} ({})",
            h.binary.as_deref().unwrap_or("no path")
        ),
    }];
    let mut groups: Vec<(String, usize)> = Vec::new();
    let mut is_any_older = false;
    for holder in &h.holders {
        let named = match &holder.build {
            None => "an unknown build".to_owned(),
            Some(b) if Some(b) == h.build.as_ref() => b.clone(),
            Some(b) => {
                is_any_older = true;
                format!("{b} (older build)")
            }
        };
        let key = format!("on {named}, protocol {}", holder.protocol.join(", "));
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some(group) => group.1 += 1,
            None => groups.push((key, 1)),
        }
    }
    for (key, count) in groups {
        let noun = if count == 1 { "terminal" } else { "terminals" };
        out.push(format!("  {count} {noun} {key}"));
    }
    if is_any_older {
        out.extend(ON_AN_OLDER_BUILD.map(str::to_owned));
    }
    out.extend(h.holders.iter().filter_map(holder_line));
    out
}

/// One holder: its process, its memory and its socket; none from a daemon that doesn't say.
fn holder_line(h: &RunningHolder) -> Option<String> {
    let socket = h.socket.as_deref()?;
    let Nullable::Value(pid) = h.holder_pid else {
        return Some(format!(
            "  {}: {ON_AN_UNSERVED_HOLDER} ({socket})",
            h.terminal_id
        ));
    };
    let memory = match &h.stats {
        Nullable::Value(s) => {
            let resident = s.rss.map_or_else(
                || "resident size unknown".to_owned(),
                |b| format!("{} MiB resident", mib(b)),
            );
            format!(
                "{resident} (engine {} MiB, ring {} MiB), {} history lines",
                mib(s.engine_bytes),
                mib(s.ring_bytes),
                s.history_lines
            )
        }
        Nullable::Null | Nullable::Absent => "memory not reported".to_owned(),
    };
    Some(format!(
        "  {}: pid {pid}, {memory} ({socket})",
        h.terminal_id
    ))
}

/// A cap as people read it: `50% (31.0 GiB)`, `0 (none)`, or `infinity (no cap)`.
fn cap(c: &MemoryCap) -> String {
    let size = match c.bytes {
        None => "no cap".to_owned(),
        Some(0) => "none".to_owned(),
        Some(b) => format!("{} GiB", gib(b)),
    };
    format!("{} ({size})", c.asked)
}

/// Whether new holder terminals start in a scope of their own, with what caps, and which
/// terminals run outside one.
fn containment_lines(c: &Containment, holders: &[RunningHolder]) -> Vec<String> {
    let mut out = match c {
        Containment::Unchecked => vec![
            "containment: not checked yet (no holder terminal has started since the daemon did)"
                .to_owned(),
        ],
        Containment::Uncontained { why } => vec![
            format!("containment: none ({why})"),
            "  warning: one terminal's runaway memory can end every other terminal".to_owned(),
        ],
        Containment::Scoped {
            systemd,
            oom_policy,
            terminal,
            total,
            swap,
        } => {
            let mut lines = vec![format!(
                "containment: each holder terminal in a systemd scope of its own, at most {} each \
                 with {} of swap, and {} together",
                cap(terminal),
                cap(swap),
                cap(total)
            )];
            if !oom_policy {
                lines.push(format!(
                    "  note: systemd {systemd} predates OOMPolicy for scopes (253), so the kernel \
                     alone decides what dies past a cap"
                ));
            }
            lines
        }
    };
    let outside = holders
        .iter()
        .filter(|h| h.contained == Nullable::Value(false))
        .count();
    if outside > 0 {
        let which = if outside == 1 {
            "1 holder terminal runs".to_owned()
        } else {
            format!("{outside} holder terminals run")
        };
        let fix = match (c, outside) {
            (Containment::Scoped { .. }, 1) => "; close it and start it anew to contain it",
            (Containment::Scoped { .. }, _) => "; close them and start them anew to contain them",
            _ => "",
        };
        out.push(format!("  {which} outside a scope{fix}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bazhen_client::sha256::{hex, sha256};
    use bazhen_protocol::updates::NewerVersion;
    use std::path::PathBuf;

    /// The id is what `protocolId()` makes of the committed schema, hashed here by the Rust side's
    /// own reading of the contract: each `name\0content\0`, in name order.
    #[test]
    fn speaks_the_protocol_the_committed_schema_hashes_to() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/protocol/schema");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| {
                std::path::Path::new(n)
                    .extension()
                    .is_some_and(|e| e == "json")
            })
            .collect();
        names.sort();
        let mut text = Vec::new();
        for name in &names {
            text.extend_from_slice(name.as_bytes());
            text.push(0);
            text.extend_from_slice(&std::fs::read(dir.join(name)).unwrap());
            text.push(0);
        }
        assert!(names.iter().any(|n| n == "semantics.json"), "{names:?}");
        assert_eq!(hex(&sha256(&text)), id::protocol_id());
    }

    #[test]
    fn says_on_a_mac_that_the_desktop_app_shows_notifications_whatever_the_daemon_says() {
        let said = |macos| {
            [true, false].map(|desktop| notifications_line(&Notifications { desktop }, macos))
        };
        assert_eq!(
            [said(true), said(false)],
            [
                ["desktop notifications: the desktop app shows them"; 2],
                ["desktop notifications: on", "desktop notifications: off"],
            ]
        );
    }

    #[test]
    fn warns_of_a_daemon_that_speaks_another_protocol() {
        let ours = build_lines("0.1.0", id::protocol_id(), ", running");
        let theirs = build_lines("0.1.0", &"f".repeat(64), "");
        assert_eq!(
            ours,
            [format!(
                "bazhen 0.1.0 (protocol {}), running",
                short_id(id::protocol_id())
            )]
        );
        assert_eq!(
            theirs,
            [
                "bazhen 0.1.0 (protocol ffffffffffff)".to_owned(),
                format!(
                    "  warning: this CLI speaks protocol {}; {ANOTHER_BUILD}",
                    short_id(id::protocol_id())
                ),
            ]
        );
    }

    fn cli(expected: Option<&str>, on_path: Option<&str>) -> AgentCli {
        AgentCli {
            expected: expected.map(str::to_owned),
            on_path: on_path.map(str::to_owned),
            restart: false,
        }
    }

    #[test]
    fn says_which_bazhen_agents_find_and_warns_of_another_build() {
        let same = agent_cli_lines(&cli(Some("/r/bazhen"), Some("/r/bazhen")), false);
        let unbuilt = agent_cli_lines(&cli(None, Some("/h/bazhen")), false);
        let other = agent_cli_lines(&cli(Some("/r/bazhen"), Some("/h/bazhen")), false);
        assert_eq!(same, ["agent CLI: /r/bazhen"]);
        assert_eq!(unbuilt, ["agent CLI: /h/bazhen"]);
        assert_eq!(
            other,
            [
                "agent CLI: /h/bazhen",
                "  warning: that is not the bazhen built with this daemon (/r/bazhen), so agents \
                 may speak another protocol; link /r/bazhen into a directory on the PATH agents \
                 start with"
            ]
        );
    }

    #[test]
    fn warns_when_the_path_agents_start_with_holds_no_bazhen() {
        let built = agent_cli_lines(&cli(Some("/r/bazhen"), None), false);
        let unbuilt = agent_cli_lines(&cli(None, None), false);
        assert_eq!(
            built,
            [
                "agent CLI: none",
                "  warning: no bazhen on the PATH agents start with, so they can't run it; link \
                 /r/bazhen into a directory on it"
            ]
        );
        assert_eq!(
            unbuilt[1],
            "  warning: no bazhen on the PATH agents start with, so they can't run it; run `make build`, \
             then link target/release/bazhen into a directory on it"
        );
    }

    #[test]
    fn warns_of_an_include_only_that_keeps_bazhen_socket_from_a_codex_agent_s_commands() {
        assert_eq!(command_socket_lines(None), Vec::<String>::new());
        assert_eq!(
            command_socket_lines(Some(CommandSocket::Passes)),
            Vec::<String>::new()
        );
        assert_eq!(
            command_socket_lines(Some(CommandSocket::ManagedConfig)),
            [
                "  warning: a managed_config.toml sets a Codex shell_environment_policy that drops \
                 BAZHEN_SOCKET, which Bazhen leaves as it is, so a Codex agent's `bazhen` calls \
                 reach the default home's daemon, not necessarily this one. That is Codex's config \
                 outside any project: a project's own .codex/config.toml can change it for agents \
                 started there"
            ]
        );
        assert_eq!(
            command_socket_lines(Some(CommandSocket::Unread)),
            [
                "  warning: Codex didn't say what its shell_environment_policy is, so whether a \
                 Codex agent's commands get BAZHEN_SOCKET is unknown, and an agent started now \
                 gets it only where nothing in that policy drops it"
            ]
        );
    }

    #[test]
    fn warns_of_a_socket_the_open_file_limit_leaves_fewer_connections_than_the_most() {
        let socket = |serves, open_files| SocketConnections {
            serves,
            most: 1024,
            open_files,
        };
        assert_eq!(
            [
                socket_lines(&socket(1024, None)),
                socket_lines(&socket(1024, Some(4096))),
                socket_lines(&socket(64, Some(512))),
                socket_lines(&socket(64, None)),
            ],
            [
                vec!["socket: serves 1024 connections at once (of 1024)".to_owned()],
                vec!["socket: serves 1024 connections at once (of 1024)".to_owned()],
                vec![
                    "socket: serves 64 connections at once (of 1024)".to_owned(),
                    "  warning: the daemon's open-file limit is 512, as far as its hard limit let \
                     it raise it, which leaves the socket 64 connections; raise the hard limit \
                     (ulimit -Hn where it starts, LimitNOFILE under systemd, launchd's maxfiles on \
                     macOS) and restart it for up to 1024"
                        .to_owned()
                ],
                vec!["socket: serves 64 connections at once (of 1024)".to_owned()],
            ]
        );
    }

    #[test]
    fn says_a_login_shells_rc_may_change_the_path() {
        let lines = agent_cli_lines(&cli(Some("/r/bazhen"), None), true);
        assert!(
            lines[1].ends_with(
                "on it (agents.shell = login: a PATH its rc adds is not in the one captured, so this may be wrong)"
            ),
            "{lines:?}"
        );
    }

    #[test]
    fn says_what_the_daily_look_came_to_and_how_the_person_updates() {
        let updates =
            |looking, looked: bool, failed: Option<&str>, newer: Option<Option<&str>>| Updates {
                looking,
                looked_at: looked.then(|| "2027-02-15T12:00:00.000Z".to_owned()),
                failed: failed.map(str::to_owned),
                newer: newer.map(|command| NewerVersion {
                    version: "0.3.0".to_owned(),
                    command: command.map(str::to_owned),
                    page: "https://example.com/v0.3.0".to_owned(),
                }),
            };
        let at = local("2027-02-15T12:00:00.000Z", "%Y-%m-%d %H:%M");
        let said = |updates: &Updates, reader| updates_lines(updates, "0.2.0", reader).join("\n");
        let to_person = |updates: Updates| said(&updates, Reader::Person);
        assert_eq!(
            [
                to_person(updates(Looking::Never, false, None, None)),
                to_person(updates(Looking::Off, true, None, None)),
                to_person(updates(Looking::On, false, None, None)),
                to_person(updates(Looking::On, true, None, None)),
                to_person(updates(Looking::On, true, Some("it took too long"), None)),
            ],
            [
                String::new(),
                "updates: off, in Settings".to_owned(),
                "updates: not looked yet".to_owned(),
                format!("updates: nothing newer (looked {at})"),
                format!("updates: the look of {at} failed: it took too long"),
            ]
        );
        let brew = updates(Looking::On, true, None, Some(Some("brew upgrade bazhen")));
        let failed = updates(Looking::On, true, Some("it took too long"), Some(None));
        let head = "updates: 0.3.0 is here, this is 0.2.0";
        assert_eq!(
            [
                said(&brew, Reader::Person),
                said(&brew, Reader::Agent),
                said(&failed, Reader::Person),
            ],
            [
                format!("{head}\n  to update: `brew upgrade bazhen`, then `bazhen restart`"),
                format!("{head}\n  Only the person can do that: ask them."),
                format!(
                    "updates: the look of {at} failed: it took too long\n{head}\n  to update: \
                     https://example.com/v0.3.0"
                ),
            ]
        );
    }

    #[test]
    fn says_to_restart_where_what_is_installed_is_another_build_than_the_daemon() {
        let updated = AgentCli {
            restart: true,
            ..cli(None, Some("/new/bazhen"))
        };
        let [person, agent] = [Reader::Person, Reader::Agent]
            .map(|reader| other_build_lines(&updated, reader).join("\n"));
        assert!(person.starts_with("agent CLI: /new/bazhen\n"), "{person}");
        assert!(
            person.ends_with("restart Bazhen: `bazhen restart`"),
            "{person}"
        );
        assert!(
            agent.ends_with("Only the person can do that: ask them") && !agent.contains('`'),
            "{agent}"
        );
    }
}
