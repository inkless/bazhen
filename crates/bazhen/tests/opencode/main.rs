//! `bazhen opencode` with the real opencode, on a home of its own and a fake model: each on a
//! terminal, as an agent's is. Linux only, for /proc and util-linux `script`. It ends the programs
//! it starts, so it runs only in a sandbox, and only in nextest's `opencode` profile
//! (`make test-opencode`, which installs the opencode it runs): every other profile leaves it out.

#![cfg(target_os = "linux")]

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_host_guard::{Leads, SpawnedGroup};
use bazhen_testkit::fake_chat::FakeChat;
use serde_json::json;

const OPENCODE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/opencode/node_modules/@opencode/cli-linux-x64/bin/opencode"
);

/// Longer than three opencodes take to start on a new home and run a command each.
const UP: Duration = Duration::from_secs(90);

/// Longer than a server takes to end once its screen has.
const GONE: Duration = Duration::from_secs(20);

const CTRL_C: u8 = 0x03;

/// The variable that marks what one screen started, down to its server.
const MARK: &str = "BZ_TEST_SCREEN";

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn within(time: Duration, mut done: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while !done() {
        if started.elapsed() > time {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

/// A home that no opencode has run on, and the model its settings name.
struct Home {
    dir: PathBuf,
    model: FakeChat,
}

impl Home {
    fn new(name: &str) -> Res<Self> {
        let dir = std::env::temp_dir().join(format!("bz-opencode-{name}-{}", std::process::id()));
        fs::create_dir_all(dir.join(".config/opencode"))?;
        fs::create_dir_all(dir.join("project"))?;
        let model = FakeChat::start()?;
        let limit = json!({ "context": 100_000, "output": 4000 });
        let config = json!({
            "autoupdate": false,
            "share": "disabled",
            "model": "fake/one",
            "small_model": "fake/one",
            "enabled_providers": ["fake"],
            "provider": { "fake": {
                "npm": "@ai-sdk/openai-compatible",
                "name": "Fake",
                "options": { "baseURL": format!("{}/v1", model.url()), "apiKey": "none" },
                "models": { "one": { "name": "One", "tool_call": true, "limit": limit } },
            } },
        });
        fs::write(
            dir.join(".config/opencode/opencode.json"),
            config.to_string(),
        )?;
        Ok(Self { dir, model })
    }

    /// The screen of `session`, started or gone on with, on a terminal of its own.
    fn screen(&self, session: &str, resume: bool) -> Res<Screen> {
        let allow = json!([{ "action": "*", "resource": "*", "effect": "allow" }]);
        let plan = json!({
            "program": OPENCODE,
            "lock": self.dir.join("lock"),
            "session": session,
            "resume": resume,
            "title": format!("title of {session}"),
            "rules": allow,
        });
        // The home is one test's alone, and tests that run at once name their sessions alike.
        let mark = format!("{}-{session}-{resume}", self.dir.display());
        let (keys_out, keys) = std::io::pipe()?;
        let (mut shown, shown_in) = std::io::pipe()?;
        let run = format!(
            "stty rows 40 cols 120; exec {} opencode '{plan}'",
            env!("CARGO_BIN_EXE_bazhen")
        );
        let mut command = Command::new("script");
        command
            .args(["-qefc", &run, "/dev/null"])
            .current_dir(self.dir.join("project"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").ok_or("no PATH")?)
            .env("HOME", &self.dir)
            .env("LANG", "C.UTF-8")
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm-256color")
            .env(MARK, &mark)
            .stdin(keys_out)
            .stdout(shown_in.try_clone()?)
            .stderr(shown_in);
        let script = SpawnedGroup::spawn(&mut command, Leads::Session)?;
        // The pipes' far ends are `script`'s alone, so its exit closes them.
        drop(command);
        let drawn = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&drawn);
        thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n @ 1..) = shown.read(&mut chunk) {
                kept.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend(chunk.iter().take(n));
            }
        });
        Ok(Screen {
            script,
            keys,
            drawn,
            mark,
        })
    }

    /// Whether the model was asked `text`.
    fn asked(&self, text: &str) -> bool {
        self.model.requests().iter().any(|r| r.contains(text))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// `bazhen opencode` in the terminal of a `script`, whose group is killed when this is dropped.
struct Screen {
    script: SpawnedGroup,
    keys: std::io::PipeWriter,
    drawn: Arc<Mutex<Vec<u8>>>,
    mark: String,
}

impl Screen {
    fn drew(&self) -> String {
        let drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&drawn).into_owned()
    }

    /// Types `text` and Enter, as often as it takes until `done`: keys typed before the screen
    /// reads them are lost.
    fn ask(&mut self, text: &str, mut done: impl FnMut() -> bool) -> Res<()> {
        let started = Instant::now();
        while started.elapsed() < UP {
            self.keys.write_all(text.as_bytes())?;
            thread::sleep(Duration::from_millis(500));
            self.keys.write_all(b"\r")?;
            if within(Duration::from_secs(8), &mut done) {
                return Ok(());
            }
        }
        Err(format!(
            "{}: {text} was not done; it drew:\n{}",
            self.mark,
            self.drew()
        )
        .into())
    }

    /// The servers this screen started that run still.
    fn servers(&self) -> Vec<u32> {
        servers(&self.mark)
    }
}

/// The opencode servers that run with `mark` in their environment.
fn servers(mark: &str) -> Vec<u32> {
    let mark = format!("{MARK}={mark}");
    let holds = |pid: u32, file: &str, words: &[&str]| {
        fs::read(format!("/proc/{pid}/{file}")).is_ok_and(|bytes| {
            let has = |word: &&str| bytes.split(|b| *b == 0).any(|w| w == word.as_bytes());
            words.iter().all(has)
        })
    };
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|pid| holds(*pid, "cmdline", &["serve", "--stdio"]))
        .filter(|pid| holds(*pid, "environ", &[&mark]))
        .collect()
}

fn env_file(home: &Home, session: &str) -> PathBuf {
    home.dir.join(format!("env-{session}"))
}

/// Has the agent run a command that writes its whole environment to a file, whole once it is there.
fn tell_environment(home: &Home, screen: &mut Screen, session: &str) -> Res<String> {
    let file = env_file(home, session);
    let path = file.display();
    screen.ask(
        &format!("[[fake:bash:env >{path}.new; mv {path}.new {path}]]"),
        || Path::new(&file).exists(),
    )?;
    Ok(fs::read_to_string(&file)?)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_three_at_once_on_a_new_home_each_on_a_server_of_its_own_that_ends_with_its_screen() {
    bazhen_test_signal::require_sandbox().unwrap();
    let home = Home::new("three").unwrap();
    let sessions = ["ses_one", "ses_two", "ses_three"];
    let mut screens = sessions.map(|session| home.screen(session, false).unwrap());
    for (screen, session) in screens.iter_mut().zip(sessions) {
        let environment = tell_environment(&home, screen, session).unwrap();
        assert!(environment.contains("PATH="), "{environment}");
        assert!(!environment.contains("PASSWORD"), "{environment}");
        assert_eq!(screen.servers().len(), 1, "{}", screen.drew());
    }

    let [mut left, killed, stays] = screens;
    left.keys.write_all(&[CTRL_C, CTRL_C]).unwrap();
    assert!(within(GONE, || left.script.ended().unwrap().is_some()));
    assert!(within(GONE, || left.servers().is_empty()));

    let mark = killed.mark.clone();
    drop(killed);
    assert!(within(GONE, || servers(&mark).is_empty()));
    assert_eq!(stays.servers().len(), 1);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn goes_on_with_the_session_it_is_given() {
    bazhen_test_signal::require_sandbox().unwrap();
    let home = Home::new("resume").unwrap();
    let mut first = home.screen("ses_one", false).unwrap();
    first
        .ask("the first words", || home.asked("the first words"))
        .unwrap();
    drop(first);

    let mut again = home.screen("ses_one", true).unwrap();
    let both = |r: &String| r.contains("the first words") && r.contains("the second words");
    again
        .ask("the second words", || {
            home.model.requests().iter().any(both)
        })
        .unwrap();
}
