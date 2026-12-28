//! `bazhen opencode join` with the real opencode at both ends: a server on a home of its own, as one
//! on another computer is, and a screen on another home. Between them is a stand-in for what brings a
//! person there: it adds the server's login to each request, and can be cut, led elsewhere or fall
//! silent.

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_host_guard::{Leads, SpawnedGroup};
use bazhen_opencode::{address_in, answer};
use rustix::process::Signal;
use serde_json::{Value, json};

use super::{GONE, Home, OPENCODE, Res, Screen, UP, within};

/// The login of every server here, `opencode:far`, which only the way to it knows.
const LOGIN: &str = "Authorization: Basic b3BlbmNvZGU6ZmFy";

/// Longer than the silence after which a server counts as gone, and a look for it again.
const NOTICED: Duration = Duration::from_secs(45);

/// An opencode server that others use too, on a home of its own.
struct Far {
    home: Home,
    at: SocketAddr,
    /// Held open: the server ends when it closes.
    _input: std::process::ChildStdin,
    _server: SpawnedGroup,
}

impl Far {
    fn start(name: &str) -> Res<Self> {
        let home = Home::new(name)?;
        let mut command = Command::new(OPENCODE);
        let (out, out_in) = std::io::pipe()?;
        let (input_out, input) = std::io::pipe()?;
        command
            .args(["serve", "--stdio", "--port", "0"])
            .current_dir(home.dir.join("project"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").ok_or("no PATH")?)
            .env("HOME", &home.dir)
            .env("LANG", "C.UTF-8")
            .env("SHELL", "/bin/sh")
            .env("OPENCODE_PASSWORD", "far")
            .env("OPENCODE_SERVER_PASSWORD", "far")
            .stdin(input_out)
            .stdout(out_in)
            .stderr(Stdio::null());
        let server = SpawnedGroup::spawn(&mut command, Leads::Session)?;
        drop(command);
        let mut lines = BufReader::new(out).lines();
        let at = loop {
            let line = lines.next().ok_or("the server never said where it is")??;
            if let Some((_, at)) = address_in(&line) {
                break at;
            }
        };
        thread::spawn(move || lines.for_each(drop));
        Ok(Self {
            home,
            at,
            _input: std::process::ChildStdin::from(std::os::fd::OwnedFd::from(input)),
            _server: server,
        })
    }

    fn call(&self, method: &str, path: &str, body: &Value) -> Res<Value> {
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let mut to = TcpStream::connect(self.at)?;
        to.set_read_timeout(Some(UP))?;
        let length = body.len();
        write!(
            to,
            "{method} {path} HTTP/1.1\r\nHost: far\r\n{LOGIN}\r\nContent-Type: application/json\r\n\
             Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        )?;
        let mut response = Vec::new();
        to.read_to_end(&mut response)?;
        Ok(answer(path, &response)?)
    }

    fn get(&self, path: &str) -> Res<Value> {
        self.call("GET", path, &Value::Null)
    }

    /// Makes a session in this server's project, as a person there does.
    fn makes(&self, id: &str) -> Res<()> {
        let session = json!({
            "id": id,
            "title": format!("title of {id}"),
            "location": { "directory": self.home.dir.join("project") },
        });
        self.call("POST", "/api/session", &session).map(drop)
    }

    fn sessions(&self) -> Res<Vec<String>> {
        let all = self.get("/api/session")?;
        let all = all.get("data").and_then(Value::as_array).cloned();
        let ids = all.unwrap_or_default().into_iter();
        let mut ids: Vec<String> = ids
            .filter_map(|one| Some(one.get("id")?.as_str()?.to_owned()))
            .collect();
        ids.sort_unstable();
        Ok(ids)
    }
}

/// Longer than the 5 seconds opencode's screen gives its server to say what it is.
const SLOW: Duration = Duration::from_secs(7);

#[derive(Default)]
struct Leading {
    to: Option<SocketAddr>,
    silent: bool,
    /// Whether what the server is waits, once its events are asked for.
    slow: bool,
    begun: bool,
    links: Vec<TcpStream>,
}

/// The way to a server: a port here that adds the login to each request.
#[derive(Clone)]
struct Way {
    at: SocketAddr,
    leads: Arc<Mutex<Leading>>,
}

impl Way {
    fn to(server: &Far) -> Res<Self> {
        let door = TcpListener::bind("127.0.0.1:0")?;
        let way = Self {
            at: door.local_addr()?,
            leads: Arc::default(),
        };
        way.lead(server);
        let serving = way.clone();
        thread::spawn(move || {
            for caller in door.incoming().flatten() {
                let serving = serving.clone();
                thread::spawn(move || {
                    let _ = serving.pass(&caller);
                    let _ = caller.shutdown(Shutdown::Both);
                });
            }
        });
        Ok(way)
    }

    fn leads(&self) -> MutexGuard<'_, Leading> {
        self.leads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lead(&self, server: &Far) {
        self.leads().to = Some(server.at);
    }

    /// Ends every connection, and leads nowhere until it is led somewhere again.
    fn cut(&self) {
        let mut leads = self.leads();
        leads.to = None;
        for link in leads.links.drain(..) {
            let _ = link.shutdown(Shutdown::Both);
        }
    }

    /// Has the server take longer to say what it is than opencode's screen waits, from the time its
    /// screen is started.
    fn slow(&self) {
        self.leads().slow = true;
    }

    /// Whether nothing is said any more, on connections that stay open.
    fn silent(&self, silent: bool) {
        self.leads().silent = silent;
    }

    fn pass(&self, caller: &TcpStream) -> Res<()> {
        let to = self.leads().to.ok_or("it leads nowhere")?;
        let far = TcpStream::connect(to)?;
        self.leads()
            .links
            .extend([caller.try_clone()?, far.try_clone()?]);
        thread::scope(|both| {
            both.spawn(|| {
                let _ = self.back(&far, caller);
                let _ = far.shutdown(Shutdown::Both);
                let _ = caller.shutdown(Shutdown::Both);
            });
            let _ = self.forth(caller, &far);
            let _ = far.shutdown(Shutdown::Write);
        });
        Ok(())
    }

    fn is_slow(&self) -> bool {
        let leads = self.leads();
        leads.slow && leads.begun
    }

    /// Waits while nothing may be said.
    fn hold(&self) {
        while self.leads().silent {
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn back(&self, mut far: &TcpStream, mut caller: &TcpStream) -> Res<()> {
        let mut some = [0; 4096];
        loop {
            let count = far.read(&mut some)?;
            if count == 0 {
                return Ok(());
            }
            self.hold();
            caller.write_all(some.get(..count).unwrap_or_default())?;
        }
    }

    /// Passes each request on with the login in its head.
    fn forth(&self, caller: &TcpStream, mut far: &TcpStream) -> Res<()> {
        let mut from = BufReader::new(caller);
        loop {
            let (mut head, mut length, mut socket) = (String::new(), 0, false);
            loop {
                let mut line = String::new();
                if from.read_line(&mut line)? == 0 {
                    return Ok(());
                }
                if line == "\r\n" {
                    break;
                }
                let lower = line.trim_end().to_ascii_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse()?;
                }
                socket |= lower.starts_with("upgrade:");
                head.push_str(&line);
            }
            self.hold();
            if head.starts_with("GET /api/event") {
                self.leads().begun = true;
            }
            if head.starts_with("GET /api/info ") && self.is_slow() {
                thread::sleep(SLOW);
            }
            let mut body = vec![0; length];
            from.read_exact(&mut body)?;
            far.write_all(format!("{head}{LOGIN}\r\n\r\n").as_bytes())?;
            far.write_all(&body)?;
            if socket {
                std::io::copy(&mut from, &mut far)?;
                return Ok(());
            }
        }
    }
}

/// The computer the screen is on, with what its launcher's command says.
struct Near(Home);

impl Near {
    fn new(name: &str) -> Res<Self> {
        Ok(Self(Home::new(name)?))
    }

    fn write(&self, file: &str, text: &str) -> Res<()> {
        let new = self.0.dir.join("new");
        fs::write(&new, text)?;
        Ok(fs::rename(new, self.0.dir.join(file))?)
    }

    fn found(&self, way: &Way, on: &str) -> Res<()> {
        let found = json!({ "url": format!("http://{}", way.at), "box": on });
        self.write("found", &found.to_string())
    }

    /// The screen of a session on the server found: `session`, or a new one in `folder`.
    fn joins(&self, session: Option<&str>, folder: Option<&std::path::Path>) -> Res<Screen> {
        let dir = self.0.dir.display();
        let plan = json!({
            "program": OPENCODE,
            "launcher": "devbox",
            "server": ["cat", self.0.dir.join("found")],
            "session": session,
            "folder": folder,
            "title": "a new one",
            "hook": format!(
                "f() {{ if [ \"$1\" = wait ]; then sleep 600; else echo \"$1 $(cat)\" >>{dir}/told; echo ok; fi; }}; f"
            ),
        });
        self.write("plan", &plan.to_string())?;
        let mark = format!("{dir}-joined");
        self.0
            .terminal(&format!("join \"$(cat {dir}/plan)\""), mark)
    }

    fn last(&self) -> Value {
        let told = fs::read_to_string(self.0.dir.join("told")).unwrap_or_default();
        let states = told.lines().filter_map(|line| line.strip_prefix("State "));
        states
            .filter_map(|state| serde_json::from_str(state).ok())
            .next_back()
            .unwrap_or_default()
    }

    /// Whether the last state told says that the server is there, or away.
    fn is(&self, away: bool) -> bool {
        let last = self.last();
        last.is_object() && last.get("away").is_some() == away
    }
}

/// Whether some request asked of the model of `far` holds all of `words`.
fn asked(far: &Far, words: &[&str]) -> bool {
    let requests = far.home.model.requests();
    requests.iter().any(|r| words.iter().all(|w| r.contains(w)))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn goes_on_with_a_session_there_and_leaves_the_others_and_their_settings_as_they_were() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (Far::start("own-far").unwrap(), Near::new("own").unwrap());
    let way = Way::to(&far).unwrap();
    near.found(&way, "a").unwrap();
    far.makes("ses_ours").unwrap();
    far.makes("ses_theirs").unwrap();
    let rules = json!([{ "action": "*", "resource": "*", "effect": "deny" }]);
    let theirs = "/api/session/ses_theirs";
    far.call("PATCH", theirs, &json!({ "permissions": rules }))
        .unwrap();
    let entries = "/api/experimental/session/ses_theirs/instructions/entries";
    let told = json!({ "value": "theirs alone" });
    far.call("PUT", &format!("{entries}/own"), &told).unwrap();
    let before = (far.get(theirs).unwrap(), far.get(entries).unwrap());

    let mut screen = near.joins(Some("ses_ours"), None).unwrap();
    screen
        .ask("words of ours", || asked(&far, &["words of ours"]))
        .unwrap();
    assert_eq!(
        (far.get(theirs).unwrap(), far.get(entries).unwrap()),
        before
    );
    let ours = far.get("/api/session/ses_ours").unwrap();
    let held = ours.pointer("/data/permissions");
    assert!(
        held.is_none_or(|rules| *rules == json!([]) || rules.is_null()),
        "{ours}"
    );
    assert_eq!(near.0.model.requests(), [""; 0], "it asked the model here");

    // What theirs does is not told as ours.
    assert!(within(UP, || near.last()["active"] == json!([])));
    let slow = json!({ "text": "[[fake:slow:6000]]" });
    far.call("POST", &format!("{theirs}/prompt"), &slow)
        .unwrap();
    let active = far.get("/api/session/active").unwrap();
    assert!(active.pointer("/data/ses_theirs").is_some(), "{active}");
    screen
        .ask("[[fake:slow:3000]] more", || {
            near.last()["active"] == json!(["ses_ours"])
        })
        .unwrap();
    let told = fs::read_to_string(near.0.dir.join("told")).unwrap();
    assert!(!told.contains("ses_theirs"), "{told}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn makes_a_session_in_a_folder_there_and_goes_on_with_it_at_another_port() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (Far::start("port-far").unwrap(), Near::new("port").unwrap());
    let way = Way::to(&far).unwrap();
    near.found(&way, "a").unwrap();
    let folder = far.home.dir.join("project");
    let mut screen = near.joins(None, Some(&folder)).unwrap();
    screen
        .ask("the first words", || asked(&far, &["the first words"]))
        .unwrap();
    let sessions = far.sessions().unwrap();
    let [session] = sessions.as_slice() else {
        panic!("{sessions:?}");
    };
    let made = far.get(&format!("/api/session/{session}")).unwrap();
    assert_eq!(made["data"]["location"]["directory"], json!(folder));

    way.cut();
    assert!(within(NOTICED, || near.is(true)), "{}", near.last());
    let other = Way::to(&far).unwrap();
    near.found(&other, "a").unwrap();
    assert!(within(NOTICED, || near.is(false)), "{}", near.last());
    screen
        .ask("the second words", || {
            asked(&far, &["the first words", "the second words"])
        })
        .unwrap();
    assert_eq!(far.sessions().unwrap(), sessions);

    // One begun on the screen is in the same folder there, not in the one the screen is in here.
    screen.keys.write_all(b"/new").unwrap();
    thread::sleep(Duration::from_millis(500));
    screen.keys.write_all(b"\r").unwrap();
    thread::sleep(Duration::from_secs(1));
    screen
        .ask("words of another", || asked(&far, &["words of another"]))
        .unwrap();
    let all = far.get("/api/session").unwrap();
    let all = all["data"].as_array().unwrap();
    let folders: Vec<_> = all.iter().map(|it| &it["location"]["directory"]).collect();
    assert_eq!(folders, [&json!(folder), &json!(folder)]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_no_word_and_no_session_to_another_server_behind_the_same_port() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (Far::start("twin-far").unwrap(), Near::new("twin").unwrap());
    let twin = Far::start("twin-other").unwrap();
    let way = Way::to(&far).unwrap();
    near.found(&way, "a").unwrap();
    far.makes("ses_ours").unwrap();
    twin.makes("ses_ours").unwrap();
    let mut screen = near.joins(Some("ses_ours"), None).unwrap();
    screen
        .ask("the first words", || asked(&far, &["the first words"]))
        .unwrap();

    near.found(&way, "b").unwrap();
    way.cut();
    way.lead(&twin);
    assert!(within(NOTICED, || near.is(true)), "{}", near.last());
    screen.keys.write_all(b"lost words").unwrap();
    thread::sleep(Duration::from_secs(1));
    screen.keys.write_all(b"\r").unwrap();
    // Longer than the screen takes to connect again, several times over.
    thread::sleep(Duration::from_secs(8));
    assert!(near.is(true), "{}", near.last());
    assert_eq!(twin.sessions().unwrap(), ["ses_ours"]);
    let messages = twin.get("/api/session/ses_ours/message").unwrap();
    assert_eq!(messages["data"], json!([]));
    assert_eq!(twin.home.model.requests(), [""; 0]);

    way.cut();
    way.lead(&far);
    near.found(&way, "a").unwrap();
    assert!(within(NOTICED, || near.is(false)), "{}", near.last());
    screen
        .ask("the second words", || {
            asked(&far, &["the first words", "the second words"])
        })
        .unwrap();
    assert_eq!(far.sessions().unwrap(), ["ses_ours"]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_its_screen_though_the_server_takes_long_to_say_what_it_is() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (Far::start("slow-far").unwrap(), Near::new("slow").unwrap());
    let way = Way::to(&far).unwrap();
    way.slow();
    near.found(&way, "a").unwrap();
    far.makes("ses_ours").unwrap();
    let mut screen = near.joins(Some("ses_ours"), None).unwrap();
    screen
        .ask("the first words", || asked(&far, &["the first words"]))
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn finds_out_that_a_connection_died_in_silence_and_goes_on_once_it_speaks_again() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (Far::start("mute-far").unwrap(), Near::new("mute").unwrap());
    let way = Way::to(&far).unwrap();
    near.found(&way, "a").unwrap();
    far.makes("ses_ours").unwrap();
    let mut screen = near.joins(Some("ses_ours"), None).unwrap();
    screen
        .ask("the first words", || asked(&far, &["the first words"]))
        .unwrap();
    // The server's own signs of life are enough for longer than the silence that counts.
    let quiet = Instant::now();
    assert!(
        !within(Duration::from_secs(25), || near.is(true)),
        "{:?}",
        quiet.elapsed()
    );
    way.silent(true);
    assert!(within(NOTICED, || near.is(true)), "{}", near.last());
    way.silent(false);
    assert!(within(NOTICED * 2, || near.is(false)), "{}", near.last());
    screen
        .ask("the second words", || {
            asked(&far, &["the first words", "the second words"])
        })
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn waits_for_a_server_that_is_away_and_ends_its_screen_with_itself_but_not_the_turn_there() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (Far::start("wait-far").unwrap(), Near::new("wait").unwrap());
    let way = Way::to(&far).unwrap();
    near.found(&way, "a").unwrap();
    far.makes("ses_ours").unwrap();
    way.cut();
    let mut screen = near.joins(Some("ses_ours"), None).unwrap();
    assert!(
        within(UP, || screen.drew().contains("Trying again in 2 s.")),
        "{}",
        screen.drew()
    );
    assert!(near.is(true));
    way.lead(&far);
    screen
        .ask("[[fake:slow:15000]] a long turn", || {
            asked(&far, &["a long turn"])
        })
        .unwrap();

    let drawn_by = || screens(&screen.mark);
    let shown = drawn_by();
    assert_eq!(shown.len(), 1, "{shown:?}");
    let starter = starter(&screen.mark).unwrap();
    bazhen_test_signal::signal(starter, Signal::KILL).unwrap();
    assert!(within(GONE, || drawn_by().is_empty()), "{:?}", drawn_by());
    let active = far.get("/api/session/active").unwrap();
    assert!(active.pointer("/data/ses_ours").is_some(), "{active}");
}

/// What `bazhen opencode look` prints when `more` is asked for too, or else the last line of why it
/// can't.
fn looks(near: &Near, more: &[(&str, Value)]) -> Res<Result<Value, String>> {
    let server = json!(["cat", near.0.dir.join("found")]);
    let mut ask = serde_json::Map::from_iter([("server".to_owned(), server)]);
    ask.extend(
        more.iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone())),
    );
    let looked = Command::new(env!("CARGO_BIN_EXE_bazhen"))
        .args(["opencode", "look", &Value::Object(ask).to_string()])
        .output()?;
    if looked.status.success() {
        return Ok(Ok(serde_json::from_slice(&looked.stdout)?));
    }
    let said = String::from_utf8_lossy(&looked.stderr).into_owned();
    Ok(Err(said.lines().last().unwrap_or_default().to_owned()))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn looks_at_what_is_there_also_where_there_is_no_session_yet() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (Far::start("look-far").unwrap(), Near::new("look").unwrap());
    let way = Way::to(&far).unwrap();
    near.found(&way, "a").unwrap();
    let empty = json!({
        "box": "a", "sessions": [], "session": null, "repositories": [], "models": null,
    });
    assert_eq!(looks(&near, &[("models", json!(true))]).unwrap(), Ok(empty));

    // The sessions of a repository's folder and of its worktree are in that one repository.
    let repository = far.home.dir.join("repository");
    let git = |words: &[&str]| {
        let mut git = Command::new("git");
        git.arg("-C").arg(&repository);
        git.args(["-c", "user.name=t", "-c", "user.email=t@example.com"]);
        assert!(
            git.args(words).output().unwrap().status.success(),
            "{words:?}"
        );
    };
    fs::create_dir_all(repository.join("part")).unwrap();
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    git(&["worktree", "add", "-q", "../tree"]);
    for (id, folder) in [("ses_part", "repository/part"), ("ses_tree", "tree")] {
        let at = json!({ "directory": far.home.dir.join(folder) });
        let session = json!({ "id": id, "title": "a\u{1b}[2J title", "location": at });
        far.call("POST", "/api/session", &session).unwrap();
    }
    let looked = looks(
        &near,
        &[("models", json!(true)), ("session", json!("ses_part"))],
    )
    .unwrap()
    .unwrap();
    assert_eq!(looked["repositories"], json!([repository]));
    assert_eq!(looked["models"][0]["name"], "fake/one", "{looked}");
    assert_eq!(looked["sessions"].as_array().unwrap().len(), 2, "{looked}");
    let part = &looked["session"];
    assert_eq!(part["title"], "a [2J title");
    assert_eq!(part["folder"], json!(repository.join("part")));
    assert_eq!(part["working"], false);

    let nowhere = far.home.dir.join("nowhere");
    let refused = looks(&near, &[("folder", json!(nowhere))]).unwrap();
    let why = format!("there is no folder {} there", nowhere.display());
    assert_eq!(refused, Err(why));
}

/// The programs with `mark` in their environment whose words hold all of `words`.
fn running(mark: &str, words: &[&str]) -> Vec<u32> {
    let mark = format!("{}={mark}", super::MARK);
    let has = |pid: u32, file: &str, word: &str| {
        fs::read(format!("/proc/{pid}/{file}"))
            .is_ok_and(|bytes| bytes.split(|b| *b == 0).any(|w| w == word.as_bytes()))
    };
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|pid| has(*pid, "environ", &mark))
        .filter(|pid| words.iter().all(|word| has(*pid, "cmdline", word)))
        .collect()
}

fn screens(mark: &str) -> Vec<u32> {
    running(mark, &["--server", "--session"])
}

fn starter(mark: &str) -> Res<u32> {
    match running(mark, &["opencode", "join"]).as_slice() {
        [one] => Ok(*one),
        others => Err(format!("{others:?}").into()),
    }
}
