//! `bazhen env refresh`, `bazhen devices` and `bazhen approver off`: the daemon's environment taken
//! again from this shell, the devices paired with the daemon, paired, listed, revoked and dismissed,
//! and the approver switched off.

use bazhen::bazhen_protocol::{agents, daemon, notices, programs};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, OTHER, snapshot};
use crate::support::{KEY, Ran, Res, Scene, masked};

const DEV: &str = "dev_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const DEV2: &str = "dev_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d";
const NTC: &str = "ntc_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const ENV: &str = "POST /v1/daemon/env";

fn refreshed(kept: u32, removed: &Value, refused: &[&str], unchanged: &[&str]) -> Value {
    json!({ "capturedAt": "t", "kept": kept, "removed": removed, "refused": refused, "unchanged": unchanged })
}

fn device(id: &str, name: &str, expires_at: &str) -> Value {
    json!({
        "id": id, "name": name, "pairedAt": "2026-11-01T00:00:00.000Z",
        "lastSeenAt": "2026-11-02T00:00:00.000Z", "expiresAt": expires_at,
    })
}

fn notice(id: &str, device: &str, state: &str) -> Value {
    json!({
        "id": id, "kind": "device_paired", "state": state, "closeReason": null,
        "summary": "A device paired", "openedAt": "2026-11-01T00:00:00.000Z",
        "device": { "id": device, "name": "phone", "origin": "https://box.tail.ts.net", "address": null },
        "actions": ["dismiss"], "closedBy": null, "closedFrom": null,
    })
}

fn refused(stderr: String) -> Ran {
    Ran {
        code: 1,
        stdout: String::new(),
        stderr,
    }
}

#[test]
fn env_refresh_sends_this_shells_whole_environment_and_says_what_became_of_it() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<daemon::EnvRefreshResponse>(
        ENV,
        refreshed(12, &json!({ "secrets": 2 }), &["BAD=NAME"], &[AGENT, OTHER]),
    )?;
    let ran = s.bazhen_with(&["env", "refresh"], &[("FOO_TOKEN", "rotated")])?;
    assert_eq!(
        ran,
        Ran {
            code: 0,
            stdout: format!(
                "environment refreshed: 12 variables kept; removed: secrets 2\n  \
                 left as they were (no process's environment can carry them): BAD=NAME\n  \
                 2 running agents keep their environment until respawned:\n    {AGENT}\n    {OTHER}\n"
            ),
            stderr: String::new(),
        }
    );
    let env = s.daemon.body(ENV, 0)?;
    assert_eq!(env["env"]["FOO_TOKEN"], "rotated");
    assert_eq!(env["env"]["BAZHEN_HOME"], s.home.display().to_string());
    s.daemon
        .answer::<daemon::EnvRefreshResponse>(ENV, refreshed(3, &json!({}), &[], &[]))?;
    assert_eq!(
        s.bazhen(&["env", "refresh"])?.stdout,
        "environment refreshed: 3 variables kept; removed: none\n"
    );
    Ok(())
}

#[test]
fn devices_pair_shows_a_code_to_enter_until_when_it_works_and_where_to_open() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<notices::PairingCodeResponse>(
        "POST /v1/pairing/codes",
        json!({ "code": "ABCD2345", "expiresAt": "2026-11-16T12:05:00.000Z", "origins": ["https://box.tail.ts.net"] }),
    )?;
    let ran = s.bazhen(&["devices", "pair"])?;
    let out: Vec<&str> = ran.stdout.lines().collect();
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(out.len(), 3, "{}", ran.stdout);
    assert_eq!(out[0], "pairing code: ABCD-2345");
    assert!(
        out[1].starts_with("enter it in the browser to pair; it works once, until ")
            && !out[1].ends_with("until "),
        "{}",
        out[1]
    );
    assert_eq!(out[2], "  open https://box.tail.ts.net");
    Ok(())
}

#[test]
fn devices_lists_each_marking_an_expired_one_and_a_new_one_with_names_safe_to_print() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<notices::DevicesResponse>(
        "GET /v1/devices",
        json!({ "devices": [
            device(DEV, "\u{1b}[2Jphone\u{200b}", "2099-01-01T00:00:00.000Z"),
            device(DEV2, "old laptop", "2020-01-01T00:00:00.000Z"),
        ] }),
    )?;
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "notices": [notice(NTC, DEV, "open")] })),
    )?;
    let used = "paired 2026-11-01T00:00:00.000Z, last used 2026-11-02T00:00:00.000Z";
    assert_eq!(
        s.bazhen(&["devices"])?.stdout,
        format!(
            "{DEV}  ?[2Jphone?  {used} (new: `bazhen devices dismiss` once you know it)\n\
             {DEV2}  old laptop  {used} (expired)\n"
        )
    );
    s.daemon
        .answer::<notices::DevicesResponse>("GET /v1/devices", json!({ "devices": [] }))?;
    assert_eq!(
        s.bazhen(&["devices", "list"])?.stdout,
        "no paired devices; pair one with `bazhen devices pair`\n"
    );
    Ok(())
}

#[test]
fn devices_revoke_revokes_or_says_the_daemons_refusal() -> Res<()> {
    let s = Scene::new()?;
    let route = format!("POST /v1/devices/{DEV}/revoke");
    s.daemon
        .answer::<notices::RevokeDeviceResponse>(&route, json!({}))?;
    assert_eq!(
        s.bazhen(&["devices", "revoke", DEV])?,
        Ran {
            code: 0,
            stdout: format!("revoked {DEV}; its open views are closed\n"),
            stderr: String::new()
        }
    );
    let unknown = json!({ "error": "not_found", "message": format!("no device {DEV}") });
    s.daemon.fail(&route, 404, unknown.clone())?;
    assert_eq!(
        s.bazhen(&["devices", "revoke", DEV])?,
        refused(format!("/v1/devices/{DEV}/revoke: HTTP 404: {unknown}\n"))
    );
    Ok(())
}

#[test]
fn devices_dismiss_dismisses_a_devices_open_pairing_notice_and_fails_when_it_has_none() -> Res<()> {
    let s = Scene::new()?;
    let dismiss = format!("POST /v1/notices/{NTC}/dismiss");
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "notices": [
            notice(NTC, DEV, "open"),
            notice("ntc_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d", DEV2, "closed"),
        ] })),
    )?;
    s.daemon
        .answer::<notices::DismissNoticeResponse>(&dismiss, json!({ "eventIds": [4] }))?;
    assert_eq!(
        s.bazhen(&["devices", "dismiss", DEV])?,
        Ran {
            code: 0,
            stdout: format!("dismissed the pairing notice of {DEV}\n"),
            stderr: String::new()
        }
    );
    assert_eq!(
        masked(&s.daemon.body(&dismiss, 0)?),
        json!({ "idempotencyKey": KEY })
    );
    assert_eq!(
        s.bazhen(&["devices", "dismiss", DEV2])?,
        refused(format!("no open pairing notice for {DEV2}\n"))
    );
    assert_eq!(s.daemon.calls(&dismiss).len(), 1);
    Ok(())
}

#[test]
fn approver_off_switches_it_off_and_there_is_no_verb_to_switch_it_on() -> Res<()> {
    let s = Scene::new()?;
    let route = "POST /v1/approver";
    s.daemon
        .answer::<programs::SwitchApproverResponse>(route, json!({}))?;
    let on = s.bazhen(&["approver", "on"])?;
    assert_eq!(
        (on.code, on.stderr.as_str(), s.daemon.calls(route).len()),
        (
            2,
            "approver has no verb on\nusage: bazhen approver off\n",
            0
        )
    );
    assert_eq!(
        s.bazhen(&["approver", "off"])?,
        Ran {
            code: 0,
            stdout: "the automatic approver is off; permission requests come to you\n".to_owned(),
            stderr: String::new()
        }
    );
    assert_eq!(s.daemon.body(route, 0)?, json!({ "on": false }));
    Ok(())
}

#[test]
fn config_apply_says_what_counts_now_and_what_waits_or_what_is_wrong() -> Res<()> {
    let s = Scene::new()?;
    let apply = |applied: &[&str], after_restart: &[&str], mistakes: &[&str]| -> Res<Ran> {
        s.daemon.answer::<daemon::ApplyConfigResponse>(
            "POST /v1/config/apply",
            json!({ "applied": applied, "afterRestart": after_restart, "mistakes": mistakes }),
        )?;
        s.bazhen(&["config", "apply"])
    };
    let done = |stdout: &str| Ran {
        code: 0,
        stdout: stdout.to_owned(),
        stderr: String::new(),
    };
    let program = "a program runs as you last confirmed it until you confirm the change or press Stop in Settings\n";
    let launcher = "a launcher that changed starts nothing until you start it yourself\n";
    let waiting = "until that restart, such a launcher runs its old command, or nothing if it is new or its tool changed\n";
    assert_eq!(
        apply(
            &["memory.remind_at", "programs.notify"],
            &["daemon.port", "launchers.gate"],
            &[]
        )?,
        done(&format!(
            "counts now: memory.remind_at, programs.notify\n\
             counts after `bazhen stop`, then `bazhen start`: daemon.port, launchers.gate\n{program}{waiting}"
        ))
    );
    assert_eq!(
        apply(&["launchers.gate"], &[], &[])?,
        done(&format!("counts now: launchers.gate\n{launcher}"))
    );
    assert_eq!(
        apply(&["memory.remind_at"], &[], &[])?,
        done("counts now: memory.remind_at\n")
    );
    assert_eq!(
        apply(&[], &[], &[])?,
        done("nothing to change: Bazhen runs with config.toml as it is\n")
    );
    assert_eq!(
        apply(&[], &[], &["/c.toml:2: one", "/c.toml:3: two"])?,
        Ran {
            code: 1,
            stdout: "/c.toml:2: one\n/c.toml:3: two\n".to_owned(),
            stderr: "nothing changed: put that right, then run it again\n".to_owned()
        }
    );
    Ok(())
}

#[test]
fn refuses_env_and_devices_without_their_words_or_with_one_more_sending_nothing() -> Res<()> {
    let s = Scene::new()?;
    let cases: &[(&[&str], &str)] = &[
        (&["env"], "env needs a verb"),
        (&["devices", "revoke"], "usage: bazhen devices revoke <id>"),
        (
            &["devices", "dismiss"],
            "usage: bazhen devices dismiss <id>",
        ),
        (&["devices", "forget", DEV], "devices has no verb forget"),
    ];
    for (argv, says) in cases {
        let ran = s.bazhen(argv)?;
        assert_eq!(
            (ran.code, ran.stdout.as_str(), ran.stderr.lines().next()),
            (2, "", Some(*says)),
            "{argv:?}"
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
