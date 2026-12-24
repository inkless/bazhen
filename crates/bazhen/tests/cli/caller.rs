//! Who is asking: on every call the CLI makes, the agent it runs in, that agent's token as proof,
//! and the paired device, each only when there is one to send, and only as a header can carry it.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::thread;
use std::time::Duration;

use bazhen::bazhen_protocol::{agents, daemon, mail, notices, roles, tasks, waits};
use serde_json::json;

use crate::support::fixtures::{
    AGENT, MSG, OTHER, TASK, agent, assigned, detail, doctor, health, snapshot, task,
};
use crate::support::{FakeDaemon, Ran, Res, Scene};

const TOKEN: &str = "tttttttttttttttttttttttttttttttttttttttttt_";
const DEV: &str = "dev_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const NTC: &str = "ntc_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const ASGN: &str = "asgn_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const AT: &str = "2026-11-16T12:00:00.000Z";

type Set = fn(&FakeDaemon) -> Res<()>;

fn state(d: &FakeDaemon) -> Res<()> {
    d.answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})))?;
    Ok(())
}

fn healthy(d: &FakeDaemon) -> Res<()> {
    d.answer::<daemon::HealthResponse>("GET /v1/health", health(json!({})))?;
    Ok(())
}

fn task_done(d: &FakeDaemon) -> Res<()> {
    d.answer::<tasks::TaskCommandResponse>(
        &format!("POST /v1/tasks/{TASK}/finish"),
        json!({ "eventIds": [1] }),
    )?;
    Ok(())
}

fn created(d: &FakeDaemon, route: &str) -> Res<()> {
    d.answer::<tasks::CreateTaskResponse>(
        route,
        json!({ "taskId": TASK, "assignmentId": null, "eventIds": [1] }),
    )?;
    Ok(())
}

fn sent(d: &FakeDaemon) -> Res<()> {
    d.answer::<mail::SendMessageResponse>(
        &format!("POST /v1/agents/{OTHER}/messages"),
        json!({ "messageId": MSG, "eventIds": [1] }),
    )?;
    Ok(())
}

/// Each verb that calls the daemon, and the routes it needs answered. `stop` has the daemon
/// stop once told to, as `bazhen stop` waits for.
const VERBS: &[(&[&str], Set)] = &[
    (&["status"], |d| {
        healthy(d)?;
        state(d)
    }),
    (&["doctor"], |d| {
        healthy(d)?;
        d.answer::<daemon::DoctorResponse>("GET /v1/daemon/doctor", doctor(json!({})))?;
        Ok(())
    }),
    (&["stop"], |d| {
        healthy(d)?;
        d.answer::<daemon::StopResponse>("POST /v1/daemon/stop", json!({}))?;
        Ok(())
    }),
    (&["env", "refresh"], |d| {
        d.answer::<daemon::EnvRefreshResponse>(
            "POST /v1/daemon/env",
            json!({ "capturedAt": "t", "kept": 1, "removed": {}, "refused": [], "unchanged": [] }),
        )?;
        Ok(())
    }),
    (&["devices", "pair"], |d| {
        d.answer::<notices::PairingCodeResponse>(
            "POST /v1/pairing/codes",
            json!({ "code": "ABCD2345", "expiresAt": AT, "origins": [] }),
        )?;
        Ok(())
    }),
    (&["devices"], |d| {
        d.answer::<notices::DevicesResponse>("GET /v1/devices", json!({ "devices": [] }))?;
        state(d)
    }),
    (&["devices", "revoke", DEV], |d| {
        d.answer::<notices::RevokeDeviceResponse>(
            &format!("POST /v1/devices/{DEV}/revoke"),
            json!({}),
        )?;
        Ok(())
    }),
    (&["devices", "dismiss", DEV], |d| {
        let notice = json!({
            "id": NTC, "kind": "device_paired", "state": "open", "closeReason": null, "summary": "s",
            "openedAt": AT, "device": { "id": DEV, "name": "p", "origin": "o", "address": null },
            "actions": ["dismiss"], "closedBy": null, "closedFrom": null,
        });
        d.answer::<agents::StateSnapshot>(
            "GET /v1/state",
            snapshot(json!({ "notices": [notice] })),
        )?;
        d.answer::<notices::DismissNoticeResponse>(
            &format!("POST /v1/notices/{NTC}/dismiss"),
            json!({ "eventIds": [1] }),
        )?;
        Ok(())
    }),
    (&["tasks", "list", "--all"], state),
    (&["tasks", "assign", TASK, OTHER], |d| {
        d.answer::<tasks::AssignTaskResponse>(
            &format!("POST /v1/tasks/{TASK}/assign"),
            json!({ "assignmentId": ASGN, "eventIds": [1] }),
        )?;
        Ok(())
    }),
    (&["agents", "send", OTHER, "hi", "--wait"], |d| {
        sent(d)?;
        d.takes(Some(AGENT))?;
        d.answer::<mail::WaitMessagesResponse>(
            "POST /v1/messages/wait",
            json!({ "messages": [{ "id": MSG, "agentId": OTHER, "state": "seen" }] }),
        )?;
        Ok(())
    }),
    (&["agents", "--json"], state),
    (&["roles"], |d| {
        d.answer::<roles::RolesResponse>(
            "GET /v1/roles",
            json!({ "roles": [], "problems": [], "notices": [] }),
        )?;
        Ok(())
    }),
    (&["agents", "rename", OTHER, "reviewer"], |d| {
        d.answer::<agents::AgentCommandResponse>(
            &format!("POST /v1/agents/{OTHER}/rename"),
            json!({ "agentId": OTHER, "eventIds": [1] }),
        )?;
        Ok(())
    }),
    (&["tasks", "create", "--title", "t", "--brief", "b"], |d| {
        created(d, "POST /v1/tasks")
    }),
    (&["tasks", "show", TASK], |d| {
        d.answer::<tasks::TaskDetail>(&format!("GET /v1/tasks/{TASK}"), detail(json!({})))?;
        state(d)
    }),
    (&["tasks", "unassign", TASK, ASGN], |d| {
        d.answer::<tasks::TaskCommandResponse>(
            &format!("POST /v1/tasks/{TASK}/unassign"),
            json!({ "eventIds": [1] }),
        )?;
        Ok(())
    }),
    (&["tasks", "done", TASK], task_done),
    (&["tasks", "cancel", TASK], task_done),
    (&["tasks", "note", TASK, "Tests pass."], |d| {
        d.answer::<tasks::TaskCommandResponse>(
            &format!("POST /v1/tasks/{TASK}/notes"),
            json!({ "eventIds": [1] }),
        )?;
        Ok(())
    }),
    (&["inbox", "escalate", "Pin it?"], |d| {
        d.answer::<tasks::EscalateResponse>(
            "POST /v1/escalations",
            json!({ "attentionId": "attn_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d" }),
        )?;
        Ok(())
    }),
    (&["inbox", "answer", "attn_1", "Yes."], |d| {
        d.answer::<tasks::TaskCommandResponse>(
            "POST /v1/escalations/attn_1/answer",
            json!({ "eventIds": [] }),
        )?;
        Ok(())
    }),
    (&["inbox", "pass", "attn_1", "me"], |d| {
        d.answer::<tasks::TaskCommandResponse>(
            "POST /v1/escalations/attn_1/pass",
            json!({ "eventIds": [] }),
        )?;
        Ok(())
    }),
    (
        &["tasks", "delegate", OTHER, "--title", "t", "--brief", "b"],
        |d| created(d, "POST /v1/tasks/delegate"),
    ),
    (&["agents", "send", OTHER, "hi"], sent),
    (&["tasks", "send", TASK, "hi"], |d| {
        d.answer::<tasks::BroadcastMessageResponse>(
            &format!("POST /v1/tasks/{TASK}/messages"),
            json!({ "sent": [{ "agentId": OTHER, "messageId": MSG }], "skipped": [], "eventIds": [1] }),
        )?;
        Ok(())
    }),
    (
        &["agents", "wait", AGENT, "running", "--timeout", "1"],
        |d| {
            d.answer::<agents::StateSnapshot>(
                "GET /v1/state",
                snapshot(json!({ "agents": [agent(AGENT, "a", json!({}))] })),
            )?;
            d.answer::<waits::WaitResponse>(
                "POST /v1/waits",
                json!({ "verdict": "met", "said": "a is running" }),
            )?;
            Ok(())
        },
    ),
];

/// Who each call named, proved and came from: the agent, its token, the device.
fn asking(d: &FakeDaemon) -> Vec<[Option<String>; 3]> {
    d.received()
        .iter()
        .map(|r| ["bazhen-agent-id", "bazhen-agent-token", "bazhen-device-id"].map(|h| r.header(h)))
        .collect()
}

/// Runs `argv` against a daemon set as `set` says, with `env`, and says who each call named.
fn run(argv: &[&str], set: Set, env: &[(&str, &str)]) -> Res<(Ran, Vec<[Option<String>; 3]>)> {
    let mut s = Scene::new()?;
    set(&s.daemon)?;
    let token = s.dir.join("token");
    fs::write(&token, format!("{TOKEN}\n"))?;
    let path = token.to_str().ok_or("path")?.to_owned();
    let env: Vec<(&str, &str)> = env
        .iter()
        .map(|&(k, v)| {
            (
                k,
                if v == "<token file>" {
                    path.as_str()
                } else {
                    v
                },
            )
        })
        .collect();
    let ran = if argv == ["stop"] {
        let mut run = s.start_with(argv, &env)?;
        s.daemon
            .until("a stop", |d| !d.calls("POST /v1/daemon/stop").is_empty())?;
        thread::sleep(Duration::from_millis(100));
        s.daemon.stop();
        run.ended()?
    } else {
        s.bazhen_with(argv, &env)?
    };
    Ok((ran, asking(&s.daemon)))
}

#[test]
fn names_the_agent_proves_it_with_its_token_and_names_the_device_on_every_call_of_each_verb()
-> Res<()> {
    let inside = [
        ("BAZHEN_AGENT_ID", AGENT),
        ("BAZHEN_DEVICE_ID", DEV),
        ("BAZHEN_AGENT_AUTH_FILE", "<token file>"),
    ];
    let named = [
        Some(AGENT.to_owned()),
        Some(TOKEN.to_owned()),
        Some(DEV.to_owned()),
    ];
    for (argv, set) in VERBS {
        let (ran, asked) = run(argv, *set, &inside)?;
        assert_eq!(ran.code, 0, "{argv:?}: {}", ran.stderr);
        assert!(!asked.is_empty(), "{argv:?} called nothing");
        assert_eq!(asked, vec![named.clone(); asked.len()], "{argv:?}");
    }
    Ok(())
}

#[test]
fn names_no_agent_or_device_on_any_call_of_each_verb_run_outside_both() -> Res<()> {
    for (argv, set) in VERBS {
        let (ran, asked) = run(argv, *set, &[])?;
        assert_eq!(ran.code, 0, "{argv:?}: {}", ran.stderr);
        assert_eq!(asked, vec![[None, None, None]; asked.len()], "{argv:?}");
    }
    Ok(())
}

#[test]
fn names_the_agent_proves_it_and_names_the_device_on_whoamis_calls() -> Res<()> {
    let s = Scene::new()?;
    s.daemon
        .takes(Some(AGENT))?
        .answer::<agents::StateSnapshot>(
            "GET /v1/state",
            snapshot(json!({
                "agents": [agent(AGENT, "dev-27", json!({}))],
                "tasks": [task(TASK, "t", json!({}))],
                "assignments": [assigned(TASK, AGENT, json!({}))],
            })),
        )?;
    let token = s.dir.join("token");
    fs::write(&token, TOKEN)?;
    let ran = s.bazhen_with(
        &["agents", "whoami"],
        &[
            ("BAZHEN_AGENT_ID", AGENT),
            ("BAZHEN_DEVICE_ID", DEV),
            ("BAZHEN_AGENT_AUTH_FILE", token.to_str().ok_or("path")?),
        ],
    )?;
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(s.daemon.routes(), ["GET /v1/caller", "GET /v1/state"]);
    let named = [
        Some(AGENT.to_owned()),
        Some(TOKEN.to_owned()),
        Some(DEV.to_owned()),
    ];
    assert_eq!(asking(&s.daemon), [named.clone(), named]);
    Ok(())
}

/// A file that holds no token, or more than one, proves nothing, and one it can't read is as
/// none: the CLI still runs, naming the agent alone.
#[test]
fn sends_no_token_from_a_file_that_holds_none_or_more_or_that_it_cant_read_and_still_runs()
-> Res<()> {
    let one_short = TOKEN.get(1..).ok_or("short")?.to_owned();
    let contents: &[(&str, Option<String>)] = &[
        ("no token", Some("not a token\n".into())),
        ("one character short", Some(one_short)),
        (
            "a header after it",
            Some(format!("{TOKEN}\r\nbazhen-agent-id: agent_x")),
        ),
        ("far larger than any token", Some("t".repeat(1 << 20))),
        (
            "more of the file after it",
            Some(format!("{TOKEN}\n{}", "x".repeat(100))),
        ),
        ("missing", None),
    ];
    for (name, content) in contents {
        let s = Scene::new()?;
        state(&s.daemon)?;
        let file = s.dir.join("token");
        if let Some(content) = content {
            fs::write(&file, content)?;
        }
        let ran = s.bazhen_with(
            &["tasks", "list", "--all"],
            &[
                ("BAZHEN_AGENT_ID", AGENT),
                ("BAZHEN_AGENT_AUTH_FILE", file.to_str().ok_or("path")?),
            ],
        )?;
        assert_eq!(ran.code, 0, "{name}: {}", ran.stderr);
        assert_eq!(
            asking(&s.daemon),
            [[Some(AGENT.to_owned()), None, None]],
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn sends_no_token_from_a_file_it_may_not_read_and_still_runs() -> Res<()> {
    // Root reads a file of mode 000.
    if rustix::process::getuid().is_root() {
        return Ok(());
    }
    let s = Scene::new()?;
    state(&s.daemon)?;
    let file = s.dir.join("token");
    fs::write(&file, TOKEN)?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000))?;
    let ran = s.bazhen_with(
        &["tasks", "list", "--all"],
        &[
            ("BAZHEN_AGENT_ID", AGENT),
            ("BAZHEN_AGENT_AUTH_FILE", file.to_str().ok_or("path")?),
        ],
    )?;
    assert_eq!(
        (ran.code, asking(&s.daemon)),
        (0, vec![[Some(AGENT.to_owned()), None, None]])
    );
    Ok(())
}

#[test]
fn refuses_an_agent_id_no_header_can_carry_and_names_an_empty_one_as_it_is() -> Res<()> {
    let s = Scene::new()?;
    state(&s.daemon)?;
    assert_eq!(
        s.bazhen_with(&["tasks", "list", "--all"], &[("BAZHEN_AGENT_ID", "agént")])?,
        Ran {
            code: 1,
            stdout: String::new(),
            stderr: "BAZHEN_AGENT_ID holds a character outside printable ASCII\n".into()
        }
    );
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    let empty = s.bazhen_with(&["tasks", "list", "--all"], &[("BAZHEN_AGENT_ID", "")])?;
    assert_eq!(empty.code, 0, "{}", empty.stderr);
    assert_eq!(asking(&s.daemon), [[Some(String::new()), None, None]]);
    Ok(())
}
