//! `bazhen install`: what it puts in the person's home, what it says of it, and whom it refuses. Each
//! run is of a copy of the CLI in a folder with stand-ins for the programs beside it, and the home is the
//! scene's own.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use bazhen::bazhen_protocol::{agents, daemon};
use serde_json::{Value, json};

use crate::support::fixtures::AGENT;
use crate::support::{Ran, Res, Scene, cli_beside};

const ONLY_THE_PERSON: &str = "Only the person can do that: ask them.\n";
const TO_START: &str = "To start it: bazhen start\n";

/// A scene whose daemon isn't there, and a Bazhen that was unpacked in it.
struct Unpacked {
    s: Scene,
    cli: PathBuf,
    version: String,
}

impl Unpacked {
    fn new() -> Res<Self> {
        let mut s = Scene::new()?;
        s.daemon.stop();
        let folder = s.root.join("unpacked");
        let cli = cli_beside(&folder, Some("#!/bin/sh\n"))?;
        fs::copy(folder.join("bazhen-daemon"), folder.join("bazhen-holder"))?;
        fs::copy(folder.join("bazhen-daemon"), folder.join("bazhen-hook"))?;
        fs::write(folder.join("licences.txt"), "all of them\n")?;
        fs::write(folder.join("install.json"), "{\"by\": \"archive\"}\n")?;
        let said = s.run_of(&cli, &["--version"], &[])?.stdout;
        let version = said.trim().strip_prefix("bazhen ").ok_or("no version")?;
        let version = version.to_owned();
        Ok(Self { s, cli, version })
    }

    fn root(&self) -> PathBuf {
        self.s.root.join(".local/share/bazhen-versions")
    }

    fn command(&self) -> PathBuf {
        self.s.root.join(".local/bin/bazhen")
    }

    /// Runs `install` with `~/.local/bin` first on the `PATH`.
    fn install(&self, args: &[&str]) -> Res<Ran> {
        self.install_with(args, &[])
    }

    fn install_with(&self, args: &[&str], env: &[(&str, &str)]) -> Res<Ran> {
        let bin = self.s.root.join(".local/bin");
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let home = self.s.home.display().to_string();
        let mut all = vec![("PATH", path.as_str()), ("BAZHEN_HOME", home.as_str())];
        all.extend(env);
        self.s
            .run_of(&self.cli, &[&["install"], args].concat(), &all)
    }
}

fn says(stdout: String) -> Ran {
    Ran {
        code: 0,
        stdout,
        stderr: String::new(),
    }
}

fn refuses(stderr: String) -> Ran {
    Ran {
        code: 1,
        stdout: String::new(),
        stderr,
    }
}

#[test]
fn puts_itself_in_place_with_the_command_and_a_second_time_finds_it_there() -> Res<()> {
    let u = Unpacked::new()?;
    let version = &u.version;
    assert_eq!(
        u.install(&[])?,
        says(format!(
            "Bazhen {version} is in ~/.local/share/bazhen-versions, and `bazhen` in ~/.local/bin leads \
             to it.\n{TO_START}"
        ))
    );
    let installed = u.command().canonicalize()?;
    assert_eq!(installed, u.root().join(version).join("bazhen"));
    let said = u.s.run_of(&u.command(), &["--version"], &[])?;
    assert_eq!(said.stdout, format!("bazhen {version}\n"));
    let install: Value = serde_json::from_str(&fs::read_to_string(
        installed.with_file_name("install.json"),
    )?)?;
    assert_eq!(install["by"], "bazhen");
    let again = says(format!("{version} is here already.\n{TO_START}"));
    assert_eq!(u.install(&[])?, again);
    // The installed one, asked to install itself.
    assert_eq!(
        u.s.run_of(&u.command(), &["install", "--json"], &[])?.code,
        0
    );
    Ok(())
}

#[test]
fn mends_a_damaged_one_but_never_from_itself() -> Res<()> {
    let u = Unpacked::new()?;
    let version = &u.version;
    u.install(&[])?;
    let folder = u.root().join(version);
    fs::write(folder.join("bazhen-hook"), "cut")?;
    let refused = u.s.run_of(&u.command(), &["install"], &[])?;
    let broken = format!(
        "a file in {} is missing or was changed, so this install of Bazhen is broken: install Bazhen \
         again\n",
        folder.display()
    );
    assert_eq!(refused, refuses(broken));
    assert_eq!(
        u.install(&[])?,
        says(format!(
            "{version} was damaged and is put right.\n{TO_START}"
        ))
    );
    assert_eq!(
        fs::read(folder.join("bazhen-hook"))?,
        fs::read(u.cli.with_file_name("bazhen-hook"))?
    );
    Ok(())
}

#[test]
fn says_for_a_script_where_it_is_and_leaves_the_command_out_when_told() -> Res<()> {
    let u = Unpacked::new()?;
    let ran = u.install(&["--no-command", "--json"])?;
    let said: daemon::AppInstall = serde_json::from_str(&ran.stdout)?;
    let folder = u.root().join(&u.version).display().to_string();
    assert_eq!((said.version, said.folder), (u.version.clone(), folder));
    assert_eq!((ran.code, ran.stdout.lines().count()), (0, 1));
    assert!(u.command().symlink_metadata().is_err());
    assert_eq!(
        u.install(&["--no-command"])?.stdout,
        format!(
            "{} is here already.\nTo start it: ~/.local/share/bazhen-versions/current/bazhen start\n",
            u.version
        )
    );
    Ok(())
}

#[test]
fn leaves_another_command_of_that_name_and_says_what_it_is() -> Res<()> {
    let u = Unpacked::new()?;
    fs::create_dir_all(u.s.root.join(".local/bin"))?;
    symlink("../../src/bazhen", u.command())?;
    assert_eq!(
        u.install(&[])?,
        says(format!(
            "Bazhen {} is in ~/.local/share/bazhen-versions.\n\
             `bazhen` in ~/.local/bin is another one, which leads to ~/src/bazhen. It stays.\n\
             To start it: ~/.local/share/bazhen-versions/current/bazhen start\n",
            u.version
        ))
    );
    assert_eq!(fs::read_link(u.command())?, Path::new("../../src/bazhen"));
    Ok(())
}

#[test]
fn says_how_the_command_gets_on_the_path_in_the_persons_own_shell_and_which_comes_first() -> Res<()>
{
    let u = Unpacked::new()?;
    let lines =
        |ran: Ran| -> Vec<String> { ran.stdout.lines().skip(1).map(str::to_owned).collect() };
    let not_on = "~/.local/bin isn't on your PATH. To put it there, add this line to your shell's \
                  startup file:";
    let start = "To start it: ~/.local/share/bazhen-versions/current/bazhen start";
    for (shell, line) in [
        ("/usr/bin/fish", "  fish_add_path ~/.local/bin"),
        ("/bin/zsh", "  export PATH=\"$HOME/.local/bin:$PATH\""),
    ] {
        let ran = u.install_with(&[], &[("PATH", "/usr/bin:/bin"), ("SHELL", shell)])?;
        assert_eq!(lines(ran), [not_on, line, start]);
    }
    let other = cli_beside(&u.s.root.join("brew"), None)?;
    let path = format!(
        "{}:{}",
        u.s.root.join("brew").display(),
        u.s.root.join(".local/bin").display()
    );
    assert!(other.is_file());
    assert_eq!(
        lines(u.install_with(&[], &[("PATH", &path)])?),
        [
            "Your terminals run another `bazhen`, ~/brew/bazhen: it comes first on your PATH.",
            start
        ]
    );
    Ok(())
}

#[test]
fn says_how_to_have_it_run_where_another_version_does_and_nothing_where_it_runs() -> Res<()> {
    let mut u = Unpacked::new()?;
    let version = u.version.clone();
    let home = u.s.root.canonicalize()?;
    let here = home.join(".local/share/bazhen-versions/current/bazhen-daemon");
    let older = |how: &str| {
        Some(format!(
            "0.0.9 still runs. To start {version} in its place: {how}"
        ))
    };
    let by_hand = "bazhen stop, then bazhen start";
    for (running, started, last) in [
        (
            "0.0.9",
            json!({ "program": here, "names": [], "settings": {} }),
            older("bazhen restart"),
        ),
        (
            "0.0.9",
            json!({ "program": "/opt/bazhen-daemon", "names": [], "settings": {} }),
            older(by_hand),
        ),
        ("0.0.9", Value::Null, older(by_hand)),
        (version.as_str(), Value::Null, None),
    ] {
        u.s.daemon_back(|d| {
            // All that every version says: the rest may be of another form in the one that runs.
            let says = json!({ "status": "ok", "appVersion": running });
            d.takes(None)?.raw("GET /v1/health", 200, &says.to_string());
            let status = if started.is_null() { 404 } else { 200 };
            d.raw("GET /v1/daemon/started", status, &started.to_string());
            Ok(())
        })?;
        let said = u.install(&[])?.stdout;
        assert_eq!(said.lines().nth(1).map(str::to_owned), last);
    }
    Ok(())
}

#[test]
fn an_agent_is_refused_by_its_environment_and_by_the_bazhen_that_runs() -> Res<()> {
    let mut u = Unpacked::new()?;
    assert_eq!(
        u.install_with(&[], &[("BAZHEN_AGENT_ID", AGENT)])?,
        refuses(ONLY_THE_PERSON.into())
    );
    let asks = format!("{ONLY_THE_PERSON}Are you the person? Type it in a terminal of your own.\n");
    for mark in ["CLAUDECODE", "OPENCODE_TERMINAL", "AI_AGENT"] {
        assert_eq!(u.install_with(&[], &[(mark, "1")])?, refuses(asks.clone()));
    }
    u.s.daemon_back(|d| {
        d.answer::<agents::CallerResponse>("GET /v1/caller", json!({ "agentId": AGENT }))?;
        Ok(())
    })?;
    assert_eq!(u.install(&[])?, refuses(ONLY_THE_PERSON.into()));
    assert!(!u.root().exists());
    Ok(())
}

#[test]
fn a_person_over_ssh_in_tmux_or_in_a_shell_of_bazhens_is_none() -> Res<()> {
    let u = Unpacked::new()?;
    let env = [
        ("SSH_CONNECTION", "10.0.0.2 5 10.0.0.1 22"),
        ("TMUX", "/tmp/tmux-1000/default,1,0"),
        ("KITTY_WINDOW_ID", "1"),
        ("BAZHEN_TERMINAL_ID", "term_1"),
        ("CLAUDECODE", ""),
    ];
    assert_eq!(u.install_with(&[], &env)?.code, 0);
    Ok(())
}

#[test]
fn one_that_something_else_keeps_or_that_was_built_here_stays_where_it_is() -> Res<()> {
    let u = Unpacked::new()?;
    for (by, name) in [("homebrew", "Homebrew"), ("npm", "npm"), ("cargo", "Cargo")] {
        fs::write(
            u.cli.with_file_name("install.json"),
            format!("{{\"by\": \"{by}\"}}"),
        )?;
        let why = format!("{name} installed this Bazhen and keeps it. Nothing was changed.\n");
        assert_eq!(u.install(&[])?, refuses(why));
    }
    let built = cli_beside(&u.s.root.join("target/release"), None)?;
    let why = format!(
        "This Bazhen is built from a checkout, in {}, and runs from there. Nothing was changed.\n",
        built
            .with_file_name("")
            .display()
            .to_string()
            .trim_end_matches('/')
    );
    assert_eq!(u.s.run_of(&built, &["install"], &[])?, refuses(why));
    assert!(!u.root().exists());
    Ok(())
}

#[test]
fn a_file_that_is_missing_is_named_and_one_there_already_stays_as_it_is() -> Res<()> {
    let u = Unpacked::new()?;
    u.install(&[])?;
    let hook = u.cli.with_file_name("bazhen-hook");
    fs::remove_file(&hook)?;
    let ran = u.install(&[])?;
    let why = format!("{} can't be read: ", hook.display());
    assert!(ran.code == 1 && ran.stderr.starts_with(&why), "{ran:?}");
    assert_eq!(
        fs::read(u.root().join(&u.version).join("bazhen-hook"))?,
        b"#!/bin/sh\n"
    );
    Ok(())
}

#[test]
fn takes_no_word_and_says_what_it_is_when_asked() -> Res<()> {
    let u = Unpacked::new()?;
    let ran = u.install(&["now"])?;
    assert!(
        ran.code == 2
            && ran
                .stderr
                .starts_with("install takes no now\nusage: bazhen install ")
    );
    let help = u.install(&["--help"])?.stdout;
    assert!(
        help.starts_with("usage: bazhen install [--no-command] [--json]\n"),
        "{help}"
    );
    Ok(())
}
