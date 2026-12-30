//! The git worktrees agents started on tasks work in, in a repository of the test's own.

use std::fs;

use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_protocol::changes::{AgentChangesResponse, FileChange};
use bazhen_protocol::mail::{AttentionKind, AttentionState};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{
    Daemon, LAUNCHED, Res, Started, UP, printed_after, ran, requests_on, terminal, wait_until,
    wait_within,
};

/// What git answers `args` in the folder `at`.
fn git(at: &str, args: &[&str]) -> Res<String> {
    let ran = std::process::Command::new("git")
        .args(["-C", at, "-c", "user.name=t"])
        .args(["-c", "user.email=t@example.invalid"])
        .args(args)
        .output()?;
    if !ran.status.success() {
        return Err(String::from_utf8_lossy(&ran.stderr).into_owned().into());
    }
    Ok(String::from_utf8(ran.stdout)?.trim_end().to_owned())
}

/// Makes the folder `at` a repository with one commit.
fn repository(at: &str) -> Res<()> {
    git(at, &["init", "--quiet", "-b", "trunk"])?;
    git(at, &["commit", "--quiet", "--allow-empty", "-m", "one"]).map(drop)
}

/// Has Claude Code trust the repository `at`, and so its worktrees: in one it wasn't told to trust it
/// asks first, and no agent is up.
fn trusts(daemon: &Daemon, at: &str) -> Res<()> {
    let file = daemon.home.join("claude/.claude.json");
    let mut user: serde_json::Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
    user.pointer_mut("/projects")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or("Claude Code's own file has no projects")?
        .insert(at.to_owned(), json!({ "hasTrustDialogAccepted": true }));
    Ok(fs::write(file, user.to_string())?)
}

/// The agent a `tasks` command run by `by`, or the human, starts, and what it printed.
fn starts(daemon: &Daemon, by: Option<&str>, args: &[&str]) -> Res<(Started, String)> {
    let args = [&["tasks"], args, &["--launch", "claude-code"]].concat();
    let ran = match by {
        Some(agent) => daemon.as_agent(agent, &args)?,
        None => daemon.bazhen_within(&args, &[], LAUNCHED)?,
    };
    if ran.code != Some(0) {
        return Err(ran.out().into());
    }
    let verb = if args.contains(&"create") {
        "created "
    } else {
        "started "
    };
    let task = match args.get(1..3) {
        Some(["start", task]) => (*task).to_owned(),
        _ => printed_after(&ran.out(), verb)?,
    };
    Ok((daemon.on_its_agent(&task, "claude-code")?, ran.out()))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn each_task_has_a_worktree_its_agents_share_and_a_reviewer_joins_it() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let model = FakeAnthropic::start()?;
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])?;
    let work = daemon.work();
    repository(&work)?;
    daemon.make_work_project("app")?;
    let folder = |agent: &Started| -> Res<String> { Ok(daemon.shown_agent(agent.id())?.cwd) };
    let task = ["create", "--title", "t", "--brief", "b"];

    let lead = [&task[..], &["--as", "lead", "--dir", &work]].concat();
    let (lead, told) = starts(&daemon, None, &lead)?;
    let leads = folder(&lead)?;
    assert!(told.contains(&leads), "{told}");
    assert!(
        leads.contains(&format!("/worktrees/{}/", lead.task)),
        "{leads}"
    );
    assert_eq!(git(&leads, &["branch", "--show-current"])?, lead.task);

    let part = [&task[..], &["--parent", &lead.task]].concat();
    let (first, _) = starts(&daemon, Some(lead.id()), &part)?;
    let parts = folder(&first)?;
    assert_ne!(parts, leads);
    assert_eq!(git(&parts, &["branch", "--show-current"])?, first.task);
    git(&parts, &["commit", "--quiet", "--allow-empty", "-m", "two"])?;

    let review = [&task[..], &["--as", "reviewer", "--in", &first.task]].concat();
    let (reviewer, _) = starts(&daemon, Some(lead.id()), &review)?;
    assert_eq!(folder(&reviewer)?, parts);

    let generation = json!({ "generation": 0 });
    let closed = daemon.agent_verb(first.id(), "close", "close-first", generation)?;
    assert_eq!(closed, 200);
    let (next, _) = starts(&daemon, Some(lead.id()), &["start", &first.task])?;
    assert_eq!(folder(&next)?, parts);
    assert_eq!(git(&parts, &["log", "-1", "--format=%s"])?, "two");

    let plain = [&task[..], &["--no-worktree", "--dir", &work]].concat();
    let (plain, _) = starts(&daemon, None, &plain)?;
    assert_eq!(folder(&plain)?, work);
    Ok(())
}

/// Whoever starts it is in the folder of another project, and names none.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_task_started_from_another_projects_folder_has_a_worktree_of_its_own_projects_repository()
-> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let model = FakeAnthropic::start()?;
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])?;
    let work = daemon.work();
    let other = daemon.home.join("other").display().to_string();
    fs::create_dir(&other)?;
    for of in [&work, &other] {
        repository(of)?;
    }
    trusts(&daemon, &other)?;
    daemon.make_work_project("app")?;
    let made = daemon.bazhen(&["projects", "add", "lark", &other])?;
    assert_eq!(made.code, Some(0), "{}", made.out());
    let task = ["create", "--title", "t", "--brief", "b"];
    let (starter, _) = starts(&daemon, None, &[&task[..], &["--dir", &work]].concat())?;
    let in_lark = [&["tasks"], &task[..], &["--project", "lark"]].concat();
    for by in [None, Some(starter.id())] {
        let open = daemon.bazhen(&in_lark)?.out();
        let open = printed_after(&open, "created ")?;
        let (agent, told) = starts(&daemon, by, &["start", &open])?;
        let folder = daemon.shown_agent(agent.id())?.cwd;
        assert!(
            folder.ends_with(&format!("/worktrees/{open}/other")),
            "{folder}"
        );
        assert!(told.contains("the folder of the project lark"), "{told}");
    }
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_takes_anothers_worktree_away_once_that_one_is_closed_whoever_launched_it() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let model = FakeAnthropic::start()?;
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])?;
    let work = daemon.work();
    repository(&work)?;
    daemon.make_work_project("app")?;
    let task = ["create", "--title", "t", "--brief", "b"];
    let lead = [&task[..], &["--as", "lead", "--dir", &work]].concat();
    let (lead, _) = starts(&daemon, None, &lead)?;
    let part = [&task[..], &["--parent", &lead.task]].concat();
    let (part, _) = starts(&daemon, Some(lead.id()), &part)?;
    let folder = daemon.shown_agent(lead.id())?.cwd;
    let remove = || -> Res<_> {
        let ran = daemon.as_agent(part.id(), &["worktrees", "remove", &lead.task])?;
        Ok((ran.code, ran.out()))
    };

    let (code, said) = remove()?;
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains(&format!("{folder} stays: ")), "{said}");

    let generation = json!({ "generation": 0 });
    let closed = daemon.agent_verb(lead.id(), "close", "close-lead", generation)?;
    assert_eq!(closed, 200);
    let listed = daemon.as_agent(part.id(), &["worktrees"])?.out();
    assert!(listed.contains(&format!("{folder}  can go")), "{listed}");
    let (code, said) = remove()?;
    assert_eq!(code, Some(0), "{said}");
    assert!(!std::path::Path::new(&folder).exists());
    assert_eq!(git(&work, &["branch", "--list", &lead.task])?, "");
    let left = ["branch", "--list", "--format=%(refname:short)", &part.task];
    assert_eq!(git(&work, &left)?, part.task);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn one_task_works_in_two_repositories_and_both_worktrees_go_once_their_commits_are_merged()
-> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let model = FakeAnthropic::start()?;
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])?;
    let work = daemon.work();
    let other = daemon.home.join("other").display().to_string();
    fs::create_dir(&other)?;
    for of in [&work, &other] {
        repository(of)?;
    }
    daemon.make_work_project("app")?;
    let task = ["create", "--title", "t", "--brief", "b", "--dir", &work];
    let (agent, _) = starts(&daemon, None, &task)?;
    let first = daemon.shown_agent(agent.id())?.cwd;

    let made = daemon.as_agent(agent.id(), &["worktrees", "create", &other, "--json"])?;
    let made: serde_json::Value = serde_json::from_str(&made.out())?;
    let second = made["folder"].as_str().ok_or("no folder")?.to_owned();
    assert!(
        second.ends_with(&format!("/worktrees/{}/other", agent.task)),
        "{second}"
    );
    for at in [&first, &second] {
        git(at, &["commit", "--quiet", "--allow-empty", "-m", "two"])?;
    }
    let listed = daemon.bazhen(&["worktrees"])?.out();
    let open = format!("agent {} isn't closed", agent.task);
    assert_eq!(listed.matches(&open).count(), 2, "{listed}");
    // In a repository's own folder, and in a worktree of it, only its own.
    for (at, its) in [(&other, &second), (&first, &first)] {
        let mut list = daemon.cli_command(&["worktrees"]);
        let listed = ran(list.current_dir(at), UP, "bazhen worktrees")?.stdout;
        let lines: Vec<_> = listed.lines().collect();
        assert_eq!(lines.len(), 2, "{listed}");
        assert!(lines[0].contains(its.as_str()), "{listed}");
        assert_eq!(
            lines[1],
            "1 more in another repository: bazhen worktrees --all"
        );
    }

    let generation = json!({ "generation": 0 });
    assert_eq!(
        daemon.agent_verb(agent.id(), "close", "close-it", generation)?,
        200
    );
    let remove = || -> Res<_> { daemon.bazhen(&["worktrees", "remove", &agent.task]) };
    git(&work, &["merge", "--quiet", "--ff-only", &agent.task])?;
    let half = remove()?;
    assert_eq!(half.code, Some(1), "{}", half.out());
    let there = || [&first, &second].map(|at| std::path::Path::new(at).exists());
    assert_eq!(there(), [false, true]);
    git(&other, &["merge", "--quiet", "--ff-only", &agent.task])?;
    let rest = remove()?;
    assert_eq!(rest.code, Some(0), "{}", rest.out());
    assert_eq!(there(), [false, false]);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_finished_tasks_worktrees_go_by_themselves_once_its_agent_is_closed() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let model = FakeAnthropic::start()?;
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])?;
    let work = daemon.work();
    let other = daemon.home.join("other").display().to_string();
    fs::create_dir(&other)?;
    for of in [&work, &other] {
        repository(of)?;
    }
    daemon.make_work_project("app")?;
    let task = ["create", "--title", "t", "--brief", "b", "--dir", &work];
    let (agent, _) = starts(&daemon, None, &task)?;
    let first = daemon.shown_agent(agent.id())?.cwd;
    let second = daemon.as_agent(agent.id(), &["worktrees", "create", &other, "--json"])?;
    let second: serde_json::Value = serde_json::from_str(&second.out())?;
    let second = second["folder"].as_str().ok_or("no folder")?;
    let done = daemon.as_agent(agent.id(), &["tasks", "done", "--note", "n"])?;
    assert_eq!(done.code, Some(0), "{}", done.out());

    let generation = json!({ "generation": 0 });
    assert_eq!(
        daemon.agent_verb(agent.id(), "close", "close-it", generation)?,
        200
    );
    // The folder both are in goes last, after the branches.
    let both = std::path::Path::new(&first).parent().ok_or("no folder")?;
    assert!(std::path::Path::new(second).starts_with(both), "{second}");
    wait_until("both worktrees gone", || Ok(!both.exists()))?;
    let branch = ["branch", "--list", &agent.task];
    assert_eq!([git(&work, &branch)?, git(&other, &branch)?], ["", ""]);
    Ok(())
}

/// What Codex asks before it runs in a repository it wasn't told to trust.
const QUESTION: &str = "Trust this folder?";

/// Starts Codex on a task with `brief` in the repository `repo`: the task, and the agent on it.
fn codex_in(daemon: &Daemon, repo: &str, brief: &str) -> Res<(String, LaunchAgentResponse)> {
    let args = ["tasks", "create", "--title", "t", "--brief", brief];
    let args = [&args[..], &["--dir", repo, "--launch", "codex"]].concat();
    let ran = daemon.bazhen_within(&args, &[], LAUNCHED)?;
    let task = printed_after(&ran.out(), "created ")?;
    let on = daemon.task_detail(&task)?.assignments.into_iter().next();
    let agent_id = on.ok_or("nobody is on it")?.agent_id;
    let terminal_id = daemon.shown_agent(agent_id.as_str())?.terminal_id;
    let agent = LaunchAgentResponse {
        agent_id,
        terminal_id,
        event_ids: Vec::new(),
        model: None,
        effort: None,
        effort_unchecked: false,
    };
    Ok((task, agent))
}

/// Waits until the model is sent `brief` on the agent's thread: Codex's request for a title, on
/// another, may carry it too.
fn takes_its_turn(
    daemon: &Daemon,
    model: &FakeResponses,
    agent: &LaunchAgentResponse,
    brief: &str,
) -> Res<()> {
    wait_within("a turn on its brief", UP, || {
        let thread = daemon.shown_agent(agent.agent_id.as_str())?.external_ref;
        let turns = thread.map(|thread| requests_on(model, &thread.id));
        Ok(turns.is_some_and(|turns| turns.iter().any(|sent| sent.contains(brief))))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn codex_works_in_a_worktree_of_a_repository_it_trusts_asking_nothing() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let work = daemon.work();
    let run = || -> Res<_> {
        repository(&work)?;
        let (task, agent) = codex_in(&daemon, &work, "Pin Node.")?;
        takes_its_turn(&daemon, &model, &agent, "Pin Node.")?;
        let cwd = daemon.shown_agent(agent.agent_id.as_str())?.cwd;
        let done = json!({ "task": task, "note": "Pinned." });
        let (_, asked) = daemon.called_with(&model, &agent, "tasks_done", &done)?;
        let screen = daemon.screen(&terminal(&agent)?)?;
        Ok((
            cwd.contains(&format!("/worktrees/{task}/")),
            asked || screen.contains(QUESTION),
        ))
    };
    assert_eq!(daemon.explained(run()).unwrap(), (true, false));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn codex_asks_once_for_all_worktrees_of_a_repository_and_the_human_is_told_it_waits() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "[agents]\nstart_deadline_seconds = 2\n").unwrap();
    // Beside the work directory, which alone is trusted.
    let other = daemon.home.join("other").display().to_string();
    let stuck = |agent: &LaunchAgentResponse| -> Res<Vec<AttentionState>> {
        let told = daemon.state()?.attention.into_iter();
        Ok(told
            .filter(|a| a.agent_id == agent.agent_id && a.kind == AttentionKind::StuckStarting)
            .map(|a| a.state)
            .collect())
    };
    let run = || -> Res<_> {
        fs::create_dir(&other)?;
        repository(&other)?;
        let (_, first) = codex_in(&daemon, &other, "Pin Node.")?;
        daemon.agent_shows(&first, QUESTION)?;
        wait_within("the human told", UP, || {
            Ok(stuck(&first)? == [AttentionState::Open])
        })?;
        let view = daemon.view(&terminal(&first)?, AttachmentMode::Interactive)?;
        view.drive()?;
        // Trusting it is the answer already chosen.
        view.type_text("\r")?;
        takes_its_turn(&daemon, &model, &first, "Pin Node.")?;
        daemon.agent_running(first.agent_id.as_str())?;
        view.close();

        let (_, next) = codex_in(&daemon, &other, "Pin Rust.")?;
        takes_its_turn(&daemon, &model, &next, "Pin Rust.")?;
        let screen = daemon.screen(&terminal(&next)?)?;
        Ok((stuck(&first)?, screen.contains(QUESTION)))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (vec![AttentionState::Closed], false)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agents_changes_are_its_branchs_commits_and_what_isnt_committed_yet() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let model = FakeAnthropic::start()?;
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])?;
    let work = daemon.work();
    repository(&work)?;
    daemon.make_work_project("app")?;
    let task = ["create", "--title", "t", "--brief", "b", "--dir", &work];
    let (agent, _) = starts(&daemon, None, &task)?;
    let folder = daemon.shown_agent(agent.id())?.cwd;
    let changes = |agent: &str| {
        let path = format!("/v1/agents/{agent}/changes");
        daemon.call("GET", &path, None::<&()>)
    };
    let before: AgentChangesResponse = changes(agent.id())?.json()?;
    assert!(before.in_repository);
    assert_eq!(
        (before.folder, before.repositories),
        (folder.clone(), vec![])
    );

    fs::write(format!("{folder}/kept"), "k\n")?;
    git(&folder, &["add", "kept"])?;
    git(&folder, &["commit", "--quiet", "-m", "two"])?;
    fs::write(format!("{folder}/new"), "n\n")?;
    let after: AgentChangesResponse = changes(agent.id())?.json()?;
    let [repository] = &after.repositories[..] else {
        return Err(format!("{after:?}").into());
    };
    assert_eq!((&repository.folder, &repository.failed), (&folder, &None));
    let files: Vec<_> = repository
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.change, file.added))
        .collect();
    let added = FileChange::Added;
    assert_eq!(files, [("kept", added, Some(1)), ("new", added, Some(1))]);
    assert_eq!(changes("agent_none")?.status, 404);
    Ok(())
}
