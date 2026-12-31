//! `bazhen opencode join` with the real opencode at both ends: a server on a home of its own, as one
//! on another computer is, and a screen on another home. Between them is a stand-in for what brings a
//! person there: it adds the server's login to each request, and can be cut, led elsewhere or fall
//! silent.

use std::fs;
use std::io::Write as _;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_opencode::CHANGES;
use bazhen_testkit::far_server::{Far, Way};
use rustix::process::Signal;
use serde_json::{Value, json};

use super::{GONE, Home, OPENCODE, Res, Screen, UP, laid_out, running, within};

/// Longer than the silence after which a server counts as gone, and a look for it again.
const NOTICED: Duration = Duration::from_secs(45);

/// An opencode server that others use too, on a home of its own.
fn server_of(name: &str) -> Res<Far> {
    let (dir, model) = laid_out(name)?;
    Far::start(OPENCODE, dir, model)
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
    let requests = far.model.requests();
    requests.iter().any(|r| words.iter().all(|w| r.contains(w)))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn goes_on_with_a_session_there_and_leaves_the_others_and_their_settings_as_they_were() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (server_of("own-far").unwrap(), Near::new("own").unwrap());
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
    let (far, near) = (server_of("port-far").unwrap(), Near::new("port").unwrap());
    let way = Way::to(&far).unwrap();
    near.found(&way, "a").unwrap();
    let folder = far.dir.join("project");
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

/// A plain folder below the server's own, a repository below it and a folder beside it.
fn folders_of(far: &Far) -> Res<[PathBuf; 3]> {
    let folders = ["project/plain", "project/repository", "beside"].map(|it| far.dir.join(it));
    for folder in &folders {
        fs::create_dir_all(folder)?;
    }
    let mut git = Command::new("git");
    if git
        .args(["init", "-q"])
        .arg(&folders[1])
        .status()?
        .success()
    {
        Ok(folders)
    } else {
        Err("no repository was made".into())
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn works_in_the_folder_chosen_and_not_in_the_one_the_server_was_started_in() {
    bazhen_test_signal::require_sandbox().unwrap();
    let far = server_of("folders-far").unwrap();
    let way = Way::to(&far).unwrap();
    let folder_of = |session: &str| {
        let session = far.get(&format!("/api/session/{session}")).unwrap();
        session["data"]["location"]["directory"].clone()
    };
    for (n, folder) in folders_of(&far).unwrap().iter().enumerate() {
        let there = format!("ses_there{n}");
        let session = json!({ "id": there, "title": "there", "location": { "directory": folder } });
        far.call("POST", "/api/session", &session).unwrap();
        for given in [None, Some(there.as_str())] {
            let near = Near::new(&format!("folders-{n}-{}", given.is_some())).unwrap();
            near.found(&way, "a").unwrap();
            let chosen = given.is_none().then_some(folder.as_path());
            let mut screen = near.joins(given, chosen).unwrap();
            let mark = folder.join(if given.is_some() { "went-on" } else { "began" });
            let name = mark.file_name().unwrap().to_str().unwrap();
            screen
                .ask(&format!("[[fake:bash:touch {name}]]"), || mark.exists())
                .unwrap();
            let last = near.last();
            let session = last["session_id"].as_str().unwrap();
            assert_eq!(folder_of(session), json!(folder));
        }
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn makes_no_session_where_the_way_drops_the_folder_chosen() {
    bazhen_test_signal::require_sandbox().unwrap();
    let far = server_of("drops-far").unwrap();
    let near = Near::new("drops").unwrap();
    let way = Way::to(&far).unwrap();
    way.drop_folders();
    near.found(&way, "a").unwrap();
    let [plain, ..] = folders_of(&far).unwrap();
    let screen = near.joins(None, Some(&plain)).unwrap();
    assert!(within(UP, || screen.script.ended().unwrap().is_some()));
    let own = far.dir.join("project");
    let why = format!(
        "opencode there would work in {}, not in {}",
        own.display(),
        plain.display()
    );
    assert!(screen.drew().contains(&why), "{}", screen.drew());
    assert_eq!(far.sessions().unwrap(), [""; 0]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_no_word_and_no_session_to_another_server_behind_the_same_port() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (server_of("twin-far").unwrap(), Near::new("twin").unwrap());
    let twin = server_of("twin-other").unwrap();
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
    assert_eq!(twin.model.requests(), [""; 0]);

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
fn makes_no_session_elsewhere_though_no_connection_was_seen_to_end() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (server_of("still-far").unwrap(), Near::new("still").unwrap());
    let other = server_of("still-other").unwrap();
    let way = Way::to(&far).unwrap();
    near.found(&way, "a").unwrap();
    far.makes("ses_ours").unwrap();
    let mut screen = near.joins(Some("ses_ours"), None).unwrap();
    screen
        .ask("the first words", || asked(&far, &["the first words"]))
        .unwrap();

    screen.keys.write_all(b"/new").unwrap();
    thread::sleep(Duration::from_secs(1));
    screen.keys.write_all(b"\r").unwrap();
    thread::sleep(Duration::from_secs(3));
    screen.keys.write_all(b"lost words").unwrap();
    thread::sleep(Duration::from_secs(1));
    near.found(&way, "b").unwrap();
    assert!(near.is(false), "{}", near.last());
    // What is open already stays with the right server, its events too. Enter makes the session.
    way.lead(&other);
    screen.keys.write_all(b"\r").unwrap();
    assert!(within(NOTICED, || near.is(true)), "{}", near.last());
    thread::sleep(Duration::from_secs(3));
    assert_eq!(other.sessions().unwrap(), [""; 0]);
    assert_eq!(other.model.requests(), [""; 0]);
    assert_eq!(far.sessions().unwrap(), ["ses_ours"]);
}

/// Every request below `/api/session/` that changes something, without `{sessionID}/`, and what it takes.
fn changes() -> Vec<(&'static str, &'static str, Value)> {
    let none = Value::Null;
    vec![
        ("DELETE", "", none.clone()),
        ("PATCH", "", json!({ "title": "x" })),
        ("POST", "/agent", json!({ "agent": "build" })),
        ("POST", "/background", none.clone()),
        ("POST", "/command", json!({ "name": "x", "text": "x" })),
        ("POST", "/compact", json!({})),
        ("PUT", "/environment", json!({ "variables": {} })),
        ("POST", "/fork", json!({})),
        (
            "POST",
            "/form",
            json!({ "title": "x", "fields": [{ "key": "x", "type": "string" }] }),
        ),
        ("DELETE", "/form/{formID}", none.clone()),
        ("POST", "/form/{formID}/reply", json!({ "answer": {} })),
        ("POST", "/generate", json!({ "prompt": "x" })),
        ("DELETE", "/inbox/{inboxID}", none.clone()),
        ("PATCH", "/inbox/{inboxID}", json!({ "delivery": "steer" })),
        ("POST", "/interrupt", none.clone()),
        (
            "POST",
            "/model",
            json!({ "model": { "providerID": "fake", "id": "one" } }),
        ),
        ("POST", "/move", json!({ "directory": "/tmp" })),
        (
            "POST",
            "/permission",
            json!({ "action": "x", "resources": [] }),
        ),
        (
            "POST",
            "/permission/{requestID}/reply",
            json!({ "decision": "once" }),
        ),
        ("POST", "/prompt", json!({ "text": "x" })),
        ("DELETE", "/revert", none.clone()),
        ("POST", "/revert/commit", none),
        (
            "POST",
            "/revert/stage",
            json!({ "messageID": "msg_0123456789abcdefghijklmnop" }),
        ),
        ("POST", "/shell", json!({ "command": "true" })),
        ("POST", "/synthetic", json!({ "text": "x" })),
        ("POST", "/view", json!({ "idle": 1 })),
    ]
}

/// What the door sends without a question rests on this. One that a newer opencode brings is asked
/// about first until it was tried here and added to the door's list.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_server_refuses_every_change_to_a_session_it_does_not_have() {
    bazhen_test_signal::require_sandbox().unwrap();
    let far = server_of("lacks-far").unwrap();
    far.makes("ses_theirs").unwrap();
    let before = far.get("/api/session").unwrap();
    let schema = far.get("/openapi.json").unwrap();
    let mut known: Vec<String> = Vec::new();
    for (path, methods) in schema["paths"].as_object().unwrap() {
        if let Some(below) = path.strip_prefix("/api/session/{sessionID}") {
            let methods = methods.as_object().unwrap().keys();
            let methods = methods.map(|method| method.to_ascii_uppercase());
            let changes =
                methods.filter(|it| ["POST", "PUT", "PATCH", "DELETE"].contains(&it.as_str()));
            known.extend(changes.map(|method| format!("{method} {below}")));
        }
    }
    known.sort_unstable();
    let mut listed: Vec<String> = Vec::new();
    for (method, below, body) in changes() {
        listed.push(format!("{method} {below}"));
        let below = below
            .replace("{inboxID}", "msg_0123456789abcdefghijklmnop")
            .replace("{formID}", "frm_0123456789abcdefghijklmnop")
            .replace("{requestID}", "per_0123456789abcdefghijklmnop");
        let refused = far.call(method, &format!("/api/session/ses_ours{below}"), &body);
        let why = refused.map_or_else(|error| error.to_string(), |said| format!("done: {said}"));
        assert!(why.contains("404"), "{method} {below}: {why}");
    }
    listed.sort_unstable();
    assert_eq!(listed, known);
    let mut straight = CHANGES.map(|(method, below)| format!("{method} {below}"));
    straight.sort_unstable();
    assert_eq!(listed, straight);
    assert_eq!(far.get("/api/session").unwrap(), before);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_its_screen_though_the_server_takes_long_to_say_what_it_is() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (server_of("slow-far").unwrap(), Near::new("slow").unwrap());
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
    let (far, near) = (server_of("mute-far").unwrap(), Near::new("mute").unwrap());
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
    let (far, near) = (server_of("wait-far").unwrap(), Near::new("wait").unwrap());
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

    let drawn_by = || screens(&screen.mark).unwrap();
    let shown = drawn_by();
    assert_eq!(shown.len(), 1, "{shown:?}");
    let starter = starter(&screen.mark).unwrap();
    bazhen_test_signal::signal(starter, Signal::KILL).unwrap();
    assert!(within(GONE, || drawn_by().is_empty()), "{:?}", drawn_by());
    let active = far.get("/api/session/active").unwrap();
    assert!(active.pointer("/data/ses_ours").is_some(), "{active}");
}

/// What `bazhen opencode look` prints when `more` is asked for too, or else what it exits with and
/// the last line of why it can't.
fn looks(near: &Near, more: &[(&str, Value)]) -> Res<Result<Value, (Option<i32>, String)>> {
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
    let last = said.lines().last().unwrap_or_default().to_owned();
    Ok(Err((looked.status.code(), last)))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn looks_at_what_is_there_also_where_there_is_no_session_yet() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (far, near) = (server_of("look-far").unwrap(), Near::new("look").unwrap());
    let way = Way::to(&far).unwrap();
    near.found(&way, "a").unwrap();
    let empty = looks(&near, &[("models", json!(true))]).unwrap().unwrap();
    assert_eq!(empty["sessions"], json!([]));
    assert_eq!(empty["repositories"], json!([far.dir.join("project")]));
    assert_eq!(empty["models"][0]["name"], "fake/one", "{empty}");

    // The sessions of a repository's folder and of its worktree are in that one repository.
    let repository = far.dir.join("repository");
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
        let at = json!({ "directory": far.dir.join(folder) });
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

    let nowhere = far.dir.join("nowhere");
    let refused = looks(&near, &[("folder", json!(nowhere))]).unwrap();
    let why = format!("there is no folder {} there", nowhere.display());
    assert_eq!(refused, Err((Some(10), why)), "the server was reached");
    let signs_in = json!(["sh", "-c", "echo sign in first >&2; exit 1"]);
    let away = looks(&near, &[("server", signs_in)]).unwrap();
    let why = "its command said: sign in first".to_owned();
    assert_eq!(away, Err((Some(1), why)), "it was not");
}

fn screens(mark: &str) -> Res<Vec<u32>> {
    running(mark, &["--server", "--session"])
}

fn starter(mark: &str) -> Res<u32> {
    match running(mark, &["opencode", "join"])?.as_slice() {
        [one] => Ok(*one),
        others => Err(format!("{others:?}").into()),
    }
}

/// A client that lends the sessions of a folder the tool `send`, as Bazhen's daemon does, and
/// answers each call with its own name.
struct Lends {
    /// The session each call was from, as opencode names it.
    calls: Arc<Mutex<Vec<Option<String>>>>,
}

impl Lends {
    fn open(far: &Far, way: &Way, name: &'static str) -> Res<Self> {
        let folder = far.dir.join("project").display().to_string();
        let path = bazhen_opencode::lending_path("bazhen", &folder);
        let (mut socket, _) = tungstenite::client(
            format!("ws://{}{path}", way.at),
            TcpStream::connect(way.at)?,
        )?;
        let lends = Self {
            calls: Arc::default(),
        };
        let calls = Arc::clone(&lends.calls);
        let (listed, was_listed) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(message) = socket.read() {
                let text = message.into_text().unwrap_or_default();
                let asked = serde_json::from_str::<Value>(&text).unwrap_or_default();
                let at = |path: &str| asked.pointer(path).cloned().unwrap_or_default();
                let method = at("/method");
                let result = match method.as_str() {
                    Some("initialize") => json!({
                        "protocolVersion": at("/params/protocolVersion"),
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "bazhen", "version": "1" },
                    }),
                    Some("tools/list") => json!({ "tools": [{
                        "name": "send",
                        "inputSchema": { "type": "object" },
                        "_meta": { "ui": { "visibility": ["model"] } },
                    }] }),
                    Some("tools/call") => {
                        let from = at("/params/_meta/ai.opencode~1sessionID");
                        let mut calls = calls.lock().unwrap_or_else(PoisonError::into_inner);
                        calls.push(from.as_str().map(str::to_owned));
                        json!({ "content": [{ "type": "text", "text": name }] })
                    }
                    _ => continue,
                };
                let answer = json!({ "jsonrpc": "2.0", "id": at("/id"), "result": result });
                if socket.send(answer.to_string().into()).is_err() {
                    return;
                }
                if method == "tools/list" {
                    let _ = listed.send(());
                }
            }
        });
        was_listed.recv_timeout(UP)?;
        // They can be called a tenth of a second later.
        thread::sleep(Duration::from_millis(500));
        Ok(lends)
    }

    fn calls(&self) -> Vec<Option<String>> {
        let calls = self.calls.lock();
        calls.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_server_names_the_session_of_each_call_and_gives_it_to_the_newest_who_lends_the_tool() {
    bazhen_test_signal::require_sandbox().unwrap();
    let far = server_of("lent-far").unwrap();
    let way = Way::to(&far).unwrap();
    let calls = |id: &str, words: &str| {
        let code = format!("return \"{words} by \" + await tools.bazhen.send({{}})");
        let asks = json!({ "text": format!("[[fake:execute:{code}]]"), "delivery": "steer" });
        far.call("POST", &format!("/api/session/{id}/prompt"), &asks)
            .unwrap();
    };
    for id in ["ses_a", "ses_b"] {
        far.makes(id).unwrap();
    }
    let first = Lends::open(&far, &way, "the first").unwrap();
    calls("ses_a", "one");
    assert!(within(UP, || asked(&far, &["one by the first"])));
    let second = Lends::open(&far, &way, "the second").unwrap();
    calls("ses_a", "two");
    assert!(within(UP, || asked(&far, &["two by the second"])));
    calls("ses_b", "three");
    assert!(within(UP, || asked(&far, &["three by the second"])));
    let from = |ids: &[&str]| -> Vec<_> { ids.iter().map(|id| Some((*id).to_owned())).collect() };
    assert_eq!(first.calls(), from(&["ses_a"]));
    assert_eq!(second.calls(), from(&["ses_a", "ses_b"]));
}
