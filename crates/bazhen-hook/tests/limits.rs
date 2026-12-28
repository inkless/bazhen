//! How long a permission request waits for its answer, and a waiter for mail: the binary beside
//! the daemon and Claude Code, as the harness sets both, and the `sh` + `curl` script beside the
//! binary.

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use bazhen_harness::{
    AgentId, Harness, HarnessDeps, HarnessId, Held, IngestContext, LaunchRequest, Reply, Report,
    production,
};
use serde_json::Value;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/bazhen-hook.sh");
/// Writes its arguments down, and fails as `curl` does on a reply it refuses, which the script
/// doesn't ask again after.
const CURL: &str = "#!/bin/sh\nprintf '%s ' \"$@\" >\"$ASKED\"\nexit 8\n";

/// How long past the daemon's hold the waiter takes the mail held back meanwhile, at the least.
const WAITER_STAYS: Duration = Duration::from_mins(30);

/// A directory of the test's own, removed however the test ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An adapter's world with nothing in it.
fn nothing() -> HarnessDeps {
    HarnessDeps {
        new_session_id: Box::new(|| "s".to_owned()),
        hook_command: "bazhen-hook".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: "/home/u".to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: String::new(),
        real_path: Arc::new(|_| None),
        agent_cli: None,
    }
}

/// How long the daemon holds a permission request for the inbox.
fn held(claude: &dyn Harness) -> Option<Duration> {
    let payload = br#"{"hook_event_name":"PermissionRequest","session_id":"s","tool_name":"Bash","tool_input":{"command":"ls"}}"#;
    let report = Report::Hook {
        event: "PermissionRequest",
        payload,
    };
    let agent = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1")?;
    let context = IngestContext {
        agent: Some(&agent),
        ..IngestContext::default()
    };
    match claude.ingest(report, &context).reply {
        Reply::Hold(Held::Approval { wait_ms, .. }) => wait_ms.map(Duration::from_millis),
        _ => None,
    }
}

/// How long Claude Code waits on what it runs at `event` as `bazhen-hook <client>`, by the
/// settings it is started with.
fn killed(claude: &dyn Harness, event: &str, client: &str) -> Option<Duration> {
    let request = LaunchRequest::default();
    let mut launch = claude.launch(&request, None);
    let Poll::Ready(Ok(spec)) = launch
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    else {
        return None;
    };
    let settings = spec
        .argv
        .iter()
        .skip_while(|arg| *arg != "--settings")
        .nth(1)?;
    let settings: Value = serde_json::from_str(settings).ok()?;
    settings
        .pointer(&format!("/hooks/{event}/0/hooks"))?
        .as_array()?
        .iter()
        .find(|hook| {
            hook.get("command").and_then(Value::as_str) == Some(&format!("bazhen-hook {client}"))
        })?
        .get("timeout")?
        .as_u64()
        .map(Duration::from_secs)
}

#[test]
fn the_daemon_lets_a_permission_request_go_while_the_waiter_beside_it_and_its_client_still_wait() {
    let harnesses = production(nothing());
    let claude = harnesses.get(HarnessId::ClaudeCode).unwrap();
    let start = claude.hook_start_wait("PermissionRequest").unwrap();
    let held = held(claude).unwrap();
    let killed = killed(claude, "PermissionRequest", "PermissionRequest").unwrap();
    let (waiter, client) = (bazhen_hook::WAIT_DEADLINE, bazhen_hook::APPROVAL_DEADLINE);
    assert!(
        start + held + WAITER_STAYS < waiter && start + held < client && client < killed,
        "the daemon lets go after {start:?} and {held:?}, the waiter after {waiter:?}, the \
         client after {client:?}, and Claude Code after {killed:?}"
    );
}

#[test]
fn the_script_waits_on_a_permission_request_as_long_as_the_binary_does() {
    let dir = Scratch(std::env::temp_dir().join(format!("bz-hook-limits-{}", std::process::id())));
    fs::create_dir_all(&dir.0).unwrap();
    let curl = dir.0.join("curl");
    fs::write(&curl, CURL).unwrap();
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    let asked = dir.0.join("asked");
    let path = format!(
        "{}:{}",
        dir.0.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut script = Command::new(SCRIPT)
        .arg("PermissionRequest")
        .env_clear()
        .env("PATH", path)
        .env("ASKED", &asked)
        .env("BAZHEN_AGENT_ID", "agent_limits")
        .env("BAZHEN_SOCKET", dir.0.join("bazhen.sock"))
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    script.stdin.take().unwrap().write_all(b"{}").unwrap();
    script.wait().unwrap();
    let asked = fs::read_to_string(&asked).unwrap();
    let limit = bazhen_hook::APPROVAL_DEADLINE.as_secs();
    assert!(
        asked.contains(&format!("--max-time {limit} ")),
        "curl was given {asked:?}, not {limit} s"
    );
}

#[test]
fn an_idle_agents_waiter_takes_mail_for_weeks_and_ends_before_claude_code_kills_it() {
    let harnesses = production(nothing());
    let claude = harnesses.get(HarnessId::ClaudeCode).unwrap();
    let killed = killed(claude, "Stop", "wait").unwrap();
    let longest = Duration::from_millis(i32::MAX.unsigned_abs().into());
    let waiter = bazhen_hook::WAIT_DEADLINE;
    assert!(
        Duration::from_hours(21 * 24) <= waiter && waiter < killed && killed <= longest,
        "the waiter ends after {waiter:?} and Claude Code kills it after {killed:?}, where a \
         JavaScript timer counts {longest:?} at most"
    );
}
