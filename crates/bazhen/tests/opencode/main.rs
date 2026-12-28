//! `bazhen opencode` with the real opencode, on a home of its own and a fake model: each on a
//! terminal, as an agent's is. Linux only, for /proc and util-linux `script`. It ends the programs
//! it starts, so it runs only in a sandbox, and only in nextest's `opencode` profile
//! (`make test-opencode`, which installs the opencode it runs): every other profile leaves it out.

#![cfg(target_os = "linux")]

mod joined;

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_holder_engine::{Engine, HistoryRows, Size};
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

/// What the foot of opencode's screen shows once it has read its settings: the model's name, and its
/// provider's. Until then what is typed is lost, or goes to a model of opencode's own choice for good.
const READY: &str = "One Fake";

/// Every screen's size.
const SIZE: Size = Size {
    cols: 120,
    rows: 40,
};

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

/// The folder of a home that no opencode has run on, and the model its settings name.
fn laid_out(name: &str) -> Res<(PathBuf, FakeChat)> {
    let dir = std::env::temp_dir().join(format!("bz-opencode-{name}-{}", std::process::id()));
    fs::create_dir_all(dir.join(".config/opencode"))?;
    fs::create_dir_all(dir.join("project"))?;
    let model = FakeChat::start()?;
    fs::write(
        dir.join(".config/opencode/opencode.json"),
        model.opencode_settings().to_string(),
    )?;
    Ok((dir, model))
}

impl Home {
    fn new(name: &str) -> Res<Self> {
        let (dir, model) = laid_out(name)?;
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
        self.terminal(&format!("'{plan}'"), mark)
    }

    /// `bazhen opencode` with `words`, as a shell reads them, on a terminal of its own.
    fn terminal(&self, words: &str, mark: String) -> Res<Screen> {
        let (keys_out, keys) = std::io::pipe()?;
        let (mut shown, shown_in) = std::io::pipe()?;
        let run = format!(
            "stty rows {} cols {}; exec {} opencode {words}",
            SIZE.rows,
            SIZE.cols,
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

    /// Whether opencode has read its settings, and so takes what is typed.
    fn ready(&self) -> bool {
        ready(&self.drawn.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Types `text` and Enter once the screen is ready, as often as it takes until `done`.
    fn ask(&mut self, text: &str, mut done: impl FnMut() -> bool) -> Res<()> {
        if !within(UP, || self.ready()) {
            return Err(format!("{} was never ready; it drew:\n{}", self.mark, self.drew()).into());
        }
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

/// Whether a screen that drew `bytes` shows [`READY`]. opencode draws only the cells that change, so
/// its output need not hold the words in one piece.
fn ready(bytes: &[u8]) -> bool {
    let mut engine = Engine::new(SIZE, HistoryRows(0));
    engine.advance(bytes);
    let mut shown = String::new();
    engine.text(0, usize::MAX, &mut shown).is_ok() && shown.contains(READY)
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

/// The foot of a screen as opencode 2.6.6 drew it in three writes: the model of its own choice, the
/// one of its settings under the provider's id, and the one letter in which the provider's name differs.
#[test]
fn a_screen_is_ready_once_it_shows_the_model_of_its_settings_in_however_many_writes() {
    let own_choice = "\u{1b}[37;14H\u{1b}[38;5;15m\u{1b}[48;5;234mBig Pickle\u{1b}[0m\
        \u{1b}[37;25H\u{1b}[38;5;8m\u{1b}[48;5;234mOpenCode\u{1b}[0m";
    let by_id = "\u{1b}[37;14H\u{1b}[38;5;15m\u{1b}[48;5;234mOne\u{1b}[0m\
        \u{1b}[37;18H\u{1b}[38;5;8m\u{1b}[48;5;234mfake\u{1b}[0m\
        \u{1b}[37;22H\u{1b}[38;5;15m\u{1b}[48;5;234m  \u{1b}[0m\
        \u{1b}[37;25H\u{1b}[38;5;15m\u{1b}[48;5;234m        \u{1b}[0m";
    let by_name = "\u{1b}[37;18H\u{1b}[38;5;8m\u{1b}[48;5;234mF\u{1b}[0m";

    assert!(!ready(own_choice.as_bytes()));
    assert!(!ready([own_choice, by_id].concat().as_bytes()));
    assert!(ready([own_choice, by_id, by_name].concat().as_bytes()));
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
