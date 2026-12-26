//! The git worktrees agents started on tasks work in, in a repository of the test's own.

use std::fs;

use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_protocol::mail::{AttentionKind, AttentionState};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{Daemon, LAUNCHED, Res, Started, UP, printed_after, terminal, wait_within};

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

    let lead = [&task[..], &["--role", "lead", "--dir", &work]].concat();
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

    let review = [&task[..], &["--role", "reviewer", "--in", &first.task]].concat();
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

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_lead_takes_its_workers_worktree_away_once_the_worker_is_closed_and_no_other_agent_can()
-> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let model = FakeAnthropic::start()?;
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])?;
    let work = daemon.work();
    repository(&work)?;
    daemon.make_work_project("app")?;
    let task = ["create", "--title", "t", "--brief", "b"];
    let lead = [&task[..], &["--role", "lead", "--dir", &work]].concat();
    let (lead, _) = starts(&daemon, None, &lead)?;
    let part = [&task[..], &["--parent", &lead.task]].concat();
    let (part, _) = starts(&daemon, Some(lead.id()), &part)?;
    let folder = daemon.shown_agent(part.id())?.cwd;
    let remove = |by: &Started, task: &str| -> Res<_> {
        let ran = daemon.as_agent(by.id(), &["worktrees", "remove", task])?;
        Ok((ran.code, ran.out()))
    };

    let (code, said) = remove(&lead, &part.task)?;
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains(&format!("{folder} stays: ")), "{said}");
    let (code, said) = remove(&part, &lead.task)?;
    assert_eq!(code, Some(1), "{said}");

    let generation = json!({ "generation": 0 });
    let closed = daemon.agent_verb(part.id(), "close", "close-part", generation)?;
    assert_eq!(closed, 200);
    let listed = daemon.as_agent(lead.id(), &["worktrees"])?.out();
    assert!(listed.contains(&format!("{folder}  can go")), "{listed}");
    let (code, said) = remove(&lead, &part.task)?;
    assert_eq!(code, Some(0), "{said}");
    assert!(!std::path::Path::new(&folder).exists());
    assert_eq!(git(&work, &["branch", "--list", &part.task])?, "");
    assert_eq!(
        git(
            &work,
            &["branch", "--list", "--format=%(refname:short)", &lead.task]
        )?,
        lead.task
    );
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
    };
    Ok((task, agent))
}

/// Waits until the model is sent `brief`.
fn takes_its_turn(model: &FakeResponses, brief: &str) -> Res<()> {
    wait_within("a turn on its brief", UP, || {
        Ok(model.requests().iter().any(|sent| sent.contains(brief)))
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
        takes_its_turn(&model, "Pin Node.")?;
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
        takes_its_turn(&model, "Pin Node.")?;
        daemon.agent_running(first.agent_id.as_str())?;
        view.close();

        let (_, next) = codex_in(&daemon, &other, "Pin Rust.")?;
        takes_its_turn(&model, "Pin Rust.")?;
        let screen = daemon.screen(&terminal(&next)?)?;
        Ok((stuck(&first)?, screen.contains(QUESTION)))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (vec![AttentionState::Closed], false)
    );
}
