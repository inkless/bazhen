//! Bazhen from an install: its four programs in one flat folder with no checkout near it, the
//! person's own or root's, started by its path or through a link on the `PATH`. And what each says
//! of a program that isn't there, which in an install is never to be built.

use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::support::{Daemon, Ran, Res, wait_until};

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
