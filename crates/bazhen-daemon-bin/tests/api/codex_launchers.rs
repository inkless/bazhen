//! Codex started through a launcher config.toml names: a wrapper of the test's own, which gives
//! Codex a home and a model of its own and passes no option on, beside plain Codex agents it must
//! not touch.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{AgentState, LaunchAgentResponse, LaunchersResponse};
use bazhen_protocol::mail::MailboxState;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::codex_threads::switched;
use crate::support::{CODEX_READY, Daemon, Res, UP, wait_within};

/// The daemon, the wrapper's Codex home, and the models plain Codex and the wrapped one are on.
struct Rig {
    daemon: Daemon,
    codex_home: PathBuf,
    plain: FakeResponses,
    behind: FakeResponses,
}

impl Rig {
    /// With the wrapper written, and no launcher in config.toml yet.
    fn new() -> Res<Self> {
        let (plain, behind) = (FakeResponses::start()?, FakeResponses::start()?);
        let daemon = Daemon::codex_on(&plain, "")?;
        let codex_home = daemon.wrapped_codex_home(&behind)?;
        let wrapper = daemon.home.join("wrapper");
        fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\n\
                 echo \"$*\" >> '{}'\n\
                 echo 'wrapper: signed in' >&2\n\
                 export CODEX_HOME='{}'\n\
                 [ \"$1\" = --again ] && shift\n\
                 for word in \"$@\"; do\n\
                 case $word in -*) echo 'wrapper: takes no options' >&2; exit 64 ;; esac\n\
                 done\n\
                 exec \"$@\"\n",
                daemon.home.join("runs").display(),
                codex_home.display()
            ),
        )?;
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755))?;
        Ok(Self {
            daemon,
            codex_home,
            plain,
            behind,
        })
    }

    /// Names the wrapper in config.toml as the launcher `gateway`, run with `words`, and starts the
    /// daemon again after a crash, as it reads the file only then.
    fn name_gateway(&mut self, words: &[&str]) -> Res<()> {
        let wrapper = self.daemon.home.join("wrapper").display().to_string();
        let command: Vec<&str> = [wrapper.as_str()]
            .into_iter()
            .chain(words.iter().copied())
            .collect();
        self.daemon.write_config(&format!(
            "[launchers.gateway]\ntool = \"codex\"\ncommand = {command:?}\n"
        ))?;
        self.daemon.crash()?;
        self.daemon.restart()
    }

    /// What the wrapper was run with, each time.
    fn runs(&self) -> Vec<String> {
        let runs = fs::read_to_string(self.daemon.home.join("runs")).unwrap_or_default();
        runs.lines().map(str::to_owned).collect()
    }

    /// Launches Codex through the launcher, as a person shown its command does.
    fn launch(&self, key: &str) -> Res<LaunchAgentResponse> {
        let listed: LaunchersResponse = self
            .daemon
            .call("GET", "/v1/launchers", None::<&()>)?
            .json()?;
        let digest = listed.launchers.into_iter().find_map(|l| l.digest);
        let launched = self.daemon.launch_agent_with(json!({
            "idempotencyKey": key,
            "harness": "codex",
            "launcher": "gateway",
            "launcherDigest": digest,
        }))?;
        self.daemon.agent_shows(&launched, CODEX_READY)?;
        Ok(launched)
    }

    /// Has `launched` ask to touch `file`, allows it in the inbox, and waits for it.
    fn allowed(&self, launched: &LaunchAgentResponse, file: &str) -> Res<()> {
        self.daemon
            .prompt(launched, &format!("[[fake:shell:touch {file}]]"))?;
        self.allow(file)
    }

    fn allow(&self, file: &str) -> Res<()> {
        let item = self.daemon.open_item_for(file)?;
        self.daemon.answer(&item, file, "allow")?;
        wait_within("the allowed command to run", UP, || {
            Ok(self.daemon.has_file(file))
        })
    }
}

fn heard(model: &FakeResponses, said: &str) -> bool {
    model
        .requests()
        .iter()
        .any(|request| request.contains(said))
}

/// What starts Codex's server through the wrapper.
const START: &str = "codex app-server daemon start";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_started_through_a_wrapper_works_on_its_server_beside_a_plain_one() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut rig = Rig::new().unwrap();
    rig.name_gateway(&["codex"]).unwrap();
    let run = || -> Res<_> {
        let plain = rig.daemon.launch_codex("plain", None)?;
        let before = rig.runs();
        let launched = rig.launch("wrapped")?;
        let agent = launched.agent_id.as_str();
        rig.allowed(&launched, "wrapped-asked")?;
        let mail = rig
            .daemon
            .mail(agent, "mail", "-p is how this mail starts")?;
        rig.daemon
            .message_becomes(&mail, MailboxState::Delivered, UP)?;
        rig.allowed(&plain, "plain-asked")?;

        rig.daemon.signal_agent(agent, Signal::Sigkill)?;
        rig.daemon.agent_becomes(agent, AgentState::Exited)?;
        let generation = rig.daemon.shown_agent(agent)?.generation;
        let fields = json!({ "generation": generation });
        let respawned = rig.daemon.agent_verb(agent, "respawn", "respawn", fields)?;
        rig.daemon.agent_running(agent)?;
        rig.daemon.agent_shows(&launched, CODEX_READY)?;
        rig.allowed(&launched, "wrapped-respawned")?;
        Ok((before, respawned))
    };
    let (before, respawned) = rig.daemon.explained(run()).unwrap();
    let on = |said: &str| (heard(&rig.plain, said), heard(&rig.behind, said));
    assert_eq!(
        (before, respawned, rig.runs()),
        (vec![], 200, vec![START.to_owned()]),
        "run for the launch through it alone"
    );
    assert_eq!(
        [
            on("touch wrapped-asked"),
            on("-p is how this mail starts"),
            on("touch wrapped-respawned"),
            on("touch plain-asked"),
        ],
        [(false, true), (false, true), (false, true), (true, false)],
        "(the plain model heard it, the wrapped one did)"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_thread_new_starts_through_a_wrapper_is_on_its_server_and_known_as_the_agents() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut rig = Rig::new().unwrap();
    rig.name_gateway(&["codex"]).unwrap();
    let whoami = "../cli/bazhen agents whoami";
    let run = || -> Res<_> {
        let launched = rig.launch("wrapped")?;
        let ran = |tag: &str| {
            rig.daemon
                .ran_allowed(&rig.behind, &launched, (whoami, tag))
        };
        let old = ran("wold")?;
        switched(&rig.daemon, &launched, (whoami, "wold"), "/new")?;
        Ok((launched.agent_id.to_string(), old, ran("wnew")?))
    };
    let (id, old, new) = rig.daemon.explained(run()).unwrap();
    assert!(old.contains(&id), "on the thread it started on: {old}");
    assert!(new.contains(&id), "on the thread /new started: {new}");
    assert_eq!(rig.plain.requests(), Vec::<String>::new());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_the_wrapper_again_only_for_a_server_that_went_away_or_a_launch_once_it_changed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut rig = Rig::new().unwrap();
    rig.name_gateway(&["codex"]).unwrap();
    let run = |rig: &mut Rig| -> Res<_> {
        let launched = rig.launch("wrapped")?;
        rig.daemon.crash()?;
        rig.daemon.restart()?;
        rig.daemon.agent_running(launched.agent_id.as_str())?;
        rig.allowed(&launched, "after-the-crash")?;
        let joined = rig.runs().len();

        let plain = rig.daemon.launch_codex("plain", None)?;
        rig.daemon
            .prompt(&plain, "[[fake:shell:touch plain-waits]]")?;
        let waits = rig.daemon.open_item_for("plain-waits")?;
        rig.daemon.stop_codex_in(&rig.codex_home)?;
        wait_within("the wrapper run for the server that went away", UP, || {
            Ok(rig.runs().len() > joined)
        })?;
        // The plain agent's request is the one it asked before the other server went.
        rig.daemon.answer(&waits, "plain-waits", "allow")?;
        wait_within("the plain agent's command to run", UP, || {
            Ok(rig.daemon.has_file("plain-waits"))
        })?;
        rig.launch("on-the-one-started-again")?;
        let lost = rig.runs().len();

        rig.name_gateway(&["--again", "codex"])?;
        let changed = rig.runs().len();
        rig.launch("through-the-changed-one")?;
        Ok((joined, lost, changed))
    };
    let result = run(&mut rig);
    let counts = rig.daemon.explained(result).unwrap();
    assert_eq!(
        (counts, rig.runs()),
        (
            (1, 2, 2),
            vec![
                START.to_owned(),
                START.to_owned(),
                format!("--again {START}")
            ]
        ),
        "joined after a crash, started once when lost, and changed, only for a launch"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_plain_agent_and_its_open_request_outlive_a_restart_that_brings_a_codex_launcher() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut rig = Rig::new().unwrap();
    let run = |rig: &mut Rig| -> Res<_> {
        let plain = rig.daemon.launch_codex("plain", None)?;
        let agent = plain.agent_id.to_string();
        rig.daemon
            .prompt(&plain, "[[fake:shell:touch asked-before]]")?;
        rig.daemon.open_item_for("asked-before")?;
        let seen = |rig: &Rig| -> Res<_> {
            let shown = rig.daemon.shown_agent(&agent)?;
            let session = shown.external_ref.map(|session| session.id);
            Ok((
                rig.daemon.agent_pid(&agent)?,
                rig.daemon.terminal_of(&agent)?,
                session,
                shown.generation,
            ))
        };
        let before = seen(rig)?;
        rig.name_gateway(&["codex"])?;
        rig.daemon.agent_running(&agent)?;
        rig.allow("asked-before")?;
        rig.allowed(&plain, "asked-after")?;
        Ok((before, seen(rig)?))
    };
    let result = run(&mut rig);
    let (before, after) = rig.daemon.explained(result).unwrap();
    assert_eq!((after, rig.runs()), (before, vec![]));
}
