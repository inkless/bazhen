//! A session opened on a server elsewhere, against stand-ins: a shell script for the command that
//! finds it, the starter's own for opencode's screen, and servers in the test for those the way may
//! lead to.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bazhen_opencode::{Ask, Join, JoinError, Model, join, look};
use serde_json::{Value, json};

const SCREEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-in.sh");
const FINDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/finds.sh");

/// What a start in `/work/app` is told where the server would work in `/work`.
const WORKS_ELSEWHERE: &str = "opencode there would work in /work, not in /work/app. Start it in /work, or have the connection there pass the folder on";

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn wait_for(what: &str, mut done: impl FnMut() -> bool) -> Res<()> {
    let began = Instant::now();
    while !done() {
        if began.elapsed() > Duration::from_secs(20) {
            return Err(format!("no {what}").into());
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// What a server holds and was asked.
#[derive(Default)]
struct Held {
    sessions: HashMap<String, Value>,
    active: Vec<String>,
    /// What waits, by `<session>/permission` or `<session>/form`.
    waits: HashMap<String, Value>,
    events: Vec<Value>,
    /// Each request, as its first line's start and its headers.
    asked: Vec<String>,
    version: Option<&'static str>,
    links: Vec<TcpStream>,
    away: bool,
    /// What the sessions were prompted with.
    prompts: Vec<Value>,
    /// Whether the way there is cut over the next prompt, before it is read.
    loses_prompt: bool,
    /// Requests whose path holds this are answered with 500.
    breaks: Option<&'static str>,
    /// Whether each connection is closed after one answer.
    closes: bool,
    /// Whether a session it makes is lost at once, as one made on another server is.
    forgets: bool,
    /// The folder it says it works in, whichever it is asked about.
    names: Option<&'static str>,
    /// Where a session it makes is, whichever folder was asked for.
    makes_in: Option<Value>,
    /// The server that has this one's port once it was next asked for `ses_one`: what it says of the
    /// session is true, and too old. What it was connected to stays open, as if no end of it was seen.
    yields_to: Option<Server>,
    /// The server that has its port now.
    yielded: Option<Server>,
}

/// A server that others use too.
#[derive(Clone)]
struct Server {
    at: SocketAddr,
    held: Arc<Mutex<Held>>,
}

impl Server {
    fn start() -> Res<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let server = Self {
            at: listener.local_addr()?,
            held: Arc::default(),
        };
        let serving = server.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut held = serving.held();
                if held.away {
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                held.links.extend(stream.try_clone());
                let serving = held.yielded.clone().unwrap_or_else(|| serving.clone());
                drop(held);
                thread::spawn(move || {
                    let _ = serving.serve(&stream);
                    let _ = stream.shutdown(Shutdown::Both);
                });
            }
        });
        Ok(server)
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds a session of that id, in `/work/app`, which `parent` started or a person.
    fn holds(&self, id: &str, parent: Option<&str>) {
        let session = json!({
            "id": id,
            "parentID": parent,
            "projectID": "p1",
            "title": format!("title of {id}"),
            "location": { "directory": "/work/app" },
            "time": { "updated": 5 },
        });
        self.held().sessions.insert(id.to_owned(), session);
    }

    /// Has these sessions at work, and tells whoever follows.
    fn works(&self, active: &[&str]) {
        let mut held = self.held();
        held.active = active.iter().map(|id| (*id).to_owned()).collect();
        held.events
            .push(json!({ "type": "session.execution.started", "data": {} }));
    }

    fn cut(&self) {
        let mut held = self.held();
        held.away = true;
        for link in held.links.drain(..) {
            let _ = link.shutdown(Shutdown::Both);
        }
    }

    fn back(&self) {
        self.held().away = false;
    }

    /// The first words of each request so far.
    fn asked(&self) -> Vec<String> {
        let held = self.held();
        let firsts = held.asked.iter().filter_map(|asked| asked.lines().next());
        firsts.map(str::to_owned).collect()
    }

    /// Answers requests as opencode does, on one connection for as long as its caller keeps it.
    fn serve(&self, stream: &TcpStream) -> Res<()> {
        let mut from = BufReader::new(stream);
        loop {
            let (mut asked, mut length, mut last) = (String::new(), 0, false);
            loop {
                let mut line = String::new();
                if from.read_line(&mut line)? == 0 {
                    return Ok(());
                }
                if line == "\r\n" {
                    break;
                }
                let lower = line.trim_end().to_ascii_lowercase();
                if let Some(value) = lower.strip_prefix("content-length: ") {
                    length = value.parse()?;
                }
                last |= lower == "connection: close";
                asked.push_str(line.trim_end());
                asked.push('\n');
            }
            let mut body = vec![0; length];
            from.read_exact(&mut body)?;
            let first = asked.lines().next().unwrap_or_default().to_owned();
            last |= self.held().closes;
            self.held().asked.push(asked);
            let mut words = first.split(' ');
            let (method, path) = (words.next().ok_or("")?, words.next().ok_or("")?);
            if path.starts_with("/api/event") {
                return self.events(stream);
            }
            if path.ends_with("/prompt") && std::mem::take(&mut self.held().loses_prompt) {
                self.cut();
                return Ok(());
            }
            let (status, said) = self.answer(method, path, &body)?;
            if path == "/api/session/ses_one" {
                let mut held = self.held();
                if let Some(next) = held.yields_to.take() {
                    held.yielded = Some(next);
                }
            }
            let said = said.to_string();
            let length = said.len();
            let mut to = stream;
            write!(
                to,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n{said}"
            )?;
            if last {
                return Ok(());
            }
        }
    }

    fn events(&self, mut to: &TcpStream) -> Res<()> {
        to.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n")?;
        let mut sent = self.held().events.len();
        loop {
            let next = self.held().events.get(sent).cloned();
            if let Some(event) = next {
                sent += 1;
                write!(to, "data: {event}\n\n")?;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn answer(&self, method: &str, path: &str, body: &[u8]) -> Res<(&'static str, Value)> {
        let mut held = self.held();
        let none = ("404 Not Found", json!({ "message": "\u{1b}[2Jno such" }));
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        if query.contains("directory]=/nowhere") {
            return Ok(none);
        }
        let broken = held.breaks.is_some_and(|broken| path.contains(broken));
        if broken || query.contains("directory]=/work/file") {
            return Ok(("500 Internal Server Error", json!({ "message": "busy" })));
        }
        let ok = |said: Value| Ok(("200 OK", said));
        match (method, path) {
            (_, "/api/info") => ok(json!({ "version": held.version.unwrap_or("2.6.6") })),
            (_, "/api/location") => ok(json!({ "directory": held.names.unwrap_or("/work/app") })),
            (_, "/api/plugin") => ok(json!({ "data": [{ "id": "a" }] })),
            (_, "/api/model") => ok(json!({ "data": [
                { "providerID": "fake", "id": "one", "variants": [{ "id": "low" }] },
                { "providerID": "fake", "id": "t\u{1b}[2Jwo" },
            ] })),
            (_, "/api/project") => ok(json!([
                { "id": "p1", "canonical": "/work/app" },
                { "id": "p2", "canonical": "/work/\u{1b}[2J" },
            ])),
            ("POST", "/api/session") => {
                let mut made: Value = serde_json::from_slice(body)?;
                if let (Some(at), Some(made)) = (&held.makes_in, made.as_object_mut()) {
                    made.insert("location".to_owned(), at.clone());
                }
                let id = made
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("no id")?
                    .to_owned();
                if !std::mem::take(&mut held.forgets) {
                    held.sessions.insert(id, made.clone());
                }
                ok(json!({ "data": made }))
            }
            (_, "/api/session") => {
                let mut all: Vec<&Value> = held.sessions.values().collect();
                all.sort_by_key(|one| one["id"].to_string());
                ok(json!({ "data": all }))
            }
            // As opencode does, it lists only the jobs of the session asked for and those it started.
            (_, "/api/experimental/job") => {
                let of = query.strip_prefix("sessionID=ses_one&descendants=true");
                let jobs = of.map_or("jobs of all", |_| "jobs");
                let jobs = held.waits.get(jobs).cloned();
                ok(json!({ "data": jobs.unwrap_or_else(|| json!([])) }))
            }
            (_, "/api/session/active") => {
                let all = held.active.iter().map(|id| (id.clone(), json!({})));
                ok(json!({ "data": Value::Object(all.collect()) }))
            }
            (_, path) => {
                let rest = path.trim_start_matches("/api/session/");
                let (id, more) = rest.split_once('/').unwrap_or((rest, ""));
                let Some(session) = held.sessions.get(id) else {
                    return Ok(none);
                };
                if more.is_empty() {
                    return ok(json!({ "data": session }));
                }
                if (method, more) == ("POST", "prompt") {
                    held.prompts.push(serde_json::from_slice(body)?);
                    held.active = vec![id.to_owned()];
                    return ok(json!({}));
                }
                let waits = held.waits.get(rest).cloned();
                ok(json!({ "data": waits.unwrap_or_else(|| json!([])) }))
            }
        }
    }
}

/// A folder of one test's, with its screen's program and what its launcher's command says.
struct Scene(PathBuf);

impl Drop for Scene {
    fn drop(&mut self) {
        // What programs here wait on goes first. A report written meanwhile may keep the folder, but
        // nothing makes these anew.
        for held in ["there", "stays", "holds"] {
            let _ = self.remove(held);
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Scene {
    fn new(name: &str) -> Res<Self> {
        let mut n = 0;
        let dir = loop {
            let own = format!("bz-joined-{name}-{}-{n}", std::process::id());
            let dir = std::env::temp_dir().join(own);
            match fs::create_dir(&dir) {
                // Left by a test that was killed, in a process of the same number.
                Err(taken) if taken.kind() == ErrorKind::AlreadyExists => n += 1,
                made => {
                    made?;
                    break dir;
                }
            }
        };
        // Links, so no test writes a program: one still open for writing can't be started.
        symlink(SCREEN, dir.join("opencode"))?;
        fs::write(dir.join("there"), "")?;
        Ok(Self(dir))
    }

    fn write(&self, file: &str, text: &str) -> Res<()> {
        // Whole or not at all, as the command may read it at any time.
        fs::write(self.0.join("new"), text)?;
        Ok(fs::rename(self.0.join("new"), self.0.join(file))?)
    }

    fn remove(&self, file: &str) -> Res<()> {
        Ok(fs::remove_file(self.0.join(file))?)
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap_or_default()
    }

    /// Has the command lead to `server`, on the box of that name.
    fn leads_to(&self, server: &Server, on: Option<&str>) -> Res<()> {
        self.says("found", server, on)
    }

    /// Has it lead there once it was asked once more.
    fn next_leads_to(&self, server: &Server, on: Option<&str>) -> Res<()> {
        self.says("next", server, on)
    }

    fn says(&self, file: &str, server: &Server, on: Option<&str>) -> Res<()> {
        let found = json!({ "url": format!("http://{}", server.at), "port": 1, "box": on });
        self.write(file, &format!("{found:#}\n"))
    }

    fn server(&self) -> Vec<String> {
        vec![
            "sh".to_owned(),
            FINDS.to_owned(),
            self.0.display().to_string(),
        ]
    }

    /// One that goes on with `session`, or makes one in `/work/app`.
    fn plan(&self, session: Option<&str>) -> Join {
        let [told, there, mail, waits, left] = ["told", "there", "mail", "waits", "left"]
            .map(|it| self.0.join(it).display().to_string());
        Join {
            program: self.0.join("opencode").display().to_string(),
            launcher: "devbox".to_owned(),
            server: self.server(),
            connects: false,
            on: None,
            session: session.map(str::to_owned),
            folder: session.is_none().then(|| "/work/app".to_owned()),
            title: "a title".to_owned(),
            model: None,
            effort: None,
            // It keeps each report as a line and answers it, but for the wait, which it holds until
            // there is mail. As the real one does, it says the mail before it counts as taken: one
            // that is let go of can't, and leaves it there.
            hook: Some(format!(
                "f() {{ if [ \"$1\" = wait ]; then echo wait >>'{waits}'; n=0; while [ -e '{there}' ] && [ ! -e '{mail}' ] && [ $n -lt 1200 ]; do n=$((n+1)); sleep 0.05; done; if [ -e '{mail}' ]; then if cat '{mail}'; then mv '{mail}' '{mail}.'$$; else echo left >>'{left}'; fi; fi; else echo \"$1 $(cat)\" >>'{told}'; echo ok; fi; }}; f"
            )),
        }
    }

    /// Opens the plan's session on the side, on a screen that stays.
    fn open(&self, plan: Join) -> Res<Screen> {
        self.write("stays", "")?;
        let said = Arc::new(Mutex::new(Vec::new()));
        let saying = Arc::clone(&said);
        thread::spawn(move || {
            let mut tell = |line: &str| lock(&saying).push(line.to_owned());
            match join(&plan, &mut tell) {
                Ok(status) => tell(&format!("ended: {status}")),
                Err(error) => tell(&format!("ended: {error}")),
            }
        });
        Ok(Screen { said })
    }

    /// What the screen was started with, once it was: the door's address, the session and the
    /// password. It is given no folder: it won't start with one that isn't on this computer.
    fn shown(&self) -> Res<[String; 3]> {
        wait_for("screen", || self.read("shown").ends_with('\n'))?;
        let shown = self.read("shown");
        let words: Vec<&str> = shown.split_whitespace().collect();
        match words[..] {
            ["--server", at, "--session", id, password] => {
                Ok([at, id, password].map(str::to_owned))
            }
            _ => Err(shown.into()),
        }
    }

    /// The states told so far.
    fn states(&self) -> Vec<Value> {
        let told = self.read("told");
        let states = told.lines().filter_map(|line| line.strip_prefix("State "));
        states
            .filter_map(|state| serde_json::from_str(state).ok())
            .collect()
    }

    fn last(&self) -> Value {
        self.states().pop().unwrap_or_default()
    }

    /// Waits until the last state told says the server is away, for a reason that holds `why`.
    fn is_away(&self, why: &str) -> Res<()> {
        wait_for(&format!("state away: {why}"), || {
            self.last()
                .get("away")
                .and_then(Value::as_str)
                .is_some_and(|it| it.contains(why))
        })
        .map_err(|error| format!("{error}: {:?}", self.states()).into())
    }

    fn is_there(&self) -> Res<()> {
        wait_for("state there", || {
            let last = self.last();
            last.is_object() && last.get("away").is_none()
        })
        .map_err(|error| format!("{error}: {:?}", self.states()).into())
    }
}

struct Screen {
    said: Arc<Mutex<Vec<String>>>,
}

impl Screen {
    fn said(&self) -> String {
        lock(&self.said).join("\n")
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks at the door as the screen does, and gives back the answer, which is empty where the door
/// leads nowhere.
fn ask(door: &str, password: Option<&str>, first: &str, body: &str) -> Res<String> {
    let mut to = TcpStream::connect(door.trim_start_matches("http://"))?;
    to.set_read_timeout(Some(Duration::from_secs(10)))?;
    let login = password.map_or_else(String::new, |password| {
        let login = STANDARD.encode(format!("opencode:{password}"));
        format!("Authorization: Basic {login}\r\n")
    });
    let length = body.len();
    write!(
        to,
        "{first} HTTP/1.1\r\nHost: door\r\n{login}Content-Length: {length}\r\n\
         Connection: close\r\n\r\n{body}"
    )?;
    let mut answer = String::new();
    // One cut off gives what came before.
    let _ = to.read_to_string(&mut answer);
    Ok(answer)
}

#[test]
fn shows_a_session_that_is_there_through_a_door_of_its_own_and_changes_nothing() -> Res<()> {
    let (scene, server) = (Scene::new("picks")?, Server::start()?);
    server.holds("ses_one", None);
    server.holds("ses_other", None);
    scene.leads_to(&server, None)?;
    let before = server.held().sessions.clone();
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, id, password] = scene.shown()?;
    assert_eq!(id, "ses_one");
    assert_ne!(door, format!("http://{}", server.at));
    assert_eq!(password.len(), 64);
    let answer = ask(&door, Some(&password), "GET /api/session/ses_other", "")?;
    assert!(answer.contains("title of ses_other"), "{answer}");
    // The folder the screen is in, which the server hasn't, stands for the session's.
    let files = "GET /api/fs/list?location[directory]=";
    let here = std::env::current_dir()?;
    ask(
        &door,
        Some(&password),
        &format!("{files}{}", here.display()),
        "",
    )?;
    let there = format!("{files}/work/app ");
    let asked = server.asked();
    assert!(asked.iter().any(|it| it.starts_with(&there)), "{asked:?}");
    scene.is_there()?;
    server.works(&["ses_other"]);
    server.works(&["ses_one"]);
    wait_for("work told", || scene.last()["active"] == json!(["ses_one"]))?;
    let only_read = server.asked().iter().all(|asked| asked.starts_with("GET "));
    assert!(only_read, "{:?}", server.asked());
    assert_eq!(server.held().sessions, before);
    Ok(())
}

/// The screen's own events, which stay open for as long as the door leaves them.
struct Own(TcpStream);

impl Own {
    fn open(door: &str, password: &str) -> Res<Self> {
        let mut to = TcpStream::connect(door.trim_start_matches("http://"))?;
        let login = STANDARD.encode(format!("opencode:{password}"));
        write!(
            to,
            "GET /api/event HTTP/1.1\r\nHost: door\r\nAuthorization: Basic {login}\r\n\r\n"
        )?;
        to.set_read_timeout(Some(Duration::from_millis(200)))?;
        let mut own = Self(to);
        assert!(own.is_open()?, "it never opened");
        Ok(own)
    }

    /// Whether it is open still, once all that came was read.
    fn is_open(&mut self) -> Res<bool> {
        let mut some = [0; 4096];
        loop {
            match self.0.read(&mut some) {
                Ok(0) => return Ok(false),
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(true),
                Err(_) => return Ok(false),
            }
        }
    }
}

#[test]
fn leaves_the_screen_its_connections_while_the_server_can_not_say_what_goes_on() -> Res<()> {
    let (scene, server) = (Scene::new("breaks")?, Server::start()?);
    server.holds("ses_one", None);
    server.holds("ses_other", None);
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    scene.is_there()?;
    let mut own = Own::open(&door, &password)?;
    let told = |active: Value| {
        wait_for("state", || scene.last().get("active") == Some(&active))
            .map_err(|error| format!("{error}: {:?}", scene.states()))
    };

    // Another's session that can't be read is no reason to know nothing of the agent's.
    server.held().breaks = Some("/ses_other");
    server.works(&["ses_other", "ses_one"]);
    told(json!(["ses_one"]))?;

    // Its own can't be read: nothing is told, and it is read again though no event comes.
    let readings = || {
        let asked = server.asked();
        let first = |it: &&String| it.starts_with("GET /api/session/ses_one ");
        asked.iter().filter(first).count()
    };
    for (breaks, now, before) in [
        ("/ses_one", &[][..], &["ses_one"][..]),
        ("/permission", &["ses_one"][..], &[][..]),
    ] {
        server.held().breaks = Some(breaks);
        // One reading is several requests. One begun before that could find its session and then
        // nobody at work, so it is to be over before that changes: the next one has begun by then.
        let begun = readings();
        server.works(before);
        wait_for("new reading", || readings() > begun)?;
        server.works(now);
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(scene.last().get("active"), Some(&json!(before)));
        assert!(own.is_open()?, "{breaks} cut the screen off");
        server.held().breaks = None;
        told(json!(now))?;
    }

    // What can't be told to be the right server for now has nothing changed, and is asked again.
    server.held().breaks = Some("/ses_one");
    let change = "POST /api/asked/by-the-screen";
    assert_eq!(ask(&door, Some(&password), change, "")?, "");
    assert!(
        own.is_open()?,
        "a request that wasn't passed on cut the rest"
    );
    server.held().breaks = None;
    assert_ne!(ask(&door, Some(&password), change, "")?, "");
    let away = |state: &Value| state["away"].is_string() && state["away"] != "connecting";
    assert!(!scene.states().iter().any(away), "{:?}", scene.states());
    Ok(())
}

/// Waits until both readings of the agent's state that a start brings are over. Only the first
/// asks for messages, as the revision hasn't changed. From there on, until an event comes, only the door asks for `ses_one`.
fn is_quiet(server: &Server) -> Res<()> {
    wait_for("second reading", || {
        let asked = server.asked();
        let mut parts = asked.splitn(2, |it| it.starts_with("GET /api/event"));
        let read = parts.nth(1).unwrap_or_default();
        let [session, active, jobs, messages, second @ ..] = read else {
            return false;
        };
        messages.starts_with("GET /api/session/ses_one/message?")
            && second.iter().eq([session, active, jobs])
    })
}

#[test]
fn joins_a_server_whose_every_connection_is_closed_after_one_answer() -> Res<()> {
    let (scene, server) = (Scene::new("closes")?, Server::start()?);
    server.holds("ses_one", None);
    server.held().closes = true;
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    scene.is_there()?;
    let prompt = "POST /api/session/ses_one/prompt";
    let answer = ask(&door, Some(&password), prompt, "{}")?;
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    let asked = server.asked();
    assert!(asked.iter().any(|it| it.starts_with(prompt)), "{asked:?}");
    server.works(&["ses_one"]);
    wait_for("work told", || scene.last()["active"] == json!(["ses_one"]))
}

/// What `server` was asked, without what comes after the path.
fn asked_of(server: &Server) -> Vec<String> {
    let asked = server.asked().into_iter();
    asked.map(|it| it.replace(" HTTP/1.1", "")).collect()
}

/// A session on box `a`, seen to be there, with the door to it and its password. The other box, which
/// hasn't got that session, is where the launcher's command leads by now.
fn with_another_box(name: &str) -> Res<(Scene, Screen, [Server; 2], [String; 2])> {
    let (scene, right, other) = (Scene::new(name)?, Server::start()?, Server::start()?);
    right.holds("ses_one", None);
    right.held().closes = true;
    scene.leads_to(&right, Some("a"))?;
    let screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    scene.is_there()?;
    is_quiet(&right)?;
    scene.leads_to(&other, Some("b"))?;
    Ok((scene, screen, [right, other], [door, password]))
}

#[test]
fn has_nothing_done_on_another_box_that_took_the_port_with_no_end_of_the_old_one_seen() -> Res<()> {
    let (scene, _screen, [right, other], [door, password]) = with_another_box("took")?;
    right.held().yielded = Some(other.clone());
    let ask = |first: &str| ask(&door, Some(&password), first, "{}");
    let words = "POST /api/session/ses_one/prompt";
    let answer = ask(words)?;
    assert!(answer.starts_with("HTTP/1.1 404 "), "{answer}");
    assert_eq!(ask("PUT /api/credential")?, "");
    assert_eq!(asked_of(&other), [words, "GET /api/session/ses_one"]);
    scene.is_away("another box")
}

#[test]
fn has_a_session_made_on_the_right_box_though_another_takes_the_port_after_the_question() -> Res<()>
{
    let (scene, _screen, [right, other], [door, password]) = with_another_box("made")?;
    right.held().yields_to = Some(other.clone());
    let ask = |first: &str, body: &str| ask(&door, Some(&password), first, body);
    let made = ask("POST /api/session", r#"{"id":"ses_new"}"#)?;
    assert!(made.starts_with("HTTP/1.1 200 "), "{made}");
    assert!(right.held().yielded.is_some(), "the port never went over");
    assert_eq!(asked_of(&other), [""; 0]);
    assert_eq!(ask("POST /api/session/ses_new/prompt", "{}")?, "");
    assert_eq!(asked_of(&other), ["GET /api/session/ses_one"]);
    scene.is_away("another box")
}

#[test]
fn takes_no_session_for_the_right_boxs_that_the_screen_picked_from_another_boxs_list() -> Res<()> {
    let (scene, _screen, [right, other], [door, password]) = with_another_box("picked")?;
    other.holds("ses_theirs", None);
    let ask = |first: &str| ask(&door, Some(&password), first, "{}");
    right.held().yielded = Some(other.clone());
    let list = ask("GET /api/session")?;
    assert!(list.contains("ses_theirs"), "{list}");
    // The right box is behind the port as it is picked, and has none of that name.
    right.held().yielded = None;
    let picked = ask("GET /api/session/ses_theirs")?;
    assert!(picked.starts_with("HTTP/1.1 404 "), "{picked}");
    right.held().yielded = Some(other.clone());
    assert_eq!(ask("POST /api/session/ses_theirs/prompt")?, "");
    let asked = ["GET /api/session", "GET /api/session/ses_one"];
    assert_eq!(asked_of(&other), asked);
    scene.is_away("another box")
}

#[test]
fn asks_once_about_a_session_the_screen_makes_and_not_at_all_about_its_own() -> Res<()> {
    let (_scene, _screen, [right, _], [door, password]) = with_another_box("once")?;
    let before = right.asked().len();
    for first in [
        "POST /api/session/ses_one/prompt",
        "GET /api/model",
        "POST /api/session",
        "GET /api/session/ses_new",
        "POST /api/session/ses_new/prompt",
    ] {
        let answer = ask(&door, Some(&password), first, r#"{"id":"ses_new"}"#)?;
        assert!(answer.starts_with("HTTP/1.1 200 "), "{first}: {answer}");
    }
    let asked = asked_of(&right).split_off(before);
    let question = "GET /api/session/ses_one";
    assert_eq!(
        asked,
        [
            "POST /api/session/ses_one/prompt",
            "GET /api/model",
            question,
            "POST /api/session",
            question,
            // Whether it has that one too, and then what the screen asked.
            "GET /api/session/ses_new",
            "GET /api/session/ses_new",
            "POST /api/session/ses_new/prompt",
        ]
    );
    Ok(())
}

#[test]
fn answers_the_screens_first_question_though_the_server_is_slow_to() -> Res<()> {
    let (scene, server) = (Scene::new("first")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    server.held().breaks = Some("/ses_one");
    let info = "GET /api/info";
    assert_eq!(ask(&door, None, info, "")?.get(..12), Some("HTTP/1.1 401"));
    let answer = ask(&door, Some(&password), info, "")?;
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    assert!(answer.ends_with(r#"{"version":"2.6.6"}"#), "{answer}");
    // It asks for its events once it is there. From then on that is for the server to say.
    let _events = Own::open(&door, &password)?;
    server.held().version = Some("2.7.0");
    let answer = ask(&door, Some(&password), info, "")?;
    assert!(answer.ends_with(r#"{"version":"2.7.0"}"#), "{answer}");
    Ok(())
}

#[test]
fn says_that_the_connection_ended_before_the_screen_was_there_and_starts_it_again() -> Res<()> {
    let (scene, server) = (Scene::new("early")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, None)?;
    let screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    scene.is_there()?;
    scene.write("fails", "")?;
    server.cut();
    scene.is_away("")?;
    let info = "GET /api/info";
    assert_eq!(ask(&door, Some(&password), info, "")?, "");
    // opencode's own screen ends then.
    scene.remove("stays")?;
    let shown = || scene.read("shown").lines().count();
    wait_for("words", || {
        screen.said().contains("the connection ended before") || shown() > 1
    })?;
    assert_eq!(shown(), 1, "it was started with no server there");
    scene.write("stays", "")?;
    scene.remove("fails")?;
    let new = Server::start()?;
    new.holds("ses_one", None);
    new.held().version = Some("2.6.7");
    scene.leads_to(&new, None)?;
    wait_for("the screen again", || shown() == 2)?;
    let answer = ask(&door, Some(&password), info, "")?;
    assert!(answer.ends_with(r#"{"version":"2.6.7"}"#), "{answer}");

    // One that was there isn't started again when it ends.
    scene.is_there()?;
    scene.write("fails", "")?;
    new.cut();
    scene.is_away("")?;
    assert_eq!(ask(&door, Some(&password), "GET /api/event", "")?, "");
    scene.remove("stays")?;
    wait_for("its end", || {
        screen.said().contains("ended: ") || shown() > 2
    })?;
    assert_eq!(shown(), 2);
    Ok(())
}

#[test]
fn has_no_terminal_made_on_the_server() -> Res<()> {
    let (scene, server) = (Scene::new("terminal")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    let makes = "POST /api/experimental/session/ses_one/terminal";
    let answer = ask(&door, Some(&password), makes, "{}")?;
    assert!(answer.starts_with("HTTP/1.1 403 "), "{answer}");
    assert!(answer.contains("no terminals"), "{answer}");
    let asked = server.asked();
    assert!(!asked.iter().any(|it| it.starts_with(makes)), "{asked:?}");
    Ok(())
}

#[test]
fn makes_a_session_with_what_was_asked_and_no_rules_and_looks_again_before_it_is_shown() -> Res<()>
{
    let (scene, server) = (Scene::new("makes")?, Server::start()?);
    scene.leads_to(&server, None)?;
    let plan = Join {
        model: Model::parse("fake/one"),
        effort: Some("low".to_owned()),
        ..scene.plan(None)
    };
    let ended = join(&plan, &mut |_| {})?;
    assert_eq!(ended.code(), Some(7), "the screen's own code");
    let [_, id, _] = scene.shown()?;
    let sessions = server.held().sessions.clone();
    assert_eq!(
        sessions.into_iter().collect::<Vec<_>>(),
        [(
            id.clone(),
            json!({
                "id": id,
                "title": "a title",
                "location": { "directory": "/work/app" },
                "model": { "providerID": "fake", "id": "one", "variant": "low" },
            })
        )]
    );
    assert_eq!(scene.read("asked").lines().count(), 2);
    Ok(())
}

#[test]
fn refuses_a_folder_a_model_an_effort_or_a_version_that_is_not_there_and_makes_nothing() -> Res<()>
{
    let (scene, server) = (Scene::new("refuses")?, Server::start()?);
    scene.leads_to(&server, None)?;
    let plan = scene.plan(None);
    let refused = |plan: Join| match join(&plan, &mut |_| {}) {
        Ok(_) => "it started".to_owned(),
        Err(error) => error.to_string(),
    };
    let folder = |folder: &str| Join {
        folder: Some(folder.to_owned()),
        ..plan.clone()
    };
    let model = |model: &str, effort: Option<&str>| Join {
        model: Model::parse(model),
        effort: effort.map(str::to_owned),
        ..plan.clone()
    };
    assert_eq!(
        refused(folder("/nowhere")),
        "there is no folder /nowhere there"
    );
    assert_eq!(
        refused(folder("/work/file")),
        "opencode can't work in /work/file there: it answered 500"
    );
    assert_eq!(
        refused(folder("app")),
        "a new session needs a folder there, from / on"
    );
    assert_eq!(
        refused(model("fake/two", None)),
        "there is no model fake/two there; it has fake/one"
    );
    assert_eq!(
        refused(model("fake/one", Some("max"))),
        "fake/one takes no effort max there; it takes low"
    );
    server.held().version = Some("2.5.0");
    assert_eq!(
        refused(plan.clone()),
        "opencode there is 2.5.0; Bazhen opens sessions on opencode 2 from 2.5.1 on"
    );
    assert_eq!(
        (server.held().sessions.len(), scene.read("shown")),
        (0, String::new())
    );
    Ok(())
}

#[test]
fn makes_no_session_where_the_server_answers_for_another_folder_than_the_one_asked() -> Res<()> {
    let (scene, server) = (Scene::new("names")?, Server::start()?);
    scene.leads_to(&server, None)?;
    server.held().names = Some("/work");
    let ended = join(&scene.plan(None), &mut |_| {}).map_err(|error| error.to_string());
    assert_eq!(ended, Err(WORKS_ELSEWHERE.to_owned()));
    assert_eq!(
        (server.held().sessions.len(), scene.read("shown")),
        (0, String::new())
    );
    // A person learns it before anything is started, too.
    let ask = Ask {
        server: scene.server(),
        search: None,
        session: None,
        models: false,
        folder: Some("/work/app".to_owned()),
    };
    let refused = look(&ask, &mut |_| {}).map_err(|error| error.to_string());
    assert_eq!(refused.err().as_deref(), Some(WORKS_ELSEWHERE));
    Ok(())
}

#[test]
fn shows_no_screen_of_a_session_that_was_made_in_another_folder_than_the_one_asked() -> Res<()> {
    for (at, why) in [
        (
            json!({ "directory": "/work" }),
            "the session made there is in /work, not in /work/app, and stays there, empty. Start it in /work, or have the connection there pass the folder on",
        ),
        (
            Value::Null,
            "the session made there doesn't say that it is in /work/app, and stays there, empty",
        ),
    ] {
        let (scene, server) = (Scene::new("made-in")?, Server::start()?);
        scene.leads_to(&server, None)?;
        server.held().makes_in = Some(at);
        let ended = join(&scene.plan(None), &mut |_| {}).map_err(|error| error.to_string());
        assert_eq!(ended, Err(why.to_owned()));
        // It isn't tried again, which would leave another there.
        assert_eq!(
            (server.held().sessions.len(), scene.read("shown")),
            (1, String::new())
        );
    }
    Ok(())
}

#[test]
fn makes_another_session_under_a_new_id_when_the_first_is_not_there_afterwards() -> Res<()> {
    let (scene, server) = (Scene::new("again")?, Server::start()?);
    scene.leads_to(&server, None)?;
    server.held().forgets = true;
    let _screen = scene.open(scene.plan(None))?;
    let [_, id, ..] = scene.shown()?;
    let made: Vec<String> = server.held().sessions.keys().cloned().collect();
    assert_eq!(made, [id]);
    let posts = server.asked();
    let posts = posts
        .iter()
        .filter(|asked| asked.starts_with("POST "))
        .count();
    assert_eq!(posts, 2);
    Ok(())
}

#[test]
fn keeps_every_caller_without_its_password_from_the_server() -> Res<()> {
    let (scene, server) = (Scene::new("password")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    for wrong in [None, Some("guessed")] {
        let answer = ask(&door, wrong, "GET /api/asked/by-a-stranger", "")?;
        assert!(answer.starts_with("HTTP/1.1 401 "), "{answer}");
    }
    ask(
        &door,
        Some(&password),
        "POST /api/asked/by-the-screen",
        "{}",
    )?;
    let held = server.held();
    let strange = held.asked.iter().any(|asked| asked.contains("stranger"));
    assert!(!strange, "{:?}", held.asked);
    let ours = held.asked.iter().find(|asked| asked.contains("the-screen"));
    let ours = ours.ok_or("the screen's own was not led on")?;
    assert!(!ours.to_lowercase().contains("authorization"), "{ours}");
    assert!(ours.contains(&format!("Host: {}", server.at)), "{ours}");
    Ok(())
}

#[test]
fn leads_to_the_server_again_when_it_is_back_at_another_address() -> Res<()> {
    let (scene, old, new) = (Scene::new("moves")?, Server::start()?, Server::start()?);
    old.holds("ses_one", None);
    new.holds("ses_one", None);
    scene.leads_to(&old, Some("a"))?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    scene.is_there()?;
    scene.write("words", "asleep\n")?;
    scene.write("fails", "")?;
    old.cut();
    scene.is_away("asleep")?;
    let session = "GET /api/session/ses_one";
    assert_eq!(ask(&door, Some(&password), session, "")?, "");
    scene.leads_to(&new, Some("a"))?;
    scene.remove("fails")?;
    scene.is_there()?;
    let answer = ask(&door, Some(&password), session, "")?;
    assert!(answer.contains("ses_one"), "{answer}");
    assert_eq!(scene.last()["box"], "a");
    Ok(())
}

/// Leads the way from the right box to a twin of it that is called `twin_is`, which gets nothing.
fn leads_to_a_twin(name: &str, twin_is: Option<&str>) -> Res<()> {
    let (scene, right, twin) = (Scene::new(name)?, Server::start()?, Server::start()?);
    right.holds("ses_one", None);
    twin.holds("ses_one", None);
    scene.leads_to(&right, Some("a"))?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    scene.is_there()?;
    scene.leads_to(&twin, twin_is)?;
    right.cut();
    scene.is_away("another box")?;
    let prompt = "POST /api/session/ses_one/prompt";
    ask(&door, Some(&password), prompt, "{}")?;
    assert_eq!(twin.asked(), [""; 0]);
    right.back();
    scene.leads_to(&right, Some("a"))?;
    scene.is_there()?;
    ask(&door, Some(&password), prompt, "{}")?;
    assert!(right.asked().iter().any(|asked| asked.starts_with(prompt)));
    assert_eq!(twin.asked(), [""; 0]);
    Ok(())
}

#[test]
fn sends_nothing_to_another_box_that_holds_the_same_session() -> Res<()> {
    leads_to_a_twin("twin", Some("b"))
}

#[test]
fn sends_nothing_to_a_box_that_has_no_name_any_more() -> Res<()> {
    leads_to_a_twin("nameless", None)
}

#[test]
fn starts_on_no_other_box_than_the_one_its_session_is_on() -> Res<()> {
    let (scene, twin) = (Scene::new("start-twin")?, Server::start()?);
    twin.holds("ses_one", None);
    scene.leads_to(&twin, Some("b"))?;
    let plan = Join {
        on: Some("a".to_owned()),
        ..scene.plan(Some("ses_one"))
    };
    let screen = scene.open(plan)?;
    scene.is_away("another box")?;
    assert_eq!((twin.asked(), scene.read("shown")), (vec![], String::new()));
    assert!(
        screen
            .said()
            .contains("devbox: its command leads to another box now")
    );
    Ok(())
}

#[test]
fn passes_no_words_on_to_a_server_without_the_session_and_looks_for_the_right_one() -> Res<()> {
    let (scene, server) = (Scene::new("without")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let [door, _, password] = scene.shown()?;
    scene.is_there()?;
    // Only the door can find out that another server answers at the same address.
    is_quiet(&server)?;
    let sessions = std::mem::take(&mut server.held().sessions);
    let answer = ask(
        &door,
        Some(&password),
        "POST /api/session",
        "{\"id\":\"ses_new\"}",
    )?;
    assert_eq!(answer, "");
    scene.is_away("there is no session ses_one there: it was deleted, or this is another box")?;
    assert_eq!(server.held().sessions.len(), 0);
    server.held().sessions = sessions;
    scene.is_there()?;
    Ok(())
}

/// Another box may take the port between what the command says and the look for the session.
#[test]
fn takes_no_box_that_came_in_between_for_one_its_session_was_deleted_on() -> Res<()> {
    let (scene, right, other) = (Scene::new("between")?, Server::start()?, Server::start()?);
    right.holds("ses_one", None);
    scene.leads_to(&other, Some("a"))?;
    scene.next_leads_to(&other, Some("b"))?;
    let screen = scene.open(Join {
        on: Some("a".to_owned()),
        ..scene.plan(Some("ses_one"))
    })?;
    wait_for("end of the look", || {
        ["Trying again", "ended: "]
            .iter()
            .any(|end| screen.said().contains(end))
    })?;
    assert!(screen.said().contains("another box"), "{}", screen.said());
    scene.leads_to(&right, Some("a"))?;
    assert_eq!(scene.shown()?[1], "ses_one");
    Ok(())
}

#[test]
fn says_that_its_session_was_deleted_and_looks_no_more() -> Res<()> {
    let (scene, server) = (Scene::new("deleted")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, Some("a"))?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    scene.is_there()?;
    server.held().sessions.clear();
    server
        .held()
        .events
        .push(json!({ "type": "session.deleted", "data": {} }));
    scene.is_away("the session ses_one was deleted there")?;
    let asked = scene.read("asked");
    thread::sleep(Duration::from_secs(3));
    assert_eq!(scene.read("asked"), asked);
    Ok(())
}

#[test]
fn tells_only_what_its_own_session_and_those_it_started_do() -> Res<()> {
    let (scene, server) = (Scene::new("own")?, Server::start()?);
    server.holds("ses_one", None);
    server.holds("ses_child", Some("ses_one"));
    server.holds("ses_grandchild", Some("ses_child"));
    server.holds("ses_other", None);
    server.holds("ses_others_child", Some("ses_other"));
    for (of, what) in [
        ("ses_grandchild/permission", "per_ours"),
        ("ses_other/permission", "per_theirs"),
        ("ses_others_child/form", "frm_theirs"),
    ] {
        let waits = json!([{ "id": what }]);
        server.held().waits.insert(of.to_owned(), waits);
    }
    for (of, id) in [("jobs", "sh_ours"), ("jobs of all", "sh_theirs")] {
        let jobs = json!([{ "kind": "shell", "id": id, "status": "running", "command": "make" }]);
        server.held().waits.insert(of.to_owned(), jobs);
    }
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    scene.is_there()?;
    server.works(&["ses_other", "ses_others_child", "ses_grandchild"]);
    let active = || scene.last().get("active").cloned();
    wait_for("work told", || active().is_some_and(|all| all != json!([])))?;
    assert_eq!(active(), Some(json!(["ses_grandchild"])));
    assert_eq!(scene.last()["permissions"], json!(["per_ours"]));
    assert_eq!(scene.last()["background"][0]["id"], json!("sh_ours"));
    let told = scene.read("told");
    assert!(
        !told.contains("theirs") && !told.contains("ses_other"),
        "{told}"
    );
    // A request is answered on the screen alone: the daemon isn't asked.
    let events = told.lines().filter_map(|line| line.split(' ').next());
    let mut events: Vec<&str> = events.collect();
    events.sort_unstable();
    events.dedup();
    assert_eq!(events, ["SessionStart", "State"]);
    Ok(())
}

/// The mail `ids`, as the daemon hands it over.
fn mail(ids: &[&str]) -> Vec<Value> {
    let prompt = |id: &&str| json!({ "id": id, "text": "words", "delivery": "steer" });
    ids.iter().map(prompt).collect()
}

#[test]
fn tells_where_its_server_is_and_gives_it_the_mail_and_says_that_it_has_it() -> Res<()> {
    let (scene, server) = (Scene::new("mail")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    let at = json!(server.at.to_string());
    wait_for("address told", || scene.last()["at"] == at)?;
    assert_eq!(scene.last()["folder"], json!("/work/app"));
    let sent = mail(&["msg_one", "msg_two"]);
    scene.write("mail", &json!(sent).to_string())?;
    let ids = json!(["msg_one", "msg_two"]);
    let told = || {
        let states = scene.states().into_iter();
        states.filter(|state| state["messages"] == ids).collect()
    };
    wait_for("mail told", || !Vec::is_empty(&told()))?;
    assert_eq!(server.held().prompts, sent);
    let told: Vec<Value> = told();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["active"], json!(["ses_one"]));
    Ok(())
}

#[test]
fn takes_no_mail_while_its_server_is_away_and_takes_it_once_it_is_back() -> Res<()> {
    let (scene, server) = (Scene::new("held")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    wait_for("wait for mail", || !scene.read("waits").is_empty())?;
    let asked = scene.read("asked");
    server.cut();
    scene.is_away("")?;
    assert_eq!(scene.last().get("at"), None);
    // The wait held before is let go of before the way is looked for.
    wait_for("look for the way", || scene.read("asked") != asked)?;
    scene.write("mail", &json!(mail(&["msg_one"])).to_string())?;
    let is_taken = || !scene.0.join("mail").exists();
    wait_for("end of that wait", || {
        is_taken() || !scene.read("left").is_empty()
    })?;
    // Time for another wait to begin, which none does.
    thread::sleep(Duration::from_secs(3));
    assert!(!is_taken(), "it was taken");
    server.back();
    wait_for("mail told", || {
        let mut states = scene.states().into_iter();
        states.any(|state| state["messages"] == json!(["msg_one"]))
    })?;
    assert_eq!(server.held().prompts, mail(&["msg_one"]));
    Ok(())
}

#[test]
fn gives_mail_again_that_the_way_was_lost_over() -> Res<()> {
    let (scene, server) = (Scene::new("lost-mail")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, None)?;
    let _screen = scene.open(scene.plan(Some("ses_one")))?;
    wait_for("wait for mail", || !scene.read("waits").is_empty())?;
    let waits = scene.read("waits");
    server.held().loses_prompt = true;
    scene.write("mail", &json!(mail(&["msg_one"])).to_string())?;
    wait_for("way lost", || server.held().away)?;
    scene.is_away("")?;
    server.back();
    // What was taken is told before more is waited for.
    wait_for("next wait for mail", || scene.read("waits") != waits)?;
    let told = scene.states().into_iter();
    let told = told.filter(|state| state["messages"] == json!(["msg_one"]));
    assert!(
        told.count() > 0,
        "it wasn't given again: {:?}",
        server.held().prompts
    );
    assert_eq!(server.held().prompts, mail(&["msg_one"]));
    Ok(())
}

#[test]
fn waits_for_a_server_that_is_away_when_it_starts_and_says_why_in_plain_words() -> Res<()> {
    let (scene, server) = (Scene::new("away")?, Server::start()?);
    server.holds("ses_one", None);
    scene.leads_to(&server, None)?;
    scene.write("words", "\u{1b}[2Jsign in\u{7} first\n")?;
    scene.write("fails", "")?;
    let screen = scene.open(scene.plan(Some("ses_one")))?;
    scene.is_away("[2Jsign in first")?;
    let told = scene.read("told");
    assert!(told.contains("SessionStart "), "{told}");
    assert_eq!(scene.read("shown"), "");
    scene.remove("fails")?;
    scene.shown()?;
    scene.is_there()?;
    let said = screen.said();
    assert!(
        said.starts_with("Connecting to devbox…\n[2Jsign in first\n"),
        "{said}"
    );
    assert!(
        said.contains("devbox: [2Jsign in first\nTrying again in 1 s."),
        "{said}"
    );
    assert!(!said.contains(['\u{1b}', '\u{7}']), "{said}");
    Ok(())
}

#[test]
fn opens_two_at_once_whether_the_command_lets_them_join_or_refuses_the_second() -> Res<()> {
    for refuses in [false, true] {
        let name = format!("two-{refuses}");
        let (scene, other) = (Scene::new(&name)?, Scene::new(&format!("{name}-b"))?);
        let server = Server::start()?;
        server.holds("ses_one", None);
        server.holds("ses_two", None);
        scene.leads_to(&server, None)?;
        // The first to ask is held until the second has asked too, or was refused.
        scene.write("holds", "")?;
        if refuses {
            scene.write("alone", "")?;
        }
        let one = scene.open(scene.plan(Some("ses_one")))?;
        let two = other.open(Join {
            server: scene.server(),
            ..other.plan(Some("ses_two"))
        })?;
        for (shows, session) in [(&scene, "ses_one"), (&other, "ses_two")] {
            let shown = shows.shown().map_err(|error| {
                let said = [one.said(), two.said()];
                format!("{error} of {session}, refuses: {refuses}, said: {said:?}")
            })?;
            assert_eq!(shown[1], session);
        }
        let said = format!("{}\n{}", one.said(), two.said());
        assert_eq!(
            said.contains("another one is connecting"),
            refuses,
            "{said}"
        );
    }
    Ok(())
}

/// The starter never opens the way itself: that may start a computer, which is a person's to say.
#[test]
fn says_once_how_a_person_opens_the_way_where_the_launcher_has_a_command_for_it() -> Res<()> {
    let how = "bazhen agents connect devbox";
    let mut counted = Vec::new();
    for connects in [true, false] {
        let scene = Scene::new(&format!("connects-{connects}"))?;
        let screen = scene.open(Join {
            connects,
            ..scene.plan(Some("ses_one"))
        })?;
        wait_for("second try", || screen.said().contains("again in 2 s"))?;
        counted.push(screen.said().matches(how).count());
    }
    assert_eq!(counted, [1, 0]);
    Ok(())
}

/// What is told of a picked session's folder is recorded, and a new session may be made in it.
#[test]
fn tells_the_folder_of_a_session_whole_or_as_no_path() -> Res<()> {
    let (scene, server) = (Scene::new("folders")?, Server::start()?);
    server.holds("ses_a", None);
    scene.leads_to(&server, None)?;
    let ask = Ask {
        server: scene.server(),
        search: None,
        session: Some("ses_a".to_owned()),
        models: false,
        folder: None,
    };
    let long = format!("/work/{}", "a".repeat(400));
    let told = |folder: &str| -> Res<String> {
        let mut held = server.held();
        held.sessions.get_mut("ses_a").ok_or("none")?["location"]["directory"] = json!(folder);
        drop(held);
        let session = look(&ask, &mut |_| {})?.session;
        Ok(session.ok_or("no session")?.folder)
    };
    assert_eq!(told("/work/an app")?, "/work/an app");
    assert_eq!(told(&long)?, long);
    assert_eq!(told("/work/two\nlines")?, "…/work/two lines");
    Ok(())
}

#[test]
fn offers_the_servers_own_folder_only_where_no_session_there_is_in_a_repository() -> Res<()> {
    let (scene, server) = (Scene::new("own-folder")?, Server::start()?);
    scene.leads_to(&server, None)?;
    server.held().names = Some("/work/own");
    let ask = Ask {
        server: scene.server(),
        search: None,
        session: None,
        models: true,
        folder: None,
    };
    let looked = look(&ask, &mut |_| {})?;
    assert_eq!(looked.repositories, ["/work/own"]);
    assert_eq!(looked.models.map_or(0, |models| models.len()), 1);

    // A search that finds nothing isn't a server with nothing on it.
    let searched = Ask {
        search: Some("words".to_owned()),
        ..ask.clone()
    };
    assert_eq!(look(&searched, &mut |_| {})?.repositories, [""; 0]);

    server.holds("ses_a", None);
    assert_eq!(look(&ask, &mut |_| {})?.repositories, ["/work/app"]);
    Ok(())
}

#[test]
fn looks_once_at_the_sessions_repositories_and_models_and_tells_them_in_plain_lines() -> Res<()> {
    let (scene, server) = (Scene::new("look")?, Server::start()?);
    server.holds("ses_a", None);
    server.holds("ses_b", None);
    server.holds("ses_child", Some("ses_a"));
    for (id, at, said) in [
        ("ses_a", "title", json!("red\u{1b}[31m\nnext")),
        ("ses_b", "projectID", json!("p2")),
    ] {
        server.held().sessions.get_mut(id).ok_or("none")?[at] = said;
    }
    server.held().active = vec!["ses_b".to_owned()];
    scene.leads_to(&server, Some("a"))?;
    let ask = Ask {
        server: scene.server(),
        search: Some("a b&c".to_owned()),
        session: Some("ses_child".to_owned()),
        models: true,
        folder: None,
    };
    let looked = look(&ask, &mut |_| {})?;
    assert_eq!(
        serde_json::to_value(&looked)?,
        json!({
            "box": "a",
            "sessions": [
                { "id": "ses_a", "title": "red [31m next", "folder": "/work/app", "updated": 5, "working": false },
                { "id": "ses_b", "title": "title of ses_b", "folder": "/work/app", "updated": 5, "working": true },
            ],
            "session": { "id": "ses_child", "title": "title of ses_child", "folder": "/work/app", "updated": 5, "working": false },
            "repositories": ["/work/app"],
            "models": [{ "name": "fake/one", "efforts": ["low"] }],
        })
    );
    let searched = server
        .asked()
        .iter()
        .any(|a| a.contains("&search=a%20b%26c "));
    assert!(searched, "{:?}", server.asked());
    let nowhere = Ask {
        folder: Some("/nowhere".to_owned()),
        ..ask
    };
    let refused = look(&nowhere, &mut |_| {});
    assert!(
        matches!(refused, Err(JoinError::NoFolder(_))),
        "{refused:?}"
    );
    Ok(())
}
