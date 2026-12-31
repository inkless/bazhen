//! Plugins in their folders, as a daemon reads them beside its start and again at a Reload, and as a
//! paired phone confirms and stops them, and what one that is confirmed says of a task's link.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use bazhen_protocol::agents::StateSnapshot;
use bazhen_protocol::notices::NoticeState;
use bazhen_protocol::plugins::{ConfirmPluginRequest, PluginOffer};
use bazhen_protocol::views::{PluginRow, PluginState, PluginsView, ViewResponse};
use bazhen_work::{MadePage, MadePageRunEnd};
use serde::Serialize;
use serde_json::json;

use crate::support::{Daemon, Reply, Res, UP, wait_within};

const ABOUT: &str = "api = \"0.1\"\ntitle = \"Tickets\"\n[links]\nrun = \"links.sh\"\n\
                     patterns = [\"https://example.atlassian.net/browse/*\"]\n";

/// Makes `folder` a plugin whose `plugin.toml` is `about`.
fn plugin(folder: &Path, about: &str) -> Res<()> {
    fs::create_dir_all(folder)?;
    fs::write(folder.join("plugin.toml"), about)?;
    let script = folder.join("links.sh");
    fs::write(&script, "#!/bin/sh\n")?;
    Ok(fs::set_permissions(
        &script,
        fs::Permissions::from_mode(0o755),
    )?)
}

/// Holds the `nth` line of the log on the plugin `name`, once it is there, to `words`.
fn says(daemon: &Daemon, name: &str, nth: usize, words: &str) -> Res<()> {
    let begins = format!("the plugin {name}");
    let line = || {
        let log = daemon.log();
        let mut lines = log.lines().filter(|line| line.contains(&begins));
        lines.nth(nth).map(str::to_owned)
    };
    let what = format!("line {nth} on {name} in the log");
    wait_within(&what, Duration::from_secs(10), || Ok(line().is_some()))?;
    let line = line().unwrap_or_default();
    assert!(line.contains(words), "{line}");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_a_broken_plugin_beside_a_good_one_at_its_start_and_again_at_a_reload() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    let plugins = daemon.home.join("config/plugins");
    plugin(&plugins.join("good"), ABOUT)?;
    plugin(&plugins.join("bad"), &format!("{ABOUT}every_minutes = 0\n"))?;
    daemon.restart()?;
    says(
        &daemon,
        "bad",
        0,
        "can't be used: plugin.toml: [links]: its every_minutes is a whole number from 1 \
         to 1440",
    )?;
    says(&daemon, "good", 0, ": \"Tickets\", 2 files in ")?;

    plugin(&plugins.join("bad"), &ABOUT.replace("Tickets", "Mended"))?;
    let url = daemon.url();
    let phone = daemon.pair_browser("Phone", &url)?;
    let shows = [("Origin", url.as_str()), ("authorization", phone.as_str())];
    let reloaded = daemon.browser("POST", "/v1/config/reload", &shows, Some(&json!({})))?;
    assert_eq!(reloaded.status, 200);
    says(&daemon, "bad", 1, ": \"Mended\", 2 files in ")
}

const ALERTS: &str = "api = \"0.1\"\ntitle = \"Tickets\"\n[alerts]\nrun = \"send.sh\"\n";
const SEND: &str = "#!/bin/sh\necho one\n";

/// Makes the plugin `name`, whose script holds `send`.
fn write(daemon: &Daemon, name: &str, send: &str) -> Res<()> {
    let folder = daemon.home.join("config/plugins").join(name);
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("plugin.toml"), ALERTS)?;
    fs::write(folder.join("send.sh"), send)?;
    fs::set_permissions(folder.join("send.sh"), fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// What `/v1/plugins/tickets/{verb}` answers the browser that shows `pass`.
fn ask(
    daemon: &Daemon,
    pass: &str,
    method: &str,
    verb: &str,
    body: Option<&impl Serialize>,
) -> Res<Reply> {
    ask_of(daemon, pass, method, &format!("tickets/{verb}"), body)
}

/// What `/v1/plugins/{path}` answers the browser that shows `pass`.
fn ask_of(
    daemon: &Daemon,
    pass: &str,
    method: &str,
    path: &str,
    body: Option<&impl Serialize>,
) -> Res<Reply> {
    let url = daemon.url();
    let headers = [("Origin", url.as_str()), ("authorization", pass)];
    daemon.browser(method, &format!("/v1/plugins/{path}"), &headers, body)
}

/// The status of a Reload that the browser that shows `pass` asks for.
fn reload(daemon: &Daemon, pass: &str) -> Res<u16> {
    let url = daemon.url();
    let shows = [("Origin", url.as_str()), ("authorization", pass)];
    let reloaded = daemon.browser("POST", "/v1/config/reload", &shows, Some(&json!({})))?;
    Ok(reloaded.status)
}

fn offer(daemon: &Daemon, pass: &str) -> Res<PluginOffer> {
    ask(daemon, pass, "GET", "offer", None::<&()>)?.json()
}

/// The status of confirming what `fingerprint` names.
fn confirm(daemon: &Daemon, pass: &str, fingerprint: &str) -> Res<u16> {
    let body = ConfirmPluginRequest {
        fingerprint: fingerprint.to_owned(),
    };
    Ok(ask(daemon, pass, "POST", "confirm", Some(&body))?.status)
}

fn view(daemon: &Daemon) -> Res<PluginsView> {
    let read: ViewResponse = daemon
        .call("GET", "/v1/views/plugins", None::<&()>)?
        .json()?;
    Ok(serde_json::from_value(serde_json::to_value(read.body)?)?)
}

/// The rows of the view, once `tickets` stands as `state`: the folders are read beside the start.
fn rows_once(daemon: &Daemon, state: PluginState) -> Res<Vec<PluginRow>> {
    rows_once_of(daemon, "tickets", state)
}

fn rows_once_of(daemon: &Daemon, name: &str, state: PluginState) -> Res<Vec<PluginRow>> {
    let mut rows = Vec::new();
    wait_within("the plugin's state", UP, || {
        rows = view(daemon)?.lists.plugins;
        // Before the first reading it has no folder read.
        let found = rows.iter().find(|row| row.id == name);
        Ok(found.is_some_and(|row| {
            row.state == state && (row.title.is_some() || row.problem.is_some())
        }))
    })?;
    Ok(rows)
}

/// Kills the daemon as a crash would, and starts it again. What a phone shows from then on, paired
/// anew, as each start takes another port.
fn started_again(daemon: &mut Daemon) -> Res<String> {
    daemon.crash()?;
    daemon.restart()?;
    daemon.pair_browser("Phone", &daemon.url())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn only_a_paired_device_confirms_or_stops_a_plugin_and_no_agent_reads_one() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    write(&daemon, "tickets", SEND)?;
    daemon.restart()?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    rows_once(&daemon, PluginState::Waiting)?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let token = daemon.token_of(&agent)?;
    let body = ConfirmPluginRequest {
        fingerprint: offer(&daemon, &phone)?.fingerprint,
    };
    let url = daemon.url();
    let on_socket = [("bazhen-agent-token", token.as_str())];
    let as_agent = [("Origin", url.as_str()), on_socket[0]];
    let mut refused = Vec::new();
    for (method, verb) in [("GET", "offer"), ("POST", "confirm"), ("POST", "stop")] {
        let path = format!("/v1/plugins/tickets/{verb}");
        let unpaired = [("Origin", url.as_str())];
        let replies = [
            daemon.call(method, &path, Some(&body))?,
            daemon.call_with(method, &path, &on_socket, Some(&body))?,
            daemon.browser(method, &path, &unpaired, Some(&body))?,
            daemon.browser(method, &path, &as_agent, Some(&body))?,
        ];
        refused.push((verb, replies.map(|reply| reply.status)));
    }
    // The socket has no such route, and an agent there is refused before any route is looked for.
    let on_socket_and_in_browsers = [404, 403, 401, 401];
    assert_eq!(
        refused,
        ["offer", "confirm", "stop"].map(|verb| (verb, on_socket_and_in_browsers))
    );
    let path = "/v1/views/plugins";
    let read = [
        daemon
            .call_with("GET", path, &on_socket, None::<&()>)?
            .status,
        daemon.browser("GET", path, &as_agent, None::<&()>)?.status,
    ];
    assert_eq!(read, [403, 401]);
    let rows = rows_once(&daemon, PluginState::Waiting)?;
    assert!(
        rows.iter().all(|row| row.confirmation.is_none()),
        "{rows:?}"
    );
    Ok(())
}

/// What the browser that shows `pass` is answered of the page at `at`, or as it presses its button.
fn asked_for_page(daemon: &Daemon, pass: &str, method: &str, at: &str) -> Res<Reply> {
    let url = daemon.url();
    let shows = [("Origin", url.as_str()), ("authorization", pass)];
    let pressed = json!({ "pressed": true });
    let body = (method == "POST").then_some(&pressed);
    daemon.browser(method, &format!("/v1/notebook-made/{at}"), &shows, body)
}

const STATUS: &str = "projects/website/status.html";

/// Makes the project `website`, whose folder is in the notebook, and the plugin `tickets`, which makes a
/// page in it that says how often it ran, and fails while there is a file `broken` beside that page.
fn makes_a_page(daemon: &mut Daemon) -> Res<()> {
    let folder = daemon.home.join("config/plugins/tickets");
    fs::create_dir_all(&folder)?;
    let about = "api = \"0.1\"\ntitle = \"Status\"\n[page]\nrun = \"page.sh\"\n";
    fs::write(folder.join("plugin.toml"), about)?;
    let script = "#!/bin/sh\nread -r asked\nbeside=${asked#*\\\"page\\\":\\\"}\n\
                  beside=${beside%/*}\ncd \"$beside\" || exit\n\
                  if [ -e broken ]; then echo 'no answer' >&2; exit 4; fi\n\
                  echo x >>runs\nprintf '<p>%s</p>' \"$(wc -l <runs | tr -d ' ')\"\n";
    fs::write(folder.join("page.sh"), script)?;
    fs::set_permissions(folder.join("page.sh"), fs::Permissions::from_mode(0o755))?;
    let notebook = daemon.in_work("notebook");
    fs::create_dir_all(notebook.join("projects/website"))?;
    daemon.write_config(&format!(
        "[notebook]\npath = \"{}\"\n[plugins.tickets]\npages = [\"website/status.html\"]\n",
        notebook.display()
    ))?;
    daemon.restart()?;
    daemon.make_work_project("website")
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn only_a_paired_device_asks_for_a_page() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    makes_a_page(&mut daemon)?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let token = daemon.token_of(&agent)?;
    let (url, body) = (daemon.url(), json!({ "pressed": true }));
    let on_socket = [("bazhen-agent-token", token.as_str())];
    let as_agent = [("Origin", url.as_str()), on_socket[0]];
    let path = format!("/v1/notebook-made/{STATUS}");
    for method in ["GET", "POST"] {
        let replies = [
            daemon.call(method, &path, Some(&body))?,
            daemon.call_with(method, &path, &on_socket, Some(&body))?,
            daemon.browser(method, &path, &as_agent[..1], Some(&body))?,
            daemon.browser(method, &path, &as_agent, Some(&body))?,
        ];
        let refused = replies.map(|reply| reply.status);
        assert_eq!(refused, [403, 403, 401, 401], "{method}");
    }
    let shown = asked_for_page(&daemon, &phone, "GET", STATUS)?;
    assert_eq!(shown.status, 200);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_page_is_made_as_its_plugin_is_confirmed_fails_and_is_made_again() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    makes_a_page(&mut daemon)?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    rows_once(&daemon, PluginState::Waiting)?;
    let folder = daemon.in_work("notebook/projects/website");
    let ended = |how: MadePageRunEnd| -> Res<MadePage> {
        let mut page = MadePage::default();
        wait_within("the page's run", UP, || {
            page = asked_for_page(&daemon, &phone, "GET", STATUS)?.json()?;
            let last = page.last_run.as_ref();
            Ok(!page.making && last.is_some_and(|run| run.how == how))
        })?;
        Ok(page)
    };
    let read = || fs::read_to_string(folder.join("status.html"));
    let press = || -> Res<bool> {
        let asked = asked_for_page(&daemon, &phone, "POST", STATUS)?;
        Ok(asked.json::<MadePage>()?.making)
    };
    let shown = offer(&daemon, &phone)?.fingerprint;
    assert_eq!(confirm(&daemon, &phone, &shown)?, 204);
    ended(MadePageRunEnd::Made)?;
    assert_eq!(read()?, "<p>1</p>");

    fs::write(folder.join("broken"), "")?;
    assert!(press()?);
    let failed = ended(MadePageRunEnd::Failed)?;
    let why = failed.last_run.and_then(|run| run.why);
    assert_eq!(why.as_deref(), Some("it exited with 4\nno answer"));
    assert!(failed.made_at.is_some());
    assert_eq!(read()?, "<p>1</p>");

    fs::remove_file(folder.join("broken"))?;
    assert!(press()?);
    ended(MadePageRunEnd::Made)?;
    assert_eq!(read()?, "<p>2</p>");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_what_a_phone_confirmed_or_stopped_of_a_plugin_when_started_again_after_a_crash() -> Res<()>
{
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    write(&daemon, "tickets", SEND)?;
    write(&daemon, "broken", SEND)?;
    fs::write(daemon.home.join("config/plugins/broken/plugin.toml"), "")?;
    daemon.restart()?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    let shown = offer(&daemon, &phone)?.fingerprint;
    write(&daemon, "tickets", "#!/bin/sh\necho two\n")?;
    let stale = confirm(&daemon, &phone, &shown)?;
    let shown = offer(&daemon, &phone)?.fingerprint;
    assert_eq!((stale, confirm(&daemon, &phone, &shown)?), (409, 204));
    let copy = daemon
        .home
        .join("data/plugins")
        .join(&shown)
        .join("send.sh");
    assert_eq!(fs::read_to_string(copy)?, "#!/bin/sh\necho two\n");

    let phone = started_again(&mut daemon)?;
    // What was confirmed is listed before any folder is read, and the broken one only then.
    rows_once_of(&daemon, "broken", PluginState::Unusable)?;
    rows_once(&daemon, PluginState::Confirmed)?;
    write(&daemon, "tickets", SEND)?;
    let changed = offer(&daemon, &phone)?;
    let confirmed = changed.confirmed.ok_or("nothing is confirmed")?;
    assert_eq!(confirmed.files[1].text, "#!/bin/sh\necho two\n");
    rows_once(&daemon, PluginState::Changed)?;
    let stop = || -> Res<u16> { Ok(ask(&daemon, &phone, "POST", "stop", None::<&()>)?.status) };
    assert_eq!([stop()?, stop()?], [204, 409]);

    started_again(&mut daemon)?;
    let rows = rows_once(&daemon, PluginState::Stopped)?;
    assert!(
        rows.iter().all(|row| row.confirmation.is_none()),
        "{rows:?}"
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_daemon_with_no_folder_of_plugins_works_and_reads_one_made_later_at_a_reload() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    daemon.restart()?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    assert!(!daemon.home.join("config/plugins").exists());
    assert_eq!(view(&daemon)?.lists.plugins, []);
    let unknown = ask(&daemon, &phone, "GET", "offer", None::<&()>)?.status;
    assert_eq!(unknown, 404);
    let page = |method| asked_for_page(&daemon, &phone, method, "projects/website/a.html");
    let none = page("GET")?;
    assert_eq!((none.status, page("POST")?.status), (200, 404));
    assert_eq!(none.json::<MadePage>()?, MadePage::default());

    write(&daemon, "tickets", SEND)?;
    assert_eq!(reload(&daemon, &phone)?, 200);
    rows_once(&daemon, PluginState::Waiting)?;
    // The reading at the start has ended by now, and had nothing to say.
    assert!(!daemon.log().contains("can't read plugins/"));
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_task_s_link_shows_what_a_confirmed_plugin_says_and_not_what_its_folder_came_to_say() -> Res<()>
{
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    let folder = daemon.home.join("config/plugins/tickets");
    let labels = |label: &str| {
        // Its answer comes after 100 KB of blanks, as that of many links would.
        format!(
            "#!/bin/sh\nprintf '%100000s\\n' ''\n\
             sed 's/\"labels\":\\[\\]/\"labels\":[{{\"text\":\"{label}\"}}]/'\n"
        )
    };
    plugin(&folder, ABOUT)?;
    fs::write(folder.join("links.sh"), labels("In progress"))?;
    daemon.restart()?;
    let new = json!({ "idempotencyKey": "new", "title": "t", "brief": "b" });
    let made: serde_json::Value = daemon.call("POST", "/v1/tasks", Some(&new))?.json()?;
    let id = made.get("taskId").and_then(serde_json::Value::as_str);
    let task = format!("/v1/tasks/{}", id.ok_or("no task made")?);
    let address = "https://example.atlassian.net/browse/LK-1";
    let link = json!({ "idempotencyKey": "link", "address": address });
    let linked = daemon.call("POST", &format!("{task}/link"), Some(&link))?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    let shown = offer(&daemon, &phone)?.fingerprint;
    assert_eq!(
        (linked.status, confirm(&daemon, &phone, &shown)?),
        (200, 204)
    );
    fs::write(folder.join("links.sh"), labels("Changed"))?;
    // It looks as it starts.
    started_again(&mut daemon)?;
    let mut label = serde_json::Value::Null;
    wait_within("a label", Duration::from_secs(20), || {
        let read: serde_json::Value = daemon.call("GET", &task, None::<&()>)?.json()?;
        label = read
            .pointer("/links/0/labels/0/text")
            .cloned()
            .unwrap_or_default();
        Ok(!label.is_null())
    })?;
    assert_eq!(label, json!("In progress"));
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_confirmed_plugin_gets_the_alert_in_two_lines_a_later_one_doesnt_and_a_reload_tells_nobody_twice()
-> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    let keeps = |name: &str| format!("#!/bin/sh\ncat >> \"$HOME/given-{name}\"\n");
    // The first by name of all, but it has no `[alerts]`.
    let links = daemon.home.join("config/plugins/links");
    plugin(&links, ABOUT)?;
    fs::write(links.join("links.sh"), keeps("links"))?;
    for name in ["phone", "tickets"] {
        write(&daemon, name, &keeps(name))?;
    }
    daemon.restart()?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    let mut confirmed = Vec::new();
    for name in ["tickets", "phone", "links"] {
        let path = |verb: &str| format!("{name}/{verb}");
        let offer = ask_of(&daemon, &phone, "GET", &path("offer"), None::<&()>)?;
        let body = ConfirmPluginRequest {
            fingerprint: offer.json::<PluginOffer>()?.fingerprint,
        };
        let reply = ask_of(&daemon, &phone, "POST", &path("confirm"), Some(&body))?;
        confirmed.push(reply.status);
    }
    assert_eq!(confirmed, [204; 3]);

    daemon.make_work_project("lark")?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let raised = daemon.as_agent(&agent, &["inbox", "escalate", "Is s3cret right?"])?;
    assert_eq!(raised.code, Some(0), "{}", raised.out());
    let given = || {
        ["links", "phone", "tickets"].map(|name| {
            let file = daemon.home.join(format!("given-{name}"));
            fs::read_to_string(file).unwrap_or_default()
        })
    };
    // Past the seconds a daemon that starts holds its first alert back.
    wait_within("the alert", Duration::from_secs(30), || {
        Ok(given()[1].lines().count() >= 2)
    })?;
    let once = ["", "lark\nThe agent needs you\n", ""];
    assert_eq!(given(), once);
    assert_eq!(reload(&daemon, &phone)?, 200);
    // Past the seconds one that starts anew would hold it back.
    std::thread::sleep(Duration::from_secs(12));
    assert_eq!(given(), once);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_phone_is_told_of_a_confirmation_alone_and_dismisses_it_but_only_the_owner_opens_it_again()
-> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    write(&daemon, "tickets", SEND)?;
    daemon.restart()?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    confirm(&daemon, &phone, &offer(&daemon, &phone)?.fingerprint)?;
    let url = daemon.url();
    let headers = [("Origin", url.as_str()), ("authorization", phone.as_str())];
    let seen = || -> Res<Vec<(String, String, NoticeState)>> {
        let state: StateSnapshot = daemon
            .browser("GET", "/v1/state", &headers, None::<&()>)?
            .json()?;
        let notices = state.notices.into_iter();
        Ok(notices
            .map(|notice| (notice.kind, notice.id.to_string(), notice.state))
            .collect())
    };
    let before = seen()?;
    let told: Vec<_> = before
        .iter()
        .map(|(kind, _, state)| (kind, state))
        .collect();
    assert_eq!(told, [(&"plugin_confirmed".to_owned(), &NoticeState::Open)]);
    let (kind, id, _) = before.first().ok_or("no notice")?;
    let key = |key: &str| json!({ "idempotencyKey": key });
    let dismiss = format!("/v1/notices/{id}/dismiss");
    let dismissed = daemon.browser("POST", &dismiss, &headers, Some(&key("d")))?;
    let closed = seen()?;
    let reopen = format!("/v1/needs/{id}/reopen");
    let by_phone = daemon.browser("POST", &reopen, &headers, Some(&key("r1")))?;
    let as_agent = [("bazhen-agent-id", "agent_x")];
    let by_agent = daemon.call_with("POST", &reopen, &as_agent, Some(&key("r2")))?;
    let by_owner = daemon.call("POST", &reopen, Some(&key("r3")))?;
    assert_eq!(
        [&dismissed, &by_phone, &by_agent, &by_owner].map(|reply| reply.status),
        [200, 409, 403, 200]
    );
    assert_eq!(
        (closed, seen()?),
        (
            vec![(kind.clone(), id.clone(), NoticeState::Closed)],
            before.clone()
        )
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_daemon_whose_config_has_programs_starts_and_says_that_plugins_took_their_place() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let full = "[programs.notify]\nfile = \"~/alert.sh\"\ntime_limit_seconds = 20\n\
                [programs.links]\nfile = \"~/links.sh\"\n";
    for programs in [full, "[programs]\nnotify = 7\n\"No Good\" = []\n"] {
        let mut daemon = Daemon::unstarted()?;
        daemon.write_config(programs)?;
        daemon.restart()?;
        let mut problems = Vec::new();
        wait_within("what is wrong with the plugins", UP, || {
            problems = view(&daemon)?.fields.problems;
            Ok(!problems.is_empty())
        })?;
        let says = "[programs] in config.toml: it does nothing now: plugins took its place, for \
                    alerts and for labels on links. Delete these lines.";
        assert_eq!(problems, [says], "{programs}");
        assert_eq!(daemon.log().matches(says).count(), 1, "{programs}");
        let checked = daemon.bazhen(&["config", "check"])?;
        let line = "programs: it does nothing now";
        assert_eq!(checked.out().matches(line).count(), 1, "{}", checked.out());
    }
    Ok(())
}
