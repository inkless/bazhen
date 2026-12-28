//! What `bazhen status` and `bazhen doctor` say of the daemon, as lines.

use bazhen_protocol::agents::{LaunchersResponse, typed};
use bazhen_protocol::daemon::{
    AgentCli, AgentShell, AskedShell, CapturedEnv, CommandSocket, Containment, DoctorResponse,
    EnvSource, Holder, HttpCallers, MemoryCap, NotificationPermission, Notifications, OriginsFrom,
    Refusing, RunningHolder, RuntimeHealthReport, RuntimeReportState, SocketConnections,
    StartedInside, StoreHealth, Terminals, ToolCalls, Web,
};
use bazhen_protocol::id;
use bazhen_protocol::nullable::Nullable;

use crate::call::ANOTHER_BUILD;

/// Whether desktop notifications are on, and on macOS, what keeps them from showing.
fn notification_lines(n: &Notifications, macos: bool) -> Vec<String> {
    let mut out = vec![format!(
        "desktop notifications: {}",
        if n.desktop { "on" } else { "off" }
    )];
    if !macos {
        return out;
    }
    let warning = match (&n.notifier, n.permission) {
        (None, _) => Some(
            "Bazhen.app is not built; run `make build-notify`, then restart the daemon, for \
             macOS notifications",
        ),
        (Some(_), Some(NotificationPermission::Denied)) => Some(
            "macOS doesn't allow them; turn on Allow notifications in System Settings → \
             Notifications → Bazhen",
        ),
        (Some(_), Some(NotificationPermission::NotDetermined)) => Some(
            "macOS hasn't asked whether Bazhen may notify you; allow it when the first \
             notification asks",
        ),
        (Some(_), None) if n.desktop => Some(
            "macOS's permission for Bazhen.app couldn't be read; rebuild it with \
             `make build-notify`",
        ),
        (Some(_), _) => None,
    };
    out.extend(warning.map(|warning| format!("  warning: {warning}")));
    out
}
use crate::fmt::{gib, mib, printable};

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
        "store: can't be read ({}); restart the daemon with `bazhen stop`, then `bazhen start`",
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

/// Everything `bazhen doctor` prints of `d`.
pub(crate) fn lines(d: &DoctorResponse, macos: bool) -> Vec<String> {
    let mut out = build_lines(&d.app_version, &d.protocol_id, "");
    for r in &d.runtimes {
        out.push(runtime_line(r));
    }
    out.push(format!("hook client: {}", d.hook_client.path));
    if d.hook_client.fallback {
        out.push(
            "  warning: bazhen-hook is not built; hooks use the slower curl script".to_owned(),
        );
    }
    out.extend(peer_reader_lines(&d.peer_reader));
    if let Some(cli) = &d.agent_cli {
        out.extend(agent_cli_lines(cli, d.agents.shell == AgentShell::Login));
    }
    out.extend(settings_lines(d));
    out.extend(d.launchers.iter().flat_map(launcher_lines));
    if let Some(codex) = &d.codex {
        let server = codex.daemon.as_ref().map_or_else(
            || "not connected yet".to_owned(),
            |v| format!("{v} (as last connected)"),
        );
        let cli = codex.cli.as_deref().unwrap_or("not found");
        out.push(format!("codex: app-server {server}, cli {cli}"));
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
        out.extend(web_lines(web));
    }
    if let Some(callers) = &d.http_callers {
        out.extend(http_callers_lines(callers));
    }
    if let Some(socket) = &d.socket {
        out.extend(socket_lines(socket));
    }
    if let Some(n) = &d.notifications {
        out.extend(notification_lines(n, macos));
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
    out.extend(environment_lines(&d.env));
    out
}

/// What agents start from: when and where it was taken, and what was removed, by count alone.
fn environment_lines(env: &CapturedEnv) -> Vec<String> {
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
        out.push(format!(
            "  warning: your login shell ({shell}) gave no environment: {why}, so agents get the one \
             of {whose} Bazhen was started in; once it answers, run bazhen env refresh"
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

/// The program the daemon reads its callers with, or a warning that there is none.
fn peer_reader_lines(reader: &Nullable<bazhen_protocol::daemon::PeerReader>) -> Vec<String> {
    match reader {
        Nullable::Null => vec![
            "peer reader: none".to_owned(),
            "  warning: the daemon can't read which process calls on its socket, so a call from \
             inside an agent that presents nothing passes as yours; make build builds \
             bazhen-peer, so this install is incomplete"
                .to_owned(),
        ],
        Nullable::Value(reader) => vec![format!("peer reader: {}", reader.path)],
        Nullable::Absent => vec![],
    }
}

/// Whether the daemon tells who calls it over loopback HTTP, and a warning when it can't: then it
/// refuses every HTTP caller, the web client included.
fn http_callers_lines(callers: &HttpCallers) -> Vec<String> {
    match callers {
        HttpCallers::Identified => vec!["HTTP callers: identified by their process".to_owned()],
        HttpCallers::Unidentified { why } => vec![
            "HTTP callers: unidentified".to_owned(),
            format!(
                "  warning: the daemon can't tell which process calls it over loopback HTTP \
                 ({why}), so it refuses every HTTP caller, the web client included"
            ),
        ],
    }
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

/// Each launcher `config.toml` names with the command it runs, and why any can't be used.
fn launcher_lines(listed: &LaunchersResponse) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(problem) = &listed.problem {
        out.push(format!("launchers: warning: {}", printable(problem)));
    }
    for launcher in &listed.launchers {
        let runs = launcher.harness.map_or_else(String::new, |harness| {
            let runs = printable(&typed(&launcher.command));
            format!(" starts {} as {runs}", harness.as_str())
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

/// The origins the daemon admits besides loopback, whether browsers must pair, and the risks.
fn web_lines(web: &Web) -> Vec<String> {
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
    match &web.app {
        Nullable::Null if let Some(why) = &web.app_refused => {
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
    let Some(pairing) = &web.pairing else {
        return out;
    };
    let mode = match pairing.mode {
        bazhen_protocol::daemon::PairingMode::Auto => "auto",
        bazhen_protocol::daemon::PairingMode::Always => "always",
    };
    if pairing.required {
        out.push(format!(
            "pairing: required on every origin (web.pairing = \"{mode}\"); `bazhen devices pair`"
        ));
        return out;
    }
    out.push(format!(
        "pairing: not required on loopback (web.pairing = \"{mode}\", no external origins); a \
         request a proxy forwards from another machine must still pair"
    ));
    out.push(
        "  warning: any local process or other user of this machine who can reach the daemon's \
         port on 127.0.0.1 controls the agents; set web.pairing = \"always\" on a shared machine"
            .to_owned(),
    );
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
    for holder in &h.holders {
        let named = match &holder.build {
            None => "an unknown build".to_owned(),
            Some(b) if Some(b) == h.build.as_ref() => b.clone(),
            Some(b) => format!("{b} (older build; restart to upgrade)"),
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
    out.extend(h.holders.iter().filter_map(holder_line));
    out
}

/// One holder: its process, its memory and its socket; none from a daemon that doesn't say.
fn holder_line(h: &RunningHolder) -> Option<String> {
    let socket = h.socket.as_deref()?;
    let Nullable::Value(pid) = h.holder_pid else {
        return Some(format!(
            "  {}: shares no protocol with this build; restart it ({socket})",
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
            (Containment::Scoped { .. }, 1) => "; restart it to contain it",
            (Containment::Scoped { .. }, _) => "; restart them to contain them",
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
    fn says_on_macos_what_keeps_notifications_from_showing() {
        let said = |desktop, notifier: Option<&str>, permission, macos| {
            let n = Notifications {
                desktop,
                notifier: notifier.map(str::to_owned),
                permission,
            };
            notification_lines(&n, macos)
        };
        let app = Some("/r/apps/notify-mac/dist/Bazhen.app");
        let warned = |warning: &str| ["desktop notifications: on".to_owned(), warning.to_owned()];
        let (allowed, denied, unasked) = (
            Some(NotificationPermission::Allowed),
            Some(NotificationPermission::Denied),
            Some(NotificationPermission::NotDetermined),
        );
        assert_eq!(
            said(true, app, allowed, true),
            ["desktop notifications: on"]
        );
        assert_eq!(
            said(true, Some("/usr/bin/notify-send"), None, false),
            ["desktop notifications: on"]
        );
        assert_eq!(said(false, app, None, true), ["desktop notifications: off"]);
        assert_eq!(
            said(false, app, denied, true),
            [
                "desktop notifications: off",
                "  warning: macOS doesn't allow them; turn on Allow notifications in System \
                 Settings → Notifications → Bazhen"
            ]
        );
        assert_eq!(
            said(true, app, unasked, true),
            warned(
                "  warning: macOS hasn't asked whether Bazhen may notify you; allow it when the \
                 first notification asks"
            )
        );
        assert_eq!(
            said(true, app, None, true),
            warned(
                "  warning: macOS's permission for Bazhen.app couldn't be read; rebuild it with \
                 `make build-notify`"
            )
        );
        assert_eq!(
            said(false, None, None, true),
            [
                "desktop notifications: off",
                "  warning: Bazhen.app is not built; run `make build-notify`, then restart the \
                 daemon, for macOS notifications"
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
    fn warns_when_the_daemon_cant_tell_who_calls_it_over_http() {
        assert_eq!(
            [
                http_callers_lines(&HttpCallers::Identified),
                http_callers_lines(&HttpCallers::Unidentified {
                    why: "/proc/net/tcp can't be read".to_owned()
                }),
            ],
            [
                vec!["HTTP callers: identified by their process".to_owned()],
                vec![
                    "HTTP callers: unidentified".to_owned(),
                    "  warning: the daemon can't tell which process calls it over loopback HTTP \
                     (/proc/net/tcp can't be read), so it refuses every HTTP caller, the web \
                     client included"
                        .to_owned()
                ],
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
}
