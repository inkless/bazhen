//! Bazhen from an install: its four programs in one flat folder with no checkout near it, the
//! person's own or root's, started by its path or through a link on the `PATH`. And what each says
//! of a program that isn't there, which in an install is never to be built.

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{Daemon, Ran, Res, lay_flat, wait_until};

/// The folder of root's that tests/page/owned-by-root.sh makes, which this test's user can't write.
pub(super) fn roots() -> Res<PathBuf> {
    let folder = PathBuf::from(
        std::env::var_os("BZ_ROOTS_PROGRAMS").ok_or("run by tests/page/owned-by-root.sh")?,
    );
    for path in [folder.clone(), folder.join("bazhen-daemon")] {
        if fs::metadata(&path)?.uid() != 0 {
            return Err(format!("{} isn't root's", path.display()).into());
        }
    }
    let ours = folder.join("ours");
    if fs::write(&ours, "").is_ok() {
        return Err(format!("{} could be written", ours.display()).into());
    }
    Ok(folder)
}

fn started(daemon: &mut Daemon) -> Res<()> {
    let ran = daemon.cli_start(&[])?;
    if ran.code == Some(0) {
        Ok(())
    } else {
        Err(format!("bazhen start: {ran:?}").into())
    }
}

fn page(daemon: &Daemon) -> Res<(u16, String)> {
    let page = daemon.browser("GET", "/", &[], None::<&()>)?;
    Ok((page.status, page.text()))
}

fn opens_a_shell(daemon: &Daemon) -> Res<()> {
    let shell = daemon.open_shell(json!({}))?;
    wait_until("the shell's terminal", || daemon.terminal_open(&shell))
}

/// Starts `daemon` and uses it as a person does: the page, a shell, and an agent, a stand-in for
/// Claude Code, that reports through its hook. Then doctor finds nothing wrong, and says who put
/// Bazhen in `folder`.
fn works(daemon: &mut Daemon, folder: &Path, by: &str) -> Res<()> {
    started(daemon)?;
    assert_eq!(page(daemon)?.0, 200);
    opens_a_shell(daemon)?;
    let (agent, _) = daemon.running_program(&["sleep", "600"])?;
    daemon.agent_running(&agent)?;
    let doctor = daemon.bazhen(&["doctor"])?;
    // The packed build adds the commit it was made from to a version between releases.
    let version = env!("CARGO_PKG_VERSION");
    let said = doctor.stdout.strip_prefix("bazhen ").unwrap_or_default();
    let commit = said.strip_prefix(version).unwrap_or_default();
    assert_eq!(
        commit.starts_with('+'),
        version.ends_with("-dev"),
        "{doctor:?}"
    );
    assert!(said.starts_with(version), "{doctor:?}");
    let says = format!("installed by: {by}, in {}", folder.display());
    assert!(doctor.stdout.lines().any(|line| line == says), "{doctor:?}");
    // A container has no systemd to keep terminals apart, and no Codex.
    let warned: Vec<&str> = doctor
        .stdout
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("warning: "))
        .filter(|why| !why.starts_with("Codex ") && !why.starts_with("one terminal's "))
        .collect();
    assert_eq!((doctor.code, warned), (Some(0), vec![]), "{doctor:?}");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_from_a_folder_of_the_persons_own_by_its_path_and_through_a_link() {
    bazhen_test_signal::require_sandbox().unwrap();
    for linked in [false, true] {
        let mut daemon = Daemon::installed(Some(r#"{"by":"archive"}"#)).unwrap();
        let folder = daemon.home.join("tools/bazhen");
        if linked {
            daemon.cli = daemon.linked_cli();
        }
        works(&mut daemon, &folder, "hand, from an archive").unwrap();
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_from_a_folder_of_roots_by_its_path_and_through_a_link() {
    bazhen_test_signal::require_sandbox().unwrap();
    let folder = roots().unwrap();
    for linked in [false, true] {
        let mut daemon = Daemon::installed_at(&folder).unwrap();
        if linked {
            daemon.cli = daemon.linked_cli();
        }
        works(&mut daemon, &folder, "Homebrew").unwrap();
    }
}

/// A start may wait while an update has another version take its place. What that daemon gets from the one
/// it was serves it as a start of its own would.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn works_where_a_start_of_another_version_became_the_one_that_is_installed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let says = r#"{"by":"archive"}"#;
    let mut daemon = Daemon::installed(Some(says)).unwrap();
    let versions = daemon.home.join("share/bazhen-versions");
    for version in ["0.1.0", "0.2.0"] {
        lay_flat(&versions.join(version), "").unwrap();
        fs::write(versions.join(version).join("install.json"), says).unwrap();
    }
    std::os::unix::fs::symlink("0.2.0", versions.join("current")).unwrap();
    daemon.cli = versions.join("0.1.0/bazhen");
    works(
        &mut daemon,
        &versions.join("0.2.0"),
        "hand, from an archive",
    )
    .unwrap();
}

/// An install without `name`, and that file's path.
fn without(name: &str) -> Res<(Daemon, PathBuf)> {
    let daemon = Daemon::installed(Some(r#"{"by":"archive"}"#))?;
    let gone = daemon.home.join("tools/bazhen").join(name);
    fs::remove_file(&gone)?;
    Ok((daemon, gone))
}

/// That `said` names `gone` as what this install lacks, and nothing to build.
fn says_broken(said: &str, gone: &Path) {
    let words = format!(
        "{} isn't there, so this install of Bazhen is broken: install Bazhen again",
        gone.display()
    );
    assert!(said.contains(&words) && !said.contains("make "), "{said}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_to_start_without_its_daemon_or_its_holder_saying_who_mends_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    for name in ["bazhen-daemon", "bazhen-holder"] {
        let (mut daemon, gone) = without(name).unwrap();
        let Ran {
            code,
            stdout,
            stderr,
        } = daemon.cli_start(&[]).unwrap();
        assert_eq!(code, Some(1), "{name}: {stdout}{stderr}");
        says_broken(&format!("{stdout}{stderr}"), &gone);
        let by_agent = daemon.cli_start(&[("BAZHEN_AGENT_ID", "agent_x")]).unwrap();
        let ask = format!(
            "{} isn't there, so this install of Bazhen is broken. Only the person can mend that: \
             ask them.",
            gone.display()
        );
        assert_eq!(by_agent.code, Some(1), "{name}: {by_agent:?}");
        assert!(by_agent.out().contains(&ask), "{name}: {by_agent:?}");
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_without_its_hook_client_and_refuses_agents_saying_to_install_again() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (mut daemon, gone) = without("bazhen-hook").unwrap();
    started(&mut daemon).unwrap();
    opens_a_shell(&daemon).unwrap();
    let refused = daemon.launch_agent("no-hook").unwrap_err().to_string();
    says_broken(&refused, &gone);
    says_broken(&daemon.bazhen(&["doctor"]).unwrap().stdout, &gone);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doctor_says_to_install_again_where_the_agents_bazhen_is_gone() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::installed(Some(r#"{"by":"archive"}"#)).unwrap();
    started(&mut daemon).unwrap();
    let gone = daemon.cli.clone();
    let kept = daemon.home.join("bazhen-kept");
    fs::rename(&gone, &kept).unwrap();
    daemon.cli = kept;
    says_broken(&daemon.bazhen(&["doctor"]).unwrap().stdout, &gone);
}

/// As a package manager does when it puts a newer one elsewhere and cleans up.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn goes_on_serving_its_page_shells_and_agents_once_its_folder_is_gone() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::installed(Some(r#"{"by":"archive"}"#)).unwrap();
    started(&mut daemon).unwrap();
    let kept = daemon.home.join("bazhen-kept");
    fs::rename(&daemon.cli, &kept).unwrap();
    daemon.cli = kept;
    fs::remove_dir_all(daemon.home.join("tools")).unwrap();
    assert_eq!(page(&daemon).unwrap().0, 200);
    opens_a_shell(&daemon).unwrap();
    // Its reports go through the copy of the hook client in the state folder.
    let hook = daemon.home.join("state/hook/bazhen-hook");
    let (agent, _) = daemon.program_reporting(&hook, &["sleep", "600"]).unwrap();
    daemon.agent_running(&agent).unwrap();
}

/// The program at the daemon's kept path for `name`, in the state folder.
fn kept(daemon: &Daemon, name: &str) -> PathBuf {
    let folder = name.strip_prefix("bazhen-").unwrap_or("cli");
    daemon.home.join("state").join(folder).join(name)
}

/// Takes the install's folder away under the running daemon, and keeps its `bazhen` for the test to
/// type, as a person has the newer one.
fn takes_away(daemon: &mut Daemon, folder: &Path) -> Res<()> {
    let typed = daemon.home.join("bazhen-kept");
    fs::copy(folder.join("bazhen"), &typed)?;
    fs::remove_dir_all(folder)?;
    daemon.cli = typed;
    Ok(())
}

/// Puts a stand-in for opencode on the daemon's PATH, whose server only writes down that it ran.
fn stand_in_opencode(daemon: &Daemon) -> Res<()> {
    let program = daemon.home.join("cli/opencode");
    let served = daemon.home.join("opencode-served");
    fs::write(
        &program,
        format!(
            "#!/bin/sh\n[ \"$1\" = serve ] || exit 1\necho ran >> '{}'\nexec cat > /dev/null\n",
            served.display()
        ),
    )?;
    Ok(fs::set_permissions(
        &program,
        fs::Permissions::from_mode(0o755),
    )?)
}

/// Starts an opencode agent keyed by `key`, whose starter gets as far as opencode's server.
fn starts_opencode(daemon: &Daemon, key: &str) -> Res<()> {
    let served = daemon.home.join("opencode-served");
    let ran = || fs::read_to_string(&served).map_or(0, |text| text.lines().count());
    let before = ran();
    daemon.launch_agent_with(json!({ "idempotencyKey": key, "harness": "opencode" }))?;
    wait_until("opencode's server to run", || Ok(ran() > before))
}

/// The answer to a paired page's Look again: its status and what it says.
fn look_again(daemon: &Daemon) -> Res<(u16, String)> {
    let url = daemon.url();
    let page = daemon.pair_browser("Page", &url)?;
    let headers = [("Origin", url.as_str()), ("authorization", page.as_str())];
    let answer = daemon.browser("POST", "/v1/daemon/env/ask", &headers, None::<&()>)?;
    Ok((answer.status, answer.text()))
}

/// What a page's press of Restart is answered, paired or not.
fn press_restart(daemon: &Daemon, pass: Option<&str>) -> Res<u16> {
    let url = daemon.url();
    let mut headers = vec![("Origin", url.as_str())];
    headers.extend(pass.map(|pass| ("authorization", pass)));
    let answer = daemon.browser("POST", "/v1/updates/restart", &headers, None::<&()>)?;
    Ok(answer.status)
}

/// The command stops the daemon that began it, and starts the next.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn restarts_at_a_paired_pages_press_alone_over_a_shell_that_goes_on() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::installed(Some(r#"{"by":"archive"}"#)).unwrap();
    started(&mut daemon).unwrap();
    let shell = daemon.open_shell(json!({})).unwrap();
    wait_until("the shell's terminal", || daemon.terminal_open(&shell)).unwrap();
    let pass = daemon.pair_browser("Page", &daemon.url()).unwrap();
    assert_eq!(press_restart(&daemon, None).unwrap(), 401);
    assert_eq!(press_restart(&daemon, Some(&pass)).unwrap(), 200);
    // Only the daemon that gave a pass knows it.
    let headers = [("authorization", pass.as_str())];
    wait_until("another daemon to answer", || {
        let state = daemon.browser("GET", "/v1/state", &headers, None::<&()>);
        Ok(state.is_ok_and(|answer| answer.status == 401))
    })
    .unwrap();
    wait_until("the shell's terminal", || daemon.terminal_open(&shell)).unwrap();
}

/// That the agent's tools answer: they say which agent it is.
fn tools_answer(daemon: &Daemon, model: &FakeResponses, agent: &LaunchAgentResponse) -> Res<()> {
    let (said, asked) = daemon.called(model, agent, "agents_whoami")?;
    if said.contains(agent.agent_id.as_str()) && !asked {
        return Ok(());
    }
    Err(format!("{}'s tools: {said}, asked: {asked}", agent.agent_id).into())
}

/// Has `before`, an agent from before its folder went, and new ones, named after `key`, use what
/// they run of Bazhen, and has the login shell asked again both ways.
fn goes_on(
    daemon: &Daemon,
    model: &FakeResponses,
    before: &LaunchAgentResponse,
    key: &str,
) -> Res<()> {
    tools_answer(daemon, model, before)?;
    tools_answer(
        daemon,
        model,
        &daemon.launch_codex(&format!("{key}-codex"), None)?,
    )?;
    starts_opencode(daemon, &format!("{key}-opencode"))?;
    let refreshed = daemon.bazhen(&["env", "refresh"])?;
    let again = look_again(daemon)?;
    if (refreshed.code, again.0) == (Some(0), 200) {
        return Ok(());
    }
    Err(format!("env refresh: {refreshed:?}; Look again: {again:?}").into())
}

/// Stops Bazhen, and starts it from the install in `folder`: the agents' and the login shell's
/// programs are that one's.
fn starts_from(daemon: &mut Daemon, folder: &Path) -> Res<()> {
    let stopped = daemon.bazhen(&["stop"])?;
    if stopped.code != Some(0) {
        return Err(format!("bazhen stop: {stopped:?}").into());
    }
    daemon.cli = folder.join("bazhen");
    started(daemon)?;
    for name in ["bazhen", "bazhen-daemon", "bazhen-hook"] {
        let (ours, theirs) = (kept(daemon, name), fs::read(folder.join(name))?);
        // The daemon's own is put there once it serves.
        wait_until("the kept program to be the new one", || {
            Ok(fs::read(&ours).is_ok_and(|bytes| bytes == theirs))
        })?;
    }
    Ok(())
}

/// Removes the folder, as a package manager does that puts a newer one elsewhere, and starts from
/// that one after.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn goes_on_with_agents_tools_and_the_login_shell_once_its_folder_is_gone() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::installed_codex_on(&model).unwrap();
    stand_in_opencode(&daemon).unwrap();
    let run = |daemon: &mut Daemon| -> Res<()> {
        started(daemon)?;
        let before = daemon.launch_codex("before", None)?;
        let folder = daemon.home.join("tools/bazhen");
        takes_away(daemon, &folder)?;
        goes_on(daemon, &model, &before, "gone")?;
        let newer = daemon.home.join("tools/newer");
        lay_flat(&newer, "newer")?;
        starts_from(daemon, &newer)?;
        goes_on(daemon, &model, &before, "newer")
    };
    let ran = run(&mut daemon);
    daemon.explained(ran).unwrap();
}

/// Puts another build in the folder's place, as an unpacked archive does.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn goes_on_with_its_own_build_once_another_is_in_its_folder_until_it_starts_from_that() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::installed_codex_on(&model).unwrap();
    stand_in_opencode(&daemon).unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        started(daemon)?;
        let before = daemon.launch_codex("before", None)?;
        let folder = daemon.home.join("tools/bazhen");
        let own = fs::read(folder.join("bazhen"))?;
        fs::remove_dir_all(&folder)?;
        lay_flat(&folder, "newer")?;
        goes_on(daemon, &model, &before, "replaced")?;
        let same = fs::read(kept(daemon, "bazhen"))? == own;
        let told = daemon.bazhen(&["doctor"])?.stdout;
        starts_from(daemon, &folder)?;
        goes_on(daemon, &model, &before, "newer")?;
        Ok((same, told, daemon.bazhen(&["doctor"])?.stdout))
    };
    let ran = run(&mut daemon);
    let (same, told, after) = daemon.explained(ran).unwrap();
    let restart = "another build of Bazhen than the daemon that runs";
    assert!(same, "new agents got the build that isn't running");
    assert!(told.contains(restart), "{told}");
    assert!(!after.contains(restart), "{after}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_the_program_that_isnt_there_where_its_own_copy_is_gone_too() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::installed_codex_on(&model).unwrap();
    stand_in_opencode(&daemon).unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        started(daemon)?;
        let [cli, own] = ["bazhen", "bazhen-daemon"].map(|name| kept(daemon, name));
        wait_until("the daemon's own copy", || Ok(own.exists()))?;
        let folder = daemon.home.join("tools/bazhen");
        takes_away(daemon, &folder)?;
        for copy in [&cli, &own] {
            fs::remove_dir_all(copy.parent().ok_or("a copy in no folder")?)?;
        }
        let refused = |harness: &str| {
            let asked = json!({ "idempotencyKey": harness, "harness": harness });
            match daemon.launch_agent_with(asked) {
                Ok(launched) => format!("launched {launched:?}"),
                Err(why) => why.to_string(),
            }
        };
        let agents = ["codex", "opencode"].map(refused);
        let refreshed = daemon.bazhen(&["env", "refresh"])?.out();
        Ok((cli, own, agents, [refreshed, look_again(daemon)?.1]))
    };
    let ran = run(&mut daemon);
    let (cli, own, agents, shells) = daemon.explained(ran).unwrap();
    for (gone, said) in [(&cli, agents), (&own, shells)] {
        let words = format!("{} isn't there", gone.display());
        for said in said {
            assert!(said.contains(&words), "{said}");
        }
    }
}

/// The copy an earlier start kept is of another build, which may not fit this daemon.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_agents_that_run_bazhen_where_its_install_has_none_though_an_older_copy_is_there() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (mut daemon, gone) = without("bazhen").unwrap();
    stand_in_opencode(&daemon).unwrap();
    let older = kept(&daemon, "bazhen");
    fs::create_dir_all(older.parent().unwrap()).unwrap();
    fs::copy(daemon.home.join("tools/bazhen/bazhen-daemon"), &older).unwrap();
    let run = |daemon: &mut Daemon| -> Res<String> {
        let typed = daemon.home.join("typed");
        lay_flat(&typed, "")?;
        daemon.cli = typed.join("bazhen");
        // By its own program: `bazhen start` would start the daemon beside the one typed.
        daemon.restart()?;
        let asked = json!({ "idempotencyKey": "opencode", "harness": "opencode" });
        Ok(match daemon.launch_agent_with(asked) {
            Ok(launched) => format!("launched {launched:?}"),
            Err(why) => why.to_string(),
        })
    };
    let ran = run(&mut daemon);
    let refused = daemon.explained(ran).unwrap();
    assert!(
        refused.contains(&format!("{} isn't there", gone.display())),
        "{refused}"
    );
}
