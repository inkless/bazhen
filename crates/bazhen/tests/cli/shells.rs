//! `bazhen shells`: list what is open, open one where it is asked for, and close the one a name
//! or id names at its generation, never guessing between two of one name.

use bazhen::bazhen_protocol::{agents, shells};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, OTHER, agent, ago, shell, snapshot};
use crate::support::{KEY, Ran, Res, Scene, masked};

const SH1: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c71";
const SH2: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c72";
const SH3: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c73";
const SH4: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c74";

fn close(id: &str) -> String {
    format!("POST /v1/shells/{id}/close")
}

/// The daemon holding `shells` beside the reviewer, and answering a shell's close with
/// `event_ids`.
fn holding(s: &Scene, shells: &[Value], event_ids: &[u64]) -> Res<()> {
    let reviewer = agent(AGENT, "reviewer", json!({ "generation": 2 }));
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "agents": [reviewer], "shells": shells })),
    )?;
    for sh in shells {
        let id = sh
            .get("id")
            .and_then(Value::as_str)
            .ok_or("a shell without an id")?;
        s.daemon.answer::<shells::ShellCommandResponse>(
            &close(id),
            json!({ "terminalId": id, "eventIds": event_ids }),
        )?;
    }
    Ok(())
}

fn opened(s: &Scene) -> Res<()> {
    s.daemon.answer::<shells::ShellCommandResponse>(
        "POST /v1/shells",
        json!({ "terminalId": SH3, "eventIds": [5] }),
    )?;
    Ok(())
}

/// The paths of the POSTs the CLI sent, in order.
fn posted(s: &Scene) -> Vec<String> {
    s.daemon
        .received()
        .into_iter()
        .filter(|r| r.method == "POST")
        .map(|r| r.path)
        .collect()
}

fn ok(stdout: String) -> Ran {
    Ran {
        code: 0,
        stdout,
        stderr: String::new(),
    }
}

fn failed(stderr: String) -> Ran {
    Ran {
        code: 1,
        stdout: String::new(),
        stderr,
    }
}

#[test]
fn list_shows_each_open_shell_with_the_agent_beside_it_and_what_runs_and_all_of_them_with_all()
-> Res<()> {
    let s = Scene::new()?;
    let build = shell(
        SH1,
        json!({
            "name": "build", "linkedAgentId": AGENT, "foreground": { "command": "vim", "since": ago(30) },
        }),
    );
    let plain = shell(SH2, json!({ "cwd": "/tmp" }));
    let gone = shell(SH3, json!({ "name": "old", "state": "closed" }));
    let failed = shell(SH4, json!({ "state": "failed" }));
    holding(
        &s,
        &[build.clone(), plain.clone(), gone.clone(), failed],
        &[9],
    )?;
    let open = s.bazhen(&["shells", "list"])?;
    let all = s.bazhen(&["shells", "list", "--all"])?;
    let json_open: Value = serde_json::from_str(&s.bazhen(&["shells", "list", "--json"])?.stdout)?;
    assert_eq!(
        open,
        ok(format!(
            "build  {SH1}  running  beside reviewer  vim  /work\n{SH2}  running  /tmp\n"
        ))
    );
    assert!(
        all.stdout.ends_with(&format!(
            "old  {SH3}  closed  /work\n{SH4}  failed  /work\n"
        )),
        "{}",
        all.stdout
    );
    assert_eq!(json_open, json!([build, plain]));
    let all_json: Value =
        serde_json::from_str(&s.bazhen(&["shells", "list", "--all", "--json"])?.stdout)?;
    assert_eq!(all_json.as_array().map(Vec::len), Some(4));
    assert_eq!(all_json[2], gone);
    Ok(())
}

#[test]
fn list_names_an_unnamed_agent_by_its_id_and_says_when_no_shell_is_open() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "agents": [agent(OTHER, "", json!({}))], "shells": [shell(SH1, json!({ "linkedAgentId": OTHER }))] })),
    )?;
    let beside = s.bazhen(&["shells", "list"])?;
    holding(&s, &[shell(SH3, json!({ "state": "closed" }))], &[9])?;
    let none = s.bazhen(&["shells", "list"])?;
    assert_eq!(
        [beside.stdout, none.stdout],
        [
            format!("{SH1}  running  beside {OTHER}  /work\n"),
            "no shells\n".into()
        ]
    );
    Ok(())
}

#[test]
fn open_opens_where_it_runs_in_dir_made_absolute_or_under_tilde_for_the_daemon() -> Res<()> {
    let s = Scene::new()?;
    opened(&s)?;
    let here = s.bazhen(&["shells", "open"])?;
    s.bazhen(&["shells", "open", "--dir", "sub/../app"])?;
    s.bazhen(&["shells", "open", "--dir", "~/app"])?;
    let json: Value = serde_json::from_str(&s.bazhen(&["shells", "open", "--json"])?.stdout)?;
    assert_eq!(here, ok(format!("opened {SH3}\n")));
    assert_eq!(json, json!({ "terminalId": SH3, "eventIds": [5] }));
    let dir = s.dir.display().to_string();
    let bodies: Vec<Value> = s
        .daemon
        .calls("POST /v1/shells")
        .iter()
        .filter_map(|r| r.body.as_ref())
        .map(masked)
        .collect();
    assert_eq!(
        bodies[..3],
        [
            json!({ "idempotencyKey": KEY, "cwd": dir }),
            json!({ "idempotencyKey": KEY, "cwd": format!("{dir}/app") }),
            json!({ "idempotencyKey": KEY, "cwd": "~/app" }),
        ]
    );
    Ok(())
}

#[test]
fn open_beside_an_agent_takes_its_name_in_any_case_and_no_dir() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[], &[9])?;
    opened(&s)?;
    let beside = s.bazhen(&["shells", "open", "REVIEWER"])?;
    let both = s.bazhen(&["shells", "open", "reviewer", "--dir", "/tmp"])?;
    let missing = s.bazhen(&["shells", "open", "nobody"])?;
    assert_eq!(
        beside,
        ok(format!("opened {SH3} beside reviewer ({AGENT})\n"))
    );
    assert_eq!(
        masked(&s.daemon.body("POST /v1/shells", 0)?),
        json!({ "idempotencyKey": KEY, "linkedAgentId": AGENT })
    );
    assert_eq!(both.code, 2);
    assert!(
        both.stderr
            .starts_with("a shell beside an agent opens in its directory, so takes no --dir\n"),
        "{}",
        both.stderr
    );
    assert_eq!(missing, failed("the daemon has no agent nobody\n".into()));
    assert_eq!(s.daemon.calls("POST /v1/shells").len(), 1);
    Ok(())
}

#[test]
fn close_closes_the_shell_named_or_given_by_id_at_its_generation_as_the_switches_ask() -> Res<()> {
    let s = Scene::new()?;
    holding(
        &s,
        &[
            shell(SH1, json!({ "name": "build", "generation": 4 })),
            shell(SH2, json!({ "generation": 7 })),
        ],
        &[9],
    )?;
    let by_name = s.bazhen(&["shells", "close", "build"])?;
    let by_id = s.bazhen(&["shells", "close", SH2])?;
    s.bazhen(&["shells", "close", SH2, "--confirm-busy"])?;
    s.bazhen(&["shells", "close", SH2, "--force"])?;
    assert_eq!(
        [by_name, by_id],
        [
            ok(format!("closed build ({SH1})\n")),
            ok(format!("closed {SH2}\n"))
        ]
    );
    let sent: Vec<(String, Value)> = s
        .daemon
        .received()
        .into_iter()
        .filter(|r| r.method == "POST")
        .map(|r| (r.path, masked(&r.body.unwrap_or_default())))
        .collect();
    let at = |id: &str, body: Value| (format!("/v1/shells/{id}/close"), body);
    assert_eq!(
        sent,
        [
            at(SH1, json!({ "idempotencyKey": KEY, "generation": 4 })),
            at(SH2, json!({ "idempotencyKey": KEY, "generation": 7 })),
            at(
                SH2,
                json!({ "idempotencyKey": KEY, "generation": 7, "confirmBusy": true })
            ),
            at(
                SH2,
                json!({ "idempotencyKey": KEY, "generation": 7, "force": true })
            ),
        ]
    );
    Ok(())
}

#[test]
fn close_takes_a_name_in_any_case_only_one_open_shell_has() -> Res<()> {
    let s = Scene::new()?;
    holding(
        &s,
        &[
            shell(SH1, json!({ "name": "build", "state": "closed" })),
            shell(SH2, json!({ "name": "build" })),
            shell(SH3, json!({ "name": "logs" })),
            shell(SH4, json!({ "name": "Logs" })),
        ],
        &[9],
    )?;
    let folded = s.bazhen(&["shells", "close", "BUILD"])?;
    let two = s.bazhen(&["shells", "close", "logs"])?;
    let none = s.bazhen(&["shells", "close", "docs"])?;
    assert_eq!(folded.stdout, format!("closed build ({SH2})\n"));
    assert_eq!(
        two,
        failed(format!(
            "2 open shells are named logs: name one by its id, {SH3} or {SH4}\n"
        ))
    );
    assert_eq!(none, failed("the daemon has no open shell docs\n".into()));
    assert_eq!(posted(&s), [format!("/v1/shells/{SH2}/close")]);
    Ok(())
}

#[test]
fn close_prints_the_daemons_refusal_as_it_said_it_and_how_to_close_a_busy_shell_anyway() -> Res<()>
{
    let s = Scene::new()?;
    holding(&s, &[shell(SH1, json!({}))], &[9])?;
    let path = format!("/v1/shells/{SH1}/close");
    let busy = r#"{"error":"busy","message":"vim is running in the shell; close anyway to end it","busy":[{"terminalId":"term_0190c3b2a1d47a3b8c1d2e3f4a5b6c71","program":"vim"}]}"#;
    s.daemon
        .fail(&close(SH1), 409, serde_json::from_str(busy)?)?;
    let plain = s.bazhen(&["shells", "close", SH1])?;
    let confirmed = s.bazhen(&["shells", "close", SH1, "--confirm-busy"])?;
    let refusal = format!("{path}: HTTP 409: {busy}\n");
    assert_eq!(
        [plain, confirmed],
        [
            failed(format!(
                "{refusal}close again with --confirm-busy to end what runs\n"
            )),
            failed(refusal)
        ]
    );
    let forbidden = r#"{"error":"forbidden","message":"an agent can't close a shell"}"#;
    s.daemon
        .fail(&close(SH1), 403, serde_json::from_str(forbidden)?)?;
    let agent = s.bazhen_with(&["shells", "close", SH1], &[("BAZHEN_AGENT_ID", OTHER)])?;
    assert_eq!(agent, failed(format!("{path}: HTTP 403: {forbidden}\n")));
    Ok(())
}

#[test]
fn close_says_when_there_was_nothing_to_do_and_prints_the_answer_with_json() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[shell(SH1, json!({ "name": "build" }))], &[])?;
    let json: Value = serde_json::from_str(&s.bazhen(&["shells", "close", SH1, "--json"])?.stdout)?;
    let plain = s.bazhen(&["shells", "close", SH1])?;
    assert_eq!(json, json!({ "terminalId": SH1, "eventIds": [] }));
    assert_eq!(plain.stdout, format!("build ({SH1}): nothing to do\n"));
    Ok(())
}

/// Each is a usage error, exit 2, said before anything reaches the daemon.
#[test]
fn refuses_an_unknown_verb_another_verbs_option_or_a_word_too_many_as_usage() -> Res<()> {
    let s = Scene::new()?;
    let refused: &[(&[&str], &str)] = &[
        (&["shells", "restart", SH1], "shells has no verb restart"),
        (
            &["shells", "list", "--force"],
            "shells list takes no --force",
        ),
        (
            &["shells", "open", "--confirm-busy"],
            "shells open takes no --confirm-busy",
        ),
        (
            &["shells", "close", SH1, "--dir", "/tmp"],
            "shells close takes no --dir",
        ),
        (&["shells", "list", "all"], "shells list takes no all"),
        (
            &["shells", "close", SH1, SH2],
            "shells close takes no term_0190c3b2a1d47a3b8c1d2e3f4a5b6c72",
        ),
        (&["shells", "close"], "missing the shell"),
    ];
    for (argv, says) in refused {
        let ran = s.bazhen(argv)?;
        assert_eq!(ran.code, 2, "{argv:?}");
        assert_eq!(ran.stderr.lines().next(), Some(*says), "{argv:?}");
    }
    let verb = s.bazhen(&["shells", "restart", SH1])?;
    assert!(
        verb.stderr
            .contains("  bazhen shells close <shell> [--confirm-busy] [--force]"),
        "{}",
        verb.stderr
    );
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

#[test]
fn exits_3_saying_how_to_start_bazhen_when_no_daemon_answers() -> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.stop();
    assert_eq!(
        s.bazhen(&["shells", "list"])?,
        Ran {
            code: 3,
            stdout: String::new(),
            stderr: "bazhen is not running; start it with `bazhen start`\n".into(),
        }
    );
    Ok(())
}

fn unfinished(said: &str) -> Ran {
    Ran {
        code: 5,
        stdout: String::new(),
        stderr: format!("{said}\n"),
    }
}

#[test]
fn close_says_a_close_that_stands_in_the_daemons_words_alone() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[shell(SH1, json!({}))], &[9])?;
    let stays = "could not reach it. It stays closing.";
    s.daemon.fail(
        &close(SH1),
        503,
        json!({ "error": "unavailable", "message": stays, "closing": "It goes on." }),
    )?;
    assert_eq!(s.bazhen(&["shells", "close", SH1])?, unfinished(stays));
    Ok(())
}

#[test]
fn close_waits_as_long_as_the_shell_may_take_and_says_where_one_never_answered_stands() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[shell(SH1, json!({}))], &[9])?;
    s.daemon.answer_late::<shells::ShellCommandResponse>(
        &close(SH1),
        std::time::Duration::from_secs(6),
        json!({ "terminalId": SH1, "eventIds": [9] }),
    )?;
    let late = s.bazhen(&["shells", "close", SH1])?;
    let mut ran = Vec::new();
    for state in ["closing", "running", "closed"] {
        s.daemon
            .answer_after_cutting::<shells::ShellCommandResponse>(
                &close(SH1),
                json!({ "terminalId": SH1, "eventIds": [9] }),
            )?;
        s.daemon.answer_each::<agents::StateSnapshot>(
            "GET /v1/state",
            vec![
                snapshot(json!({ "shells": [shell(SH1, json!({}))] })),
                snapshot(json!({ "shells": [shell(SH1, json!({ "state": state }))] })),
            ],
        )?;
        ran.push(s.bazhen(&["shells", "close", SH1])?);
    }
    let closed = ok(format!("closed {SH1}\n"));
    assert_eq!(late, closed);
    assert_eq!(
        ran,
        [
            unfinished(&format!(
                "{SH1} is still closing. Bazhen finishes the close by itself once the terminal \
                 answers. To wait for it: bazhen shells wait {SH1} ended"
            )),
            unfinished(&format!(
                "Bazhen hasn't answered yet, and may still close {SH1}. bazhen shells shows where \
                 it stands."
            )),
            closed,
        ]
    );
    Ok(())
}
