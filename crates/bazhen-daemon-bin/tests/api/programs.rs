//! Programs `config.toml` names, as a paired phone confirms, tries and stops them, and the list of
//! who is asked, `answers.toml`, as it confirms and stops that.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::time::Duration;

use bazhen_protocol::agents::{ActivityValue, StateSnapshot};
use bazhen_protocol::notices::NoticeState;
use bazhen_protocol::programs::{
    ConfirmProgramRequest, ProgramOffer, SwitchApproverRequest, TryProgramResponse,
};
use bazhen_protocol::views::ViewResponse;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde::Serialize;

use crate::support::{Daemon, NO_WAY_OUT, Reply, Res, UP, wait_within};

const CONFIG: &str = "[programs.notify]\nfile = \"~/alert.sh\"\n";
const ONE: &str = "#!/bin/sh\necho one\n";
const TWO: &str = "#!/bin/sh\necho two\n";

/// Past the seconds a daemon that starts holds its first alert back.
const ALERTED: Duration = Duration::from_secs(30);

/// A daemon whose `config.toml` is `toml`, its home's `alert.sh` holding [`ONE`], and the cookie
/// of a phone paired with it.
fn named(toml: &str) -> Res<(Daemon, String)> {
    let mut daemon = Daemon::unstarted()?;
    daemon.write_config(toml)?;
    write(&daemon, ONE)?;
    daemon.restart()?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    Ok((daemon, phone))
}

/// Kills the daemon as a crash would, and starts it again on `toml`.
fn started_again(daemon: &mut Daemon, toml: &str) -> Res<()> {
    daemon.crash()?;
    daemon.write_config(toml)?;
    daemon.restart()
}

fn write(daemon: &Daemon, text: &str) -> Res<()> {
    Ok(fs::write(daemon.home.join("alert.sh"), text)?)
}

/// What `/v1/programs/notify/{verb}` answers the browser holding `cookie`.
fn ask(
    daemon: &Daemon,
    cookie: &str,
    method: &str,
    verb: &str,
    body: Option<&impl Serialize>,
) -> Res<Reply> {
    ask_of(daemon, cookie, method, &format!("notify/{verb}"), body)
}

/// What `/v1/programs/{path}` answers the browser holding `cookie`.
fn ask_of(
    daemon: &Daemon,
    cookie: &str,
    method: &str,
    path: &str,
    body: Option<&impl Serialize>,
) -> Res<Reply> {
    let url = daemon.url();
    let path = format!("/v1/programs/{path}");
    let headers = [("Origin", url.as_str()), ("cookie", cookie)];
    daemon.browser(method, &path, &headers, body)
}

fn post(daemon: &Daemon, cookie: &str, verb: &str) -> Res<Reply> {
    ask(daemon, cookie, "POST", verb, None::<&()>)
}

fn offer(daemon: &Daemon, cookie: &str) -> Res<ProgramOffer> {
    ask(daemon, cookie, "GET", "offer", None::<&()>)?.json()
}

/// The status of confirming what `digest` names.
fn confirm(daemon: &Daemon, cookie: &str, digest: &str) -> Res<u16> {
    let body = ConfirmProgramRequest {
        digest: digest.to_owned(),
    };
    Ok(ask(daemon, cookie, "POST", "confirm", Some(&body))?.status)
}

/// What trying it printed, or the status that refused.
fn tried(daemon: &Daemon, cookie: &str) -> Res<Result<String, u16>> {
    let reply = post(daemon, cookie, "try")?;
    if reply.status != 200 {
        return Ok(Err(reply.status));
    }
    Ok(Ok(reply.json::<TryProgramResponse>()?.stdout))
}

/// The state the `programs` view gives each program, by name.
fn states(daemon: &Daemon) -> Res<Vec<(String, String)>> {
    let read: ViewResponse = daemon
        .call("GET", "/v1/views/programs", None::<&()>)?
        .json()?;
    let text = |row: &serde_json::Map<String, serde_json::Value>, field: &str| {
        row.get(field)
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_owned()
    };
    Ok(read
        .body
        .lists()
        .get("programs")
        .into_iter()
        .flatten()
        .map(|row| (text(row, "id"), text(row, "state")))
        .collect())
}

fn state(name: &str, is: &str) -> (String, String) {
    (name.to_owned(), is.to_owned())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_only_the_copy_a_phone_confirmed_until_the_phone_confirms_the_edit() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let (daemon, phone) = named(CONFIG)?;
    let unconfirmed = (tried(&daemon, &phone)?, states(&daemon)?);
    let first = offer(&daemon, &phone)?;
    let confirmed = confirm(&daemon, &phone, &first.digest)?;
    let ran = tried(&daemon, &phone)?;
    write(&daemon, TWO)?;
    let edited = (tried(&daemon, &phone)?, states(&daemon)?);
    let stale = confirm(&daemon, &phone, &first.digest)?;
    let second = offer(&daemon, &phone)?;
    let confirmed_again = confirm(&daemon, &phone, &second.digest)?;
    assert_eq!(
        unconfirmed,
        (Err(409), vec![state("notify", "unconfirmed")])
    );
    assert_eq!((confirmed, ran), (204, Ok("one\n".to_owned())));
    assert_eq!(
        edited,
        (Ok("one\n".to_owned()), vec![state("notify", "changed")])
    );
    assert_eq!(stale, 409);
    assert_eq!(
        (
            second.now.text.as_str(),
            second.confirmed.map(|confirmed| confirmed.text).as_deref()
        ),
        (TWO, Some(ONE))
    );
    assert_eq!(
        (confirmed_again, tried(&daemon, &phone)?, states(&daemon)?),
        (
            204,
            Ok("two\n".to_owned()),
            vec![state("notify", "confirmed")]
        )
    );
    Ok(())
}

/// Applies `toml` as the config file, by the command a person or an agent runs.
fn applied(daemon: &Daemon, toml: &str) -> Res<(Option<i32>, String)> {
    daemon.write_config(toml)?;
    let ran = daemon.bazhen(&["config", "apply"])?;
    Ok((ran.code, ran.stdout))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_apply_runs_no_program_whose_entry_or_file_changed_until_the_phone_confirms_it() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let (daemon, phone) = named("")?;
    let count = |name: &str| {
        let unused = "a program runs as you last confirmed it until you confirm the change or press \
                      Stop in Settings";
        (Some(0), format!("counts now: {name}\n{unused}\n"))
    };
    assert_eq!(applied(&daemon, CONFIG)?, count("programs.notify"));
    assert_eq!(tried(&daemon, &phone)?, Err(409), "new, so not confirmed");
    let digest = offer(&daemon, &phone)?.digest;
    assert_eq!(confirm(&daemon, &phone, &digest)?, 204);
    assert_eq!(tried(&daemon, &phone)?, Ok("one\n".to_owned()));

    fs::write(daemon.home.join("other.sh"), TWO)?;
    let moved = "[programs.notify]\nfile = \"~/other.sh\"\n";
    assert_eq!(applied(&daemon, moved)?, count("programs.notify"));
    let changed = vec![state("notify", "changed")];
    assert_eq!(states(&daemon)?, changed);
    assert_eq!(tried(&daemon, &phone)?, Ok("one\n".to_owned()));
    assert_eq!(confirm(&daemon, &phone, &digest)?, 409);

    write(&daemon, TWO)?;
    applied(&daemon, CONFIG)?;
    assert_eq!(states(&daemon)?, changed, "its file changed");
    assert_eq!(tried(&daemon, &phone)?, Ok("one\n".to_owned()));
    let digest = offer(&daemon, &phone)?.digest;
    assert_eq!(confirm(&daemon, &phone, &digest)?, 204);
    assert_eq!(tried(&daemon, &phone)?, Ok("two\n".to_owned()));
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_what_was_confirmed_or_stopped_when_started_again_with_another_config_after_a_crash()
-> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let (mut daemon, phone) = named(CONFIG)?;
    confirm(&daemon, &phone, &offer(&daemon, &phone)?.digest)?;
    started_again(
        &mut daemon,
        "[programs.notify]\nfile = \"~/alert.sh\"\ntime_limit_seconds = 20\n",
    )?;
    let limited = (states(&daemon)?, tried(&daemon, &phone)?);
    started_again(
        &mut daemon,
        "[programs.\"No Good\"]\nfile = \"~/alert.sh\"\n",
    )?;
    let unnamed = (
        states(&daemon)?.contains(&state("notify", "unnamed")),
        tried(&daemon, &phone)?,
    );
    let stopped = post(&daemon, &phone, "stop")?.status;
    started_again(&mut daemon, CONFIG)?;
    let after = (states(&daemon)?, tried(&daemon, &phone)?);
    confirm(&daemon, &phone, &offer(&daemon, &phone)?.digest)?;
    assert_eq!(
        limited,
        (vec![state("notify", "changed")], Ok("one\n".to_owned()))
    );
    assert_eq!(unnamed, (true, Ok("one\n".to_owned())));
    assert_eq!(stopped, 204);
    assert_eq!(after, (vec![state("notify", "stopped")], Err(409)));
    assert_eq!(tried(&daemon, &phone)?, Ok("one\n".to_owned()));
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn puts_back_a_copy_edited_or_deleted_before_it_runs() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let (daemon, phone) = named(CONFIG)?;
    let shown = offer(&daemon, &phone)?.digest;
    confirm(&daemon, &phone, &shown)?;
    let folder = daemon.home.join("data/programs").join(&shown);
    let copy = folder.join("alert.sh");
    fs::set_permissions(&copy, fs::Permissions::from_mode(0o700))?;
    fs::write(&copy, TWO)?;
    let edited = tried(&daemon, &phone)?;
    let put_back = fs::read_to_string(&copy)?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
    fs::remove_file(&copy)?;
    let deleted = tried(&daemon, &phone)?;
    assert_eq!((edited, put_back.as_str()), (Ok("one\n".to_owned()), ONE));
    assert_eq!(deleted, Ok("one\n".to_owned()));
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn only_a_paired_device_confirms_stops_or_tries_a_program_and_no_agent_reads_one() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let (daemon, phone) = named(CONFIG)?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let token = daemon.token_of(&agent)?;
    let body = ConfirmProgramRequest {
        digest: offer(&daemon, &phone)?.digest,
    };
    let url = daemon.url();
    let mut refused = Vec::new();
    for (method, verb) in [
        ("GET", "offer"),
        ("POST", "confirm"),
        ("POST", "stop"),
        ("POST", "try"),
    ] {
        let path = format!("/v1/programs/notify/{verb}");
        let as_agent = [
            ("Origin", url.as_str()),
            ("cookie", phone.as_str()),
            ("bazhen-agent-token", token.as_str()),
        ];
        refused.push((
            verb,
            daemon.call(method, &path, Some(&body))?.status,
            daemon
                .browser(method, &path, &[("Origin", &url)], Some(&body))?
                .status,
            daemon
                .browser(method, &path, &as_agent, Some(&body))?
                .status,
        ));
    }
    assert_eq!(
        refused,
        [
            ("offer", 404, 200, 403),
            ("confirm", 404, 403, 403),
            ("stop", 404, 403, 403),
            ("try", 404, 403, 403)
        ]
    );
    assert_eq!(states(&daemon)?, [state("notify", "unconfirmed")]);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_phone_is_told_of_a_confirmation_and_may_dismiss_that_but_not_a_new_pairing() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let (daemon, phone) = named(CONFIG)?;
    confirm(&daemon, &phone, &offer(&daemon, &phone)?.digest)?;
    let url = daemon.url();
    let headers = [("Origin", url.as_str()), ("cookie", phone.as_str())];
    let seen = || -> Res<Vec<(String, String, bool)>> {
        let state: StateSnapshot = daemon
            .browser("GET", "/v1/state", &headers, None::<&()>)?
            .json()?;
        let mut notices: Vec<_> = state
            .notices
            .into_iter()
            .filter(|notice| notice.state == NoticeState::Open)
            .map(|notice| {
                (
                    notice.kind,
                    notice.id.to_string(),
                    !notice.actions.is_empty(),
                )
            })
            .collect();
        notices.sort();
        Ok(notices)
    };
    let before = seen()?;
    let mut dismissed = Vec::new();
    for (kind, id, offered) in &before {
        let path = format!("/v1/notices/{id}/dismiss");
        let key = serde_json::json!({ "idempotencyKey": kind });
        let status = daemon.browser("POST", &path, &headers, Some(&key))?.status;
        dismissed.push((kind.as_str(), *offered, status));
    }
    assert_eq!(
        dismissed,
        [
            ("device_paired", false, 409),
            ("program_confirmed", true, 200)
        ]
    );
    let left: Vec<String> = seen()?.into_iter().map(|(kind, ..)| kind).collect();
    assert_eq!(left, ["device_paired"]);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_request_with_no_page_open_runs_the_confirmed_notify_with_its_project_and_a_link_to_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let toml = format!("[web]\nexternal_origins = [\"https://bazhen.example.com\"]\n{CONFIG}");
    let daemon = Daemon::configured_with(&[("ANTHROPIC_BASE_URL", model.url())], &toml).unwrap();
    let run = || -> Res<_> {
        write(&daemon, "#!/bin/sh\ncat >> \"$HOME/alerted\"\n")?;
        let phone = daemon.pair_browser("Phone", &daemon.url())?;
        confirm(&daemon, &phone, &offer(&daemon, &phone)?.digest)?;
        let alerted = daemon.home.join("alerted");
        tried(&daemon, &phone)?.map_err(|status| format!("the try was refused: {status}"))?;
        let sample = fs::read_to_string(&alerted)?;
        fs::remove_file(&alerted)?;
        daemon.make_work_project("lark")?;
        let agent = daemon.launch_up("alerts")?.agent_id;
        daemon.agent_running(agent.as_str())?;
        daemon.mail(agent.as_str(), "tool", "[[fake:bash:touch s3cret]]")?;
        let mut item = None;
        wait_within("the request", UP, || {
            item = daemon.open_naming("touch s3cret")?.into_iter().next();
            Ok(item.is_some())
        })?;
        let item = item.ok_or("no request")?;
        let given = || fs::read_to_string(&alerted).unwrap_or_default();
        wait_within("the alert", ALERTED, || Ok(given().lines().count() >= 3))?;
        daemon.answer(&item, "allow", "allow")?;
        Ok((sample, given(), item.id))
    };
    let (sample, given, item) = daemon.explained(run()).unwrap();
    assert_eq!(
        sample,
        "Bazhen\nThis is a test alert\nhttps://bazhen.example.com/needs-you\n"
    );
    assert_eq!(
        given.lines().collect::<Vec<_>>(),
        [
            "lark".to_owned(),
            "A tool call needs your approval".to_owned(),
            format!("https://bazhen.example.com/needs-you#{item}")
        ]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn claude_code_answers_by_the_users_rules_from_the_switch_on_until_the_switch_off() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let env = [&[("ANTHROPIC_BASE_URL", model.url())][..], &NO_WAY_OUT].concat();
    let daemon = Daemon::configured_with(&env, "").unwrap();
    let run = || -> Res<_> {
        let rules = daemon.home.join("config/prompts");
        fs::create_dir_all(&rules)?;
        fs::write(
            rules.join("approver.md"),
            "[[fake:says:yes\nit is a test]]\n",
        )?;
        let by = || -> Res<_> {
            let read: ViewResponse = daemon
                .call("GET", "/v1/views/needs_you", None::<&()>)?
                .json()?;
            Ok(read.body.fields().get("approverBy").cloned())
        };
        let asks_the_human = |agent: &str, id: &str| -> Res<_> {
            daemon.mail(agent, id, &format!("[[fake:bash:touch {id}]]"))?;
            let item = daemon.open_item_for(&format!("touch {id}"))?;
            daemon.answer(&item, &format!("allow-{id}"), "allow")?;
            wait_within("the command the human allowed", UP, || {
                Ok(daemon.has_file(id))
            })?;
            // The stand-in model runs no command from a mail it reads beside a tool's result.
            daemon.doing_becomes(agent, ActivityValue::Idle, UP)
        };
        let agent = daemon.launch_up("asks")?.agent_id;
        daemon.agent_running(agent.as_str())?;
        asks_the_human(agent.as_str(), "before-it")?;
        let phone = daemon.pair_browser("Phone", &daemon.url())?;
        let url = daemon.url();
        let headers = [("Origin", url.as_str()), ("cookie", phone.as_str())];
        let switch = |on: bool| SwitchApproverRequest { on };
        let on_from_the_socket = daemon.call("POST", "/v1/approver", Some(&switch(true)))?;
        let on = daemon.browser("POST", "/v1/approver", &headers, Some(&switch(true)))?;
        daemon.mail(agent.as_str(), "two", "[[fake:bash:touch by-rules]]")?;
        wait_within("the command the rules allowed", UP, || {
            if !daemon.open_naming("touch by-rules")?.is_empty() {
                return Err("the human was asked".into());
            }
            Ok(daemon.has_file("by-rules"))
        })?;
        daemon.doing_becomes(agent.as_str(), ActivityValue::Idle, UP)?;
        let off = daemon.call("POST", "/v1/approver", Some(&switch(false)))?;
        asks_the_human(agent.as_str(), "after-it")?;
        Ok(([on_from_the_socket.status, on.status, off.status], by()?))
    };
    let seen = daemon.explained(run()).unwrap();
    assert_eq!(
        seen,
        ([403, 200, 200], Some(serde_json::json!("user_rules")))
    );
}

/// Who the `programs` view says is asked now, and the state of the list that says so, if any.
fn asked(daemon: &Daemon) -> Res<(String, Option<String>)> {
    let read: ViewResponse = daemon
        .call("GET", "/v1/views/programs", None::<&()>)?
        .json()?;
    let asked = read
        .body
        .fields()
        .get("asked")
        .and_then(|asked| asked.as_str());
    let row = read
        .body
        .lists()
        .get("programs")
        .into_iter()
        .flatten()
        .next();
    let state = row
        .and_then(|row| row.get("state"))
        .and_then(|state| state.as_str());
    Ok((
        asked.unwrap_or_default().to_owned(),
        state.map(str::to_owned),
    ))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_list_a_phone_confirmed_holds_after_a_crash_until_the_phone_stops_it() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let (mut daemon, phone) = named("")?;
    let file = daemon.home.join("config/answers.toml");
    let none = asked(&daemon)?;
    fs::write(&file, "[permissions]\nask = [\"me for 2h\", \"no\"]\n")?;
    let waiting = asked(&daemon)?;
    let get = |daemon: &Daemon| ask_of(daemon, &phone, "GET", "answers.toml/offer", None::<&()>);
    let offer: ProgramOffer = get(&daemon)?.json()?;
    let body = ConfirmProgramRequest {
        digest: offer.digest,
    };
    let confirmed = ask_of(&daemon, &phone, "POST", "answers.toml/confirm", Some(&body))?.status;
    fs::write(&file, "[permissions]\nask = [\"no\"]\n")?;
    started_again(&mut daemon, "")?;
    let wrong = (get(&daemon)?.status, asked(&daemon)?);
    let post = |verb: &str| -> Res<u16> {
        let path = format!("answers.toml/{verb}");
        Ok(ask_of(&daemon, &phone, "POST", &path, None::<&()>)?.status)
    };
    let (tried, stopped) = (post("try")?, post("stop")?);
    let half_an_hour = "A permission request is asked of you. After 30 minutes the answer is no. \
                    Questions go to whoever gave the task for 15 minutes, then come to you.";
    let two_hours = "A permission request is asked of you. After 2 hours the answer is no. \
                    Questions go to whoever gave the task for 15 minutes, then come to you.";
    let says = |asked: &str, state: Option<&str>| (asked.to_owned(), state.map(str::to_owned));
    assert_eq!(none, says(half_an_hour, None));
    assert_eq!(waiting, says(half_an_hour, Some("unconfirmed")));
    assert_eq!(
        (offer.now.means.as_deref(), confirmed),
        (Some(two_hours), 204)
    );
    assert_eq!(wrong, (409, says(two_hours, Some("unusable"))));
    assert_eq!((tried, stopped), (409, 204));
    assert_eq!(asked(&daemon)?, says(half_an_hour, Some("unusable")));
    Ok(())
}

const LINKS: &str = "[programs.links]\nfile = \"~/alert.sh\"\n";

/// A task with a link nothing is said of, by its path, and `alert.sh` a script that labels it.
fn linked(daemon: &Daemon) -> Res<String> {
    write(
        daemon,
        "#!/bin/sh\nsed 's/\"labels\":\\[\\]/\"labels\":[{\"text\":\"ready\"}]/'\n",
    )?;
    let new = serde_json::json!({ "idempotencyKey": "new", "title": "t", "brief": "b" });
    let made: serde_json::Value = daemon.call("POST", "/v1/tasks", Some(&new))?.json()?;
    let id = made.get("taskId").and_then(serde_json::Value::as_str);
    let task = format!("/v1/tasks/{}", id.ok_or("no task made")?);
    let link = serde_json::json!({ "idempotencyKey": "link", "address": "https://code.example/1" });
    let linked = daemon.call("POST", &format!("{task}/link"), Some(&link))?;
    assert_eq!(linked.status, 200);
    Ok(task)
}

/// The label of the link on `task`, once it has one or `within` is over.
fn label(daemon: &Daemon, task: &str, within: Duration) -> Res<serde_json::Value> {
    let read = || -> Res<serde_json::Value> {
        let read: serde_json::Value = daemon.call("GET", task, None::<&()>)?.json()?;
        let label = read.pointer("/links/0/labels/0/text");
        Ok(label.cloned().unwrap_or_default())
    };
    wait_within("a label", within, || Ok(!read()?.is_null())).ok();
    read()
}

fn confirm_links(daemon: &Daemon, phone: &str) -> Res<()> {
    let offer: ProgramOffer = ask_of(daemon, phone, "GET", "links/offer", None::<&()>)?.json()?;
    let digest = offer.digest;
    let body = ConfirmProgramRequest { digest };
    let confirmed = ask_of(daemon, phone, "POST", "links/confirm", Some(&body))?;
    assert_eq!(confirmed.status, 204);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_task_s_link_shows_what_the_links_script_says_once_a_phone_confirmed_it() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let (mut daemon, phone) = named(LINKS)?;
    let task = linked(&daemon)?;
    // A daemon asks as it starts, so each start is a look.
    started_again(&mut daemon, LINKS)?;
    let unconfirmed = label(&daemon, &task, Duration::from_secs(3))?;
    confirm_links(&daemon, &phone)?;
    started_again(&mut daemon, LINKS)?;
    let said = label(&daemon, &task, Duration::from_secs(10))?;
    assert_eq!(
        (unconfirmed, said),
        (serde_json::Value::Null, serde_json::json!("ready"))
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_links_script_an_apply_names_is_asked_once_confirmed_with_no_restart() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let (daemon, phone) = named("")?;
    let task = linked(&daemon)?;
    assert_eq!(applied(&daemon, LINKS)?.0, Some(0));
    confirm_links(&daemon, &phone)?;
    // The daemon looks once a minute.
    let said = label(&daemon, &task, Duration::from_secs(75))?;
    assert_eq!(said, serde_json::json!("ready"));
    Ok(())
}
