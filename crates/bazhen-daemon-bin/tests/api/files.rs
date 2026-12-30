//! `GET /v1/files/<path>`: the human reads a file of the folder `notebook.path` names, sandboxed,
//! and nothing outside it; an agent reads none.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use bazhen_protocol::folders::FolderFiles;
use bazhen_protocol::tasks::TaskDetail;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_work::{
    Notebook, NotebookFile, NotebookLevel, NotebookOpened, PageDecisions, Search, SearchPart,
};

use crate::support::{Daemon, Reply, Res, UP, wait_within};

const SANDBOX: &str =
    "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; frame-ancestors 'none'";

/// A daemon serving the folder `notebook` in its work directory, the folder first given `mode`:
/// it holds `notes/plan.md`, and a secret sits beside it.
fn serving(mode: u32) -> Res<(Daemon, PathBuf)> {
    let mut daemon = Daemon::unstarted()?;
    let root = daemon.in_work("notebook");
    fs::create_dir_all(root.join("notes"))?;
    fs::write(root.join("notes/plan.md"), "PLAN")?;
    fs::write(daemon.in_work("secret.txt"), "SECRET")?;
    for (entry, mode) in [
        (root.clone(), mode),
        (root.join("notes"), 0o755),
        (root.join("notes/plan.md"), 0o644),
    ] {
        fs::set_permissions(entry, fs::Permissions::from_mode(mode))?;
    }
    daemon.write_config(&format!("[notebook]\npath = \"{}\"\n", root.display()))?;
    daemon.restart()?;
    Ok((daemon, root))
}

fn get(daemon: &Daemon, path: &str) -> Res<Reply> {
    daemon.call("GET", path, None::<&()>)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_the_human_a_file_sandboxed_and_nothing_outside_the_folder_however_it_is_spelled() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, _root) = serving(0o755).unwrap();
    let read = get(&daemon, "/v1/files/notes/plan.md").unwrap();
    let climbs = [
        "/v1/files/../secret.txt",
        "/v1/files/%2e%2e/secret.txt",
        "/v1/files/notes/%2e%2e/%2e%2e/secret.txt",
        "/v1/files/notes/..%2f..%2fsecret.txt",
    ]
    .map(|path| get(&daemon, path).unwrap());
    let missing = get(&daemon, "/v1/files/notes/gone.md").unwrap();
    assert_eq!(
        (
            read.status,
            read.text(),
            read.header("content-type"),
            read.header("content-security-policy"),
            read.header("x-content-type-options"),
            read.header("cross-origin-resource-policy"),
        ),
        (
            200,
            "PLAN".to_owned(),
            Some("application/octet-stream"),
            Some(SANDBOX),
            Some("nosniff"),
            Some("same-origin"),
        )
    );
    assert_eq!(
        climbs.map(|reply| (reply.status, reply.text().contains("SECRET"))),
        [(404, false); 4]
    );
    assert_eq!(
        (missing.status, missing.error().unwrap().message),
        (404, "no such file".to_owned())
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_file_to_a_page_of_another_site_that_the_human_s_own_page_is_served() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, _root) = serving(0o755).unwrap();
    let from = |site: &str| {
        daemon
            .call_with(
                "GET",
                "/v1/files/notes/plan.md",
                &[("sec-fetch-site", site)],
                None::<&()>,
            )
            .unwrap()
    };
    let answers = ["cross-site", "same-site", "same-origin"].map(from);
    assert_eq!(
        answers.each_ref().map(|reply| (
            reply.status,
            reply.text().contains("PLAN"),
            reply.header("cross-origin-resource-policy"),
        )),
        [
            (403, false, Some("same-origin")),
            (403, false, Some("same-origin")),
            (200, true, Some("same-origin")),
        ]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_an_agent_the_human_s_files() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, _root) = serving(0o755).unwrap();
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"]).unwrap();
    let token = daemon.token_of(&agent).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon
        .call_with("GET", "/v1/files/notes/plan.md", &as_agent, None::<&()>)
        .unwrap();
    let human = get(&daemon, "/v1/files/notes/plan.md").unwrap();
    assert_eq!(
        (
            refused.status,
            refused.text().contains("PLAN"),
            refused
                .error()
                .unwrap()
                .message
                .starts_with("an agent can't read the human's files"),
            human.status,
        ),
        (403, false, true, 200)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_nothing_from_a_folder_others_may_write_and_leaves_its_mode_as_configured() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, root) = serving(0o777).unwrap();
    let refused = get(&daemon, "/v1/files/notes/plan.md").unwrap();
    let mode = fs::metadata(&root).unwrap().permissions().mode() & 0o7777;
    assert_eq!(
        (refused.status, refused.text().contains("PLAN"), mode),
        (403, false, 0o777)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_a_task_s_files_to_the_human_alone_at_addresses_that_open_those_very_files() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, _root) = serving(0o755).unwrap();
    let given = daemon.started("task", "claude-code", "worker").unwrap();
    let shown = get(&daemon, &format!("/v1/tasks/{}", given.task)).unwrap();
    let folder = PathBuf::from(shown.json::<TaskDetail>().unwrap().folder.unwrap());
    fs::create_dir(folder.join("sub")).unwrap();
    let names = ["plan.md", "a b#c%2ed?.md", "sub/é.html"];
    for name in names {
        fs::write(folder.join(name), name).unwrap();
    }
    let path = format!("/v1/tasks/{}/files", given.task);
    let listed: FolderFiles = get(&daemon, &path).unwrap().json().unwrap();
    let opened: Vec<_> = listed
        .files
        .iter()
        .map(|file| {
            let read = get(&daemon, &format!("/v1/files/{}", file.address)).unwrap();
            let sandboxed = read.header("content-security-policy") == Some(SANDBOX);
            (file.path.as_str(), read.status, read.text(), sandboxed)
        })
        .collect();
    let token = daemon.token_of(given.id()).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon
        .call_with("GET", &path, &as_agent, None::<&()>)
        .unwrap();
    assert_eq!(opened, names.map(|name| (name, 200, name.to_owned(), true)));
    assert_eq!((listed.more, refused.status), (false, 403));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_an_agent_s_own_files_to_the_human_alone_and_neither_lists_nor_opens_what_they_link_to() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, root) = serving(0o755).unwrap();
    let given = daemon.started("task", "claude-code", "lead").unwrap();
    let shown = get(&daemon, &format!("/v1/tasks/{}", given.task)).unwrap();
    let task = PathBuf::from(shown.json::<TaskDetail>().unwrap().folder.unwrap());
    let called = shown.json::<TaskDetail>().unwrap().short_id.unwrap();
    let own = task
        .ancestors()
        .nth(2)
        .unwrap()
        .join(format!("leads/{called}"));
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("about-me.html"), "ME").unwrap();
    symlink(daemon.in_work("secret.txt"), own.join("out.txt")).unwrap();
    let path = format!("/v1/agents/{}/files", given.id());
    let listed: FolderFiles = get(&daemon, &path).unwrap().json().unwrap();
    let addresses: Vec<_> = listed.files.iter().map(|file| &file.address).collect();
    let below = own.strip_prefix(root.canonicalize().unwrap()).unwrap();
    let at = |name: &str| below.join(name).display().to_string();
    let read = |name: &str| get(&daemon, &format!("/v1/files/{}", at(name))).unwrap();
    let (opened, linked) = (read("about-me.html"), read("out.txt"));
    let token = daemon.token_of(given.id()).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon
        .call_with("GET", &path, &as_agent, None::<&()>)
        .unwrap();
    assert_eq!(
        (addresses, listed.more),
        (vec![&at("about-me.html")], false)
    );
    assert_eq!((opened.status, opened.text()), (200, "ME".to_owned()));
    assert_eq!(
        (linked.status, linked.text().contains("SECRET")),
        (404, false)
    );
    assert_eq!(refused.status, 403);
}

/// The human gives an agent of no preset a folder that is there already, with a page in it.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_the_page_in_a_folder_the_command_gives_an_agent_of_no_preset_also_after_a_restart() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (mut daemon, root) = serving(0o755).unwrap();
    daemon.make_work_project("lark").unwrap();
    let below = "projects/lark/notes/tide-tables";
    let own = root.canonicalize().unwrap().join(below);
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("tide-tables.html"), "SIZE").unwrap();
    let launched = daemon
        .launch_agent_with(serde_json::json!({ "idempotencyKey": "ada", "name": "ada" }))
        .unwrap();
    let path = format!("/v1/agents/{}/files", launched.agent_id);
    let listed = |daemon: &Daemon| -> Vec<String> {
        let files: FolderFiles = get(daemon, &path).unwrap().json().unwrap();
        files.files.into_iter().map(|file| file.address).collect()
    };
    let before = listed(&daemon);
    let notes = |daemon: &Daemon, args: &[&str]| {
        let args = [&["agents", "notes", "ada"], args].concat();
        let ran = daemon.bazhen_within(&args, &[], UP).unwrap();
        (ran.code, ran.out())
    };
    let set = notes(&daemon, &["lark/notes/tide-tables"]);
    let page = format!("{below}/tide-tables.html");
    let after = listed(&daemon);
    daemon.crash().unwrap();
    daemon.restart().unwrap();
    let said = format!(
        "ada keeps its own notes in lark/notes/tide-tables\n{}\n",
        own.display()
    );
    assert_eq!((before, set.clone()), (Vec::new(), (Some(0), said)));
    assert_eq!(after, std::slice::from_ref(&page));
    assert_eq!((notes(&daemon, &[]), listed(&daemon)), (set, vec![page]));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_a_notebook_file_to_the_human_alone_and_no_such_file_alike_for_none_and_one_outside() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, root) = serving(0o755).unwrap();
    symlink(daemon.in_work("secret.txt"), root.join("notes/out.txt")).unwrap();
    let path = "/v1/notebook/notes/plan.md";
    let answer: NotebookFile = get(&daemon, path).unwrap().json().unwrap();
    let listed: Vec<_> = answer
        .folder
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    let refusals = [
        "gone.md",
        "out.txt",
        "../../secret.txt",
        "%2e%2e/%2e%2e/secret.txt",
    ]
    .map(|file| get(&daemon, &format!("/v1/notebook/notes/{file}")).unwrap())
    .map(|reply| (reply.status, reply.error().unwrap().message));
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"]).unwrap();
    let token = daemon.token_of(&agent).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let url = daemon.url();
    let phone = daemon.pair_browser("Phone", &url).unwrap();
    let paired = [("Origin", url.as_str()), ("authorization", phone.as_str())];
    let on_the_phone = daemon
        .browser("GET", path, &paired, None::<&()>)
        .unwrap()
        .status;
    let refused = [
        daemon.call_with("GET", path, &as_agent, None::<&()>),
        daemon.browser("GET", path, &as_agent, None::<&()>),
    ]
    .map(|reply| reply.unwrap());
    assert_eq!(
        (answer.address.as_str(), answer.folder.path.as_str(), listed),
        ("notes/plan.md", "notes", vec!["plan.md"])
    );
    assert_eq!(refusals, [(); 4].map(|()| (404, "no such file".to_owned())));
    assert_eq!(on_the_phone, 200);
    assert_eq!(refused.map(|reply| reply.status), [403, 401]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_the_whole_notebook_to_the_human_alone_at_addresses_that_open_those_very_files() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, root) = serving(0o755).unwrap();
    let given = daemon.started("task", "claude-code", "worker").unwrap();
    let shown = get(&daemon, &format!("/v1/tasks/{}", given.task)).unwrap();
    let folder = PathBuf::from(shown.json::<TaskDetail>().unwrap().folder.unwrap());
    fs::write(folder.join("a b#c%2ed?.md"), "TASK").unwrap();
    symlink(daemon.in_work("secret.txt"), folder.join("out.txt")).unwrap();
    symlink(daemon.in_work("."), root.join("beyond")).unwrap();
    let listed: Notebook = get(&daemon, "/v1/notebook").unwrap().json().unwrap();
    let mut opened: Vec<_> = listed
        .folders
        .iter()
        .flat_map(|folder| folder.files.iter().map(move |file| (folder, file)))
        .map(|(folder, file)| {
            let read = get(&daemon, &format!("/v1/files/{}", file.address)).unwrap();
            let short_id = folder.task.as_ref().and_then(|task| task.short_id.as_ref());
            let task = short_id.map(ToString::to_string);
            (task, file.path.as_str(), read.status, read.text())
        })
        .collect();
    opened.sort();
    let token = daemon.token_of(given.id()).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon
        .call_with("GET", "/v1/notebook", &as_agent, None::<&()>)
        .unwrap();
    assert_eq!(
        opened,
        [
            (None, "plan.md", 200, "PLAN".to_owned()),
            (
                Some(given.task.clone()),
                "a b#c%2ed?.md",
                200,
                "TASK".to_owned()
            ),
        ]
    );
    assert_eq!((listed.more, refused.status), (false, 403));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_one_folder_of_the_notebook_to_the_human_alone_without_a_way_out_of_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, root) = serving(0o755).unwrap();
    symlink(daemon.in_work("."), root.join("notes/beyond")).unwrap();
    fs::create_dir(root.join("notes/a b")).unwrap();
    let path = "/v1/notebook-level?at=notes";
    let level: NotebookLevel = get(&daemon, path).unwrap().json().unwrap();
    let rows: Vec<_> = (level.rows.iter())
        .map(|row| (row.name.as_str(), row.address.as_str()))
        .collect();
    let refusals = ["notes/beyond", "notes/gone", "notes/..", "..", "/"]
        .map(|at| get(&daemon, &format!("/v1/notebook-level?at={at}")).unwrap())
        .map(|reply| (reply.status, reply.error().unwrap().message));
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"]).unwrap();
    let token = daemon.token_of(&agent).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon
        .call_with("GET", path, &as_agent, None::<&()>)
        .unwrap();
    assert_eq!(rows, [("a b", "notes/a%20b"), ("plan.md", "notes/plan.md")]);
    assert_eq!(
        refusals,
        [(); 5].map(|()| (404, "no such folder".to_owned()))
    );
    assert_eq!(refused.status, 403);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_what_the_human_opened_last_over_a_restart_and_for_them_alone() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (mut daemon, _root) = serving(0o755).unwrap();
    let path = "/v1/notebook-opened";
    let said = |address: &str| serde_json::json!({ "idempotencyKey": "k", "address": address });
    let [opened, outside] = ["notes/plan.md", "../secret.txt"]
        .map(|address| daemon.call("POST", path, Some(&said(address))).unwrap());
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"]).unwrap();
    let token = daemon.token_of(&agent).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let clear = format!("{path}/clear");
    let refused = [
        daemon.call_with("GET", path, &as_agent, None::<&()>),
        daemon.call_with("POST", path, &as_agent, Some(&said("notes/plan.md"))),
        daemon.call_with("POST", &clear, &as_agent, Some(&said("notes/plan.md"))),
    ]
    .map(|reply| reply.unwrap().status);
    daemon.crash().unwrap();
    daemon.restart().unwrap();
    let last = |daemon: &Daemon| -> Vec<String> {
        let answer: NotebookOpened = get(daemon, path).unwrap().json().unwrap();
        answer.files.into_iter().map(|file| file.address).collect()
    };
    let kept = last(&daemon);
    let cleared = daemon.call("POST", &clear, Some(&said("notes/plan.md")));
    assert_eq!((opened.status, outside.status), (200, 404));
    assert_eq!(refused, [403; 3]);
    assert_eq!(kept, ["notes/plan.md"]);
    assert_eq!((cleared.unwrap().status, last(&daemon)), (200, vec![]));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_a_file_pinned_over_a_restart_and_by_the_human_s_word_alone() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (mut daemon, _root) = serving(0o755).unwrap();
    let given = daemon.started("task", "claude-code", "worker").unwrap();
    let shown = get(&daemon, &format!("/v1/tasks/{}", given.task)).unwrap();
    let folder = PathBuf::from(shown.json::<TaskDetail>().unwrap().folder.unwrap());
    for name in ["plan.md", "status.html"] {
        fs::write(folder.join(name), name).unwrap();
    }
    let path = format!("/v1/tasks/{}/files", given.task);
    let list = |daemon: &Daemon| -> FolderFiles { get(daemon, &path).unwrap().json().unwrap() };
    let page = list(&daemon).files.pop().unwrap().address;
    let said = |pinned: bool| serde_json::json!({ "idempotencyKey": "k", "address": page, "pinned": pinned });
    let pins = "/v1/notebook-pins";
    let by_human = daemon.call("POST", pins, Some(&said(true))).unwrap().status;
    let token = daemon.token_of(given.id()).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let by_agent = daemon.call_with("POST", pins, &as_agent, Some(&said(false)));
    daemon.crash().unwrap();
    daemon.restart().unwrap();
    assert!(page.ends_with("/status.html"), "{page}");
    assert_eq!((by_human, by_agent.unwrap().status), (200, 403));
    assert_eq!(list(&daemon).pinned, std::slice::from_ref(&page));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_what_the_human_decides_on_a_page_to_its_agent_and_no_agent_s_word_for_theirs() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let given = daemon.started("task", "claude-code", "worker").unwrap();
    daemon.agent_running(given.id()).unwrap();
    let shown = get(&daemon, &format!("/v1/tasks/{}", given.task)).unwrap();
    let folder = PathBuf::from(shown.json::<TaskDetail>().unwrap().folder.unwrap());
    let page = "<h2 data-decision='Go on?'>Go</h2><p data-option=Yes>y<p data-option=No>n";
    fs::write(folder.join("plan.html"), page).unwrap();
    let files = get(&daemon, &format!("/v1/tasks/{}/files", given.task)).unwrap();
    let files = files.json::<FolderFiles>().unwrap().files;
    let address = &files
        .iter()
        .find(|it| it.path == "plan.html")
        .unwrap()
        .address;
    let path = format!("/v1/notebook-decisions/{address}");
    let asks: PageDecisions = get(&daemon, &path).unwrap().json().unwrap();
    let answers = serde_json::json!({
        "idempotencyKey": "k", "address": address, "agentId": given.id(),
        "answers": [{ "shown": asks.decisions[0].shown, "pick": "No", "words": "wait a week" }],
    });
    let route = "/v1/notebook-answers";
    let token = daemon.token_of(given.id()).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = [
        daemon.call_with("GET", &path, &as_agent, None::<&()>),
        daemon.call_with("POST", route, &as_agent, Some(&answers)),
        daemon.call("POST", route, Some(&serde_json::json!({ "answers": [] }))),
    ]
    .map(|reply| reply.unwrap().status);
    let sent = daemon.call("POST", route, Some(&answers)).unwrap().status;
    wait_within("the answers in the agent's turn", UP, || {
        let told = r#"1. \"Go on?\"\n> Picked: \"No\"\n> Wrote: wait a week"#;
        Ok(model.requests().iter().any(|it| it.contains(told)))
    })
    .unwrap();
    assert_eq!((refused, sent), ([403, 403, 400], 200));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn finds_a_folder_by_what_its_file_says_for_the_human_alone_at_an_address_that_opens_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (daemon, root) = serving(0o755).unwrap();
    let page = "<h2>The bar</h2><p>Its <b>reload</b> button.</p>";
    fs::write(root.join("notes/bar.html"), page).unwrap();
    let run = || -> Res<_> {
        let path = "/v1/search?find=reload%20button";
        let found: Search = get(&daemon, path)?.json()?;
        let by_name: Search = get(&daemon, "/v1/search?find=bar.html")?.json()?;
        let name = by_name.names.first().ok_or("no name")?;
        let named = name.file.as_ref().map(|file| file.address.clone());
        let result = found.results.first().ok_or("nothing found")?;
        let hit = result.hit.as_ref().ok_or("no place")?;
        let file = hit.file.as_ref().ok_or("no file")?;
        let opened = get(&daemon, &format!("/v1/files/{}", file.address))?;
        let agent = daemon.started("task", "claude-code", "worker")?;
        let token = daemon.token_of(agent.id())?;
        let as_agent = [("bazhen-agent-token", token.as_str())];
        let refused = daemon.call_with("GET", path, &as_agent, None::<&()>)?;
        Ok((
            (result.part, hit.under.clone(), hit.line.clone()),
            named == Some(file.address.clone()),
            (found.results.len(), found.left_out, found.out_of_time),
            opened.text(),
            refused.status,
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            (
                SearchPart::Text,
                Some("The bar".to_owned()),
                "Its reload button.".to_owned()
            ),
            true,
            (1, 0, false),
            page.to_owned(),
            403,
        )
    );
}

/// The folders beside `notes/`'s files that hold a copy with `text` in it. A name that begins with a
/// dot is a copy the daemon is still writing, which gets its own name once it is whole.
fn kept(root: &std::path::Path, text: &str) -> Res<Vec<String>> {
    let mut kept = Vec::new();
    for beside in ["handoffs", "old-decisions", "mine"] {
        let Ok(copies) = fs::read_dir(root.join("notes").join(beside)) else {
            continue;
        };
        for copy in copies {
            let copy = copy?;
            if copy.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            if fs::read_to_string(copy.path())?.contains(text) {
                kept.push(beside.to_owned());
            }
        }
    }
    Ok(kept)
}

/// The rules docs/notebook.md gives to copy.
const HANDOFFS_AND_DECISIONS: &str = r#"
[[keep]]
files = "**/handoff.md"
to = "handoffs/{date}.md"

[[keep]]
files = "**/standing-decisions.md"
to = "old-decisions/{date}.md"
"#;

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_files_changed_while_no_daemon_ran_by_the_user_s_rules_and_only_theirs() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (mut daemon, root) = serving(0o755).unwrap();
    let mut change = |text: &str, rules: &str, copies: usize| -> Res<Vec<String>> {
        daemon.crash()?;
        for name in ["handoff.md", "standing-decisions.md", "plan.md"] {
            let path = root.join("notes").join(name);
            fs::write(&path, text)?;
            let old = SystemTime::now() - Duration::from_mins(10);
            fs::File::options()
                .write(true)
                .open(path)?
                .set_modified(old)?;
        }
        let notebook = format!("[notebook]\npath = \"{}\"\n{rules}", root.display());
        daemon.write_config(&notebook)?;
        daemon.restart()?;
        wait_within("the copies", UP, || Ok(kept(&root, text)?.len() >= copies))?;
        kept(&root, text)
    };
    let two = change("FIRST", HANDOFFS_AND_DECISIONS, 2).unwrap();
    let mine = "[[keep]]\nfiles = \"notes/plan.md\"\nto = \"mine/{date}.md\"\n";
    let one = change("SECOND", mine, 1).unwrap();
    assert_eq!(
        (two, one),
        (
            vec!["handoffs".to_owned(), "old-decisions".to_owned()],
            vec!["mine".to_owned()],
        )
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_file_for_an_old_version_by_the_user_s_rules_and_none_without_one() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (mut daemon, root) = serving(0o755).unwrap();
    for beside in ["handoffs", "old-decisions"] {
        let folder = root.join("notes").join(beside);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("2026-12-24.md"), "OLD").unwrap();
    }
    let marked = |daemon: &Daemon| -> Res<Vec<String>> {
        let listed: Notebook = get(daemon, "/v1/notebook")?.json()?;
        let files = listed.folders.into_iter().flat_map(|folder| folder.files);
        let mut marked: Vec<_> = files.filter(|file| file.kept).map(|f| f.path).collect();
        marked.sort();
        Ok(marked)
    };
    let without = marked(&daemon).unwrap();
    let notebook = format!("[notebook]\npath = \"{}\"\n", root.display());
    daemon.crash().unwrap();
    daemon
        .write_config(&format!("{notebook}{HANDOFFS_AND_DECISIONS}"))
        .unwrap();
    daemon.restart().unwrap();
    assert_eq!(
        (without, marked(&daemon).unwrap()),
        (
            vec![],
            vec![
                "handoffs/2026-12-24.md".to_owned(),
                "old-decisions/2026-12-24.md".to_owned()
            ],
        )
    );
}
