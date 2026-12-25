//! The git worktrees agents started on tasks work in, in a repository of the test's own.

use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{Daemon, LAUNCHED, Res, Started, printed_after};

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
    git(&work, &["init", "--quiet", "-b", "trunk"])?;
    git(&work, &["commit", "--quiet", "--allow-empty", "-m", "one"])?;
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
