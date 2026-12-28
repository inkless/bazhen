//! `bazhen env refresh`, `bazhen devices` and `bazhen approver off`: the daemon's environment taken
//! again from this shell, the devices paired with the daemon, paired, listed and revoked,
//! and the approver switched off.

use bazhen::bazhen_protocol::{daemon, notices, programs};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, OTHER};
use crate::support::{Ran, Res, Scene};

const DEV: &str = "dev_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const DEV2: &str = "dev_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d";
const ENV: &str = "POST /v1/daemon/env";

fn refreshed(kept: u32, removed: &Value, refused: &[&str], unchanged: &[&str]) -> Value {
    json!({ "shell": "/bin/fish", "capturedAt": "t", "kept": kept, "removed": removed, "refused": refused, "unchanged": unchanged })
}

fn device(id: &str, name: &str, expires_at: &str, origin: Option<&str>) -> Value {
    json!({
        "id": id, "kind": "browser", "name": name, "pairedAt": "2026-11-01T00:00:00.000Z",
        "lastSeenAt": "2026-11-02T00:00:00.000Z", "expiresAt": expires_at,
        "origin": origin,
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
                 asked your login shell (/bin/fish), not this one: a variable set only here isn't in it\n  \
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
        "environment refreshed: 3 variables kept; removed: none\n  \
         asked your login shell (/bin/fish), not this one: a variable set only here isn't in it\n"
    );
    Ok(())
}

#[test]
fn env_refresh_says_in_the_daemons_words_alone_why_nothing_changed() -> Res<()> {
    let s = Scene::new()?;
    let why = "your login shell, /bin/fish, gave no environment: it ended without answering. Nothing changed";
    s.daemon
        .fail(ENV, 503, json!({ "error": "unavailable", "message": why }))?;
    assert_eq!(s.bazhen(&["env", "refresh"])?, refused(format!("{why}\n")));
    Ok(())
}

#[test]
fn devices_pair_shows_a_code_whose_bazhen_it_is_for_until_when_it_works_and_where_to_open()
-> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<notices::PairingCodeResponse>(
        "POST /v1/pairing/codes",
        json!({ "code": "ABCDE23456", "expiresAt": "2026-11-16T12:05:00.000Z", "origins": ["https://box.tail.ts.net"] }),
    )?;
    let ran = s.bazhen(&["devices", "pair"])?;
    let out: Vec<&str> = ran.stdout.lines().collect();
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(out.len(), 4, "{}", ran.stdout);
    assert_eq!(out[0], "pairing code: ABCDE-23456");
    let uname = std::process::Command::new("uname").arg("-n").output()?;
    let computer = String::from_utf8(uname.stdout)?;
    assert_eq!(
        out[1],
        format!(
            "it is for the Bazhen on {}, and for no other computer's",
            computer.trim()
        )
    );
    assert!(
        out[2].starts_with("enter it in the browser to pair; it works once, until ")
            && !out[2].ends_with("until "),
        "{}",
        out[2]
    );
    assert_eq!(out[3], "  open https://box.tail.ts.net");
    Ok(())
}

#[test]
fn devices_pair_calls_this_computer_what_its_person_named_it() -> Res<()> {
    let s = Scene::new()?;
    s.daemon
        .answer::<daemon::HealthResponse>(
            "GET /v1/health",
            json!({
                "status": "ok", "appVersion": "0.1.0", "protocolId": "p", "runtimes": [],
                "computerName": "Kitchen",
            }),
        )?
        .answer::<notices::PairingCodeResponse>(
            "POST /v1/pairing/codes",
            json!({ "code": "ABCDE23456", "expiresAt": "2026-11-16T12:05:00.000Z", "origins": [] }),
        )?;
    let ran = s.bazhen(&["devices", "pair"])?;
    assert_eq!(
        ran.stdout.lines().nth(1),
        Some("it is for the Bazhen on Kitchen, and for no other computer's"),
        "{ran:?}"
    );
    Ok(())
}

#[test]
fn devices_lists_each_with_where_it_paired_from_marking_an_expired_one_all_safe_to_print() -> Res<()>
{
    let s = Scene::new()?;
    let origin = Some("https://box\u{1b}[2J");
    s.daemon.answer::<notices::DevicesResponse>(
        "GET /v1/devices",
        json!({ "devices": [
            device(DEV, "\u{1b}[2Jphone\u{200b}", "2099-01-01T00:00:00.000Z", origin),
            device(DEV2, "old laptop", "2020-01-01T00:00:00.000Z", None),
        ], "thisDevice": null }),
    )?;
    let (paired, used) = (
        "paired 2026-11-01T00:00:00.000Z",
        "last used 2026-11-02T00:00:00.000Z",
    );
    assert_eq!(
        s.bazhen(&["devices"])?.stdout,
        format!(
            "{DEV}  ?[2Jphone?  {paired} from https://box?[2J, {used}\n\
             {DEV2}  old laptop  {paired}, {used} (expired)\n"
        )
    );
    s.daemon.answer::<notices::DevicesResponse>(
        "GET /v1/devices",
        json!({ "devices": [], "thisDevice": null }),
    )?;
    assert_eq!(
        s.bazhen(&["devices", "list"])?.stdout,
        "no paired devices; pair one with `bazhen devices pair`\n"
    );
    Ok(())
}

#[test]
fn devices_says_which_is_the_desktop_app_on_another_computer_which_never_expires() -> Res<()> {
    let s = Scene::new()?;
    let mut computer = device(DEV, "PC", "", None);
    computer["kind"] = json!("computer");
    computer["expiresAt"] = Value::Null;
    s.daemon.answer::<notices::DevicesResponse>(
        "GET /v1/devices",
        json!({ "devices": [computer], "thisDevice": null }),
    )?;
    assert_eq!(
        s.bazhen(&["devices"])?.stdout,
        format!(
            "{DEV}  PC (desktop app on another computer)  paired 2026-11-01T00:00:00.000Z, \
             last used 2026-11-02T00:00:00.000Z\n"
        )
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
    let computer = "Bazhen connects to another computer that is new or changed once you press Connect in Settings\n";
    assert_eq!(
        apply(&["computers.mac"], &[], &[])?,
        done(&format!("counts now: computers.mac\n{computer}"))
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
        (&["devices", "dismiss", DEV], "devices has no verb dismiss"),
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
