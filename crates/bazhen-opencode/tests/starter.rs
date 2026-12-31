//! The starter against a stand-in for opencode: a shell script for its program, and a server in the
//! test for what the program's own would answer.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_opencode::{Effect, Model, Plan, Rule, StartError};
use serde_json::{Map, Value, json};

const STAND_IN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-in.sh");

/// Runs `plan`, with no one to tell what it waits for.
fn run(plan: &Plan) -> Result<ExitStatus, StartError> {
    bazhen_opencode::run(plan, &mut |_| {})
}

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// What the stand-in answers with.
#[derive(Clone)]
struct Says {
    version: &'static str,
    /// Whether a session keeps the rules it is made with.
    keeps_rules: bool,
    /// How often it is asked for its plugins before they are loaded. Until then it names models of
    /// its own alone, as opencode does.
    loads_after: u64,
    /// Whether it knows background jobs. One that doesn't refuses to be asked for their events.
    has_jobs: bool,
}

const AS_ASKED: Says = Says {
    version: "2.6.6",
    keeps_rules: true,
    loads_after: 0,
    has_jobs: true,
};

type Sessions = Arc<Mutex<HashMap<String, Value>>>;

struct Scene {
    dir: PathBuf,
    sessions: Sessions,
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Scene {
    fn new(name: &str, says: Says) -> Res<Self> {
        let dir = std::env::temp_dir().join(format!("bz-opencode-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let sessions = Sessions::default();
        let held = Arc::clone(&sessions);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (held, says) = (Arc::clone(&held), says.clone());
                // A request cut short is the starter's to report.
                thread::spawn(move || {
                    let _ = answer(&stream, &held, &says);
                });
            }
        });
        fs::write(dir.join("port"), port.to_string())?;
        // A link, so no test writes a program: one still open for writing can't be started.
        symlink(STAND_IN, dir.join("opencode"))?;
        Ok(Self { dir, sessions })
    }

    fn plan(&self, session: &str) -> Plan {
        Plan {
            program: self.dir.join("opencode").display().to_string(),
            // Its folder isn't there on a new home.
            lock: self.dir.join("data/lock").display().to_string(),
            session: session.to_owned(),
            resume: false,
            title: "a title".to_owned(),
            rules: Some(vec![Rule {
                action: "*".to_owned(),
                resource: "*".to_owned(),
                effect: Effect::Ask,
            }]),
            model: None,
            effort: None,
            agent: None,
            instructions: None,
            hook: None,
            skills: None,
        }
    }

    /// Makes these sessions run, with these permission requests and questions, all of the first.
    fn now(&self, active: &[&str], permissions: &[&str], forms: &[&str]) {
        let mut held = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let ids = |ids: &[&str]| -> Vec<Value> {
            ids.iter()
                .map(|id| json!({ "id": id, "more": 1 }))
                .collect()
        };
        let running = active
            .iter()
            .map(|id| ((*id).to_owned(), json!({ "type": "running" })));
        held.insert("active".to_owned(), Value::Object(running.collect()));
        for (n, id) in active.iter().enumerate() {
            let some = |all| if n == 0 { ids(all) } else { Vec::new() };
            held.insert(format!("{id}/permission"), json!(some(permissions)));
            held.insert(format!("{id}/form"), json!(some(forms)));
        }
    }

    /// Has the server hold `session` as one that `parent` started, or a person.
    fn holds(&self, session: &str, parent: Option<&str>) {
        let mut held = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let session = (session.to_owned(), json!({ "parentID": parent }));
        held.extend([session]);
    }

    /// Sends an event of `kind` about `session` to whoever follows them.
    fn event(&self, kind: &str, session: &str) {
        let mut held = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let event = json!({ "type": kind, "data": { "sessionID": session } });
        let sent = held.entry("events".to_owned()).or_insert(json!([]));
        if let Some(sent) = sent.as_array_mut() {
            sent.push(event);
        }
    }

    fn sessions(&self) -> HashMap<String, Value> {
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn wrote(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(file)).ok()
    }
}

/// Sends each event of the test's that `path` asks for, for as long as one is there to read them.
fn events(mut to: &TcpStream, path: &str, sessions: &Sessions) -> Res<()> {
    let mut count = 0;
    to.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n")?;
    loop {
        let held = sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let all = held.get("events").and_then(Value::as_array);
        let next = all.and_then(|all| all.get(count)).cloned();
        drop(held);
        if let Some(event) = next {
            count += 1;
            let kind = event.get("type").and_then(Value::as_str);
            if kind.is_some_and(|kind| path.split(['=', '&']).any(|asked| asked == kind)) {
                write!(to, "data: {event}\n\n")?;
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Keeps the prompt `given` at `path`, and has its session at work before that is answered, as
/// opencode does. A short turn is over by the time anyone asks.
fn prompted(held: &mut HashMap<String, Value>, path: &str, given: &Value) -> Res<()> {
    let session = path.trim_start_matches("/api/session/");
    let session = session.trim_end_matches("/prompt");
    if given.get("text").is_none_or(|text| text != "short") {
        held.insert(
            "active".to_owned(),
            json!({ session: { "type": "running" } }),
        );
    }
    let prompts = held.entry("prompts".to_owned()).or_insert(json!([]));
    prompts
        .as_array_mut()
        .ok_or("no list")?
        .push(json!([path, given]));
    Ok(())
}

/// The plugins that are loaded, which is all of them or none.
fn plugins(held: &mut HashMap<String, Value>, says: &Says) -> Value {
    let asked = held.get("asked").and_then(Value::as_u64);
    let asked = asked.unwrap_or_default() + 1;
    held.insert("asked".to_owned(), json!(asked));
    if asked > says.loads_after {
        held.insert("loaded".to_owned(), json!(true));
        return json!([{ "id": "a" }]);
    }
    json!([])
}

/// The models named now, not in the order of their names.
fn models(held: &HashMap<String, Value>) -> Value {
    if held.contains_key("loaded") {
        return json!([
            {
                "providerID": "fake",
                "id": "two/large",
                "variants": [{ "id": "low" }, { "id": "high" }],
            },
            { "providerID": "fake", "id": "one" },
        ]);
    }
    json!([{ "providerID": "opencode", "id": "its-own" }])
}

/// Writes an answer, with no body where `said` is null.
fn reply(mut to: &TcpStream, status: &str, said: &Value) -> Res<()> {
    let said = if said.is_null() {
        String::new()
    } else {
        said.to_string()
    };
    let length = said.len();
    write!(
        to,
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n{said}"
    )?;
    Ok(())
}

/// Answers one request as opencode's server would, to a caller that gives a password.
fn answer(stream: &TcpStream, sessions: &Sessions, says: &Says) -> Res<()> {
    let mut from = BufReader::new(stream);
    let (mut first, mut length, mut known) = (String::new(), 0, false);
    from.read_line(&mut first)?;
    loop {
        let mut line = String::new();
        from.read_line(&mut line)?;
        let Some((name, value)) = line.trim_end().split_once(": ") else {
            break;
        };
        match name {
            "Content-Length" => length = value.parse()?,
            "Authorization" => known = value.len() > "Basic ".len(),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body)?;
    let mut held = sessions.lock().unwrap_or_else(PoisonError::into_inner);
    let path = first.split(' ').nth(1).ok_or("no path")?;
    if known && path.starts_with("/api/event?types=") {
        drop(held);
        if !says.has_jobs && path.contains("experimental.job.updated") {
            return reply(stream, "400 Bad Request", &json!({}));
        }
        return events(stream, path, sessions);
    }
    let (status, said) = match path {
        _ if !known => ("401 Unauthorized", json!({})),
        "/api/info" => ("200 OK", json!({ "version": says.version })),
        "/api/plugin" => ("200 OK", json!({ "data": plugins(&mut held, says) })),
        "/api/model" => ("200 OK", json!({ "data": models(&held) })),
        "/api/session" => {
            let mut made: Map<String, Value> = serde_json::from_slice(&body)?;
            if !says.keeps_rules {
                made.insert("permissions".to_owned(), json!([]));
            }
            let id = made.get("id").and_then(Value::as_str).ok_or("no id")?;
            held.insert(id.to_owned(), json!(made));
            ("200 OK", json!({ "data": made }))
        }
        "/api/experimental/job" if says.has_jobs => {
            let jobs = held.get("jobs").cloned();
            (
                "200 OK",
                json!({ "data": jobs.unwrap_or_else(|| json!([])) }),
            )
        }
        "/api/session/active" => {
            let active = held.get("active").cloned();
            let active = active.unwrap_or_else(|| json!({}));
            ("200 OK", json!({ "data": active }))
        }
        other if other.ends_with("/prompt") => {
            prompted(&mut held, other, &serde_json::from_slice(&body)?)?;
            ("200 OK", json!({}))
        }
        other if other.ends_with("/reply") => {
            let given: Value = serde_json::from_slice(&body)?;
            held.insert(other.to_owned(), given);
            ("204 No Content", Value::Null)
        }
        other if other.contains("/message/") => {
            match held.get(other.trim_start_matches("/api/session/")) {
                Some(message) => ("200 OK", json!({ "data": message })),
                None => ("404 Not Found", json!({})),
            }
        }
        other if other.ends_with("/permission") || other.ends_with("/form") => {
            let waits = held.get(other.trim_start_matches("/api/session/"));
            let waits = waits.cloned().unwrap_or_else(|| json!([]));
            ("200 OK", json!({ "data": waits }))
        }
        other => {
            let mut parts = other.split('/').skip_while(|part| *part != "session");
            let session = parts.nth(1).and_then(|id| held.get_mut(id));
            match (
                session.and_then(Value::as_object_mut),
                first.split(' ').next(),
            ) {
                (None, _) => ("404 Not Found", json!({})),
                (Some(session), _) if session.contains_key("refused") => {
                    let count = session["refused"].as_u64().unwrap_or_default() + 1;
                    session.insert("refused".to_owned(), json!(count));
                    ("503 Service Unavailable", json!({}))
                }
                (Some(session), Some("PATCH")) => {
                    let given: Map<String, Value> = serde_json::from_slice(&body)?;
                    session.extend(given);
                    ("204 No Content", Value::Null)
                }
                (Some(session), Some("PUT")) => {
                    let given: Value = serde_json::from_slice(&body)?;
                    session.insert(parts.collect::<Vec<_>>().join("/"), given);
                    ("204 No Content", Value::Null)
                }
                (Some(session), _) => ("200 OK", json!({ "data": session })),
            }
        }
    };
    reply(stream, status, &said)
}

#[test]
fn makes_the_session_shows_it_on_a_server_of_its_own_and_ends_the_server_with_the_screen() -> Res<()>
{
    let scene = Scene::new("makes", AS_ASKED)?;
    let ended = run(&scene.plan("ses_one"))?;
    assert_eq!(ended.code(), Some(7), "the screen's own code");
    assert_eq!(
        scene.sessions().get("ses_one"),
        Some(&json!({
            "id": "ses_one",
            "title": "a title",
            "location": { "directory": std::env::current_dir()? },
            "permissions": [{ "action": "*", "resource": "*", "effect": "ask" }],
        }))
    );
    let served = scene.wrote("served").ok_or("no server ran")?;
    let password = served
        .trim_end()
        .strip_prefix("serve --stdio --port 0 ")
        .ok_or("the server got no password")?;
    assert_eq!(password.len(), 64);
    let shown = scene.wrote("shown").ok_or("no screen ran")?;
    assert!(shown.starts_with("--server http://127.0.0.1:"), "{shown}");
    assert!(
        shown.ends_with(&format!(" --session ses_one {password}\n")),
        "{shown}"
    );
    // The starter waits only a moment for its server, which a busy machine may need longer to end.
    let started = Instant::now();
    while scene.wrote("ended").is_none() {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the server was still there"
        );
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[test]
fn gives_the_folder_of_skills_to_its_server_alone_and_nothing_where_there_is_none() -> Res<()> {
    let settings = |scene: &Scene| {
        ["served-settings", "shown-settings"].map(|file| scene.wrote(file).unwrap_or_default())
    };
    let without = Scene::new("no-skills", AS_ASKED)?;
    run(&without.plan("ses_one"))?;
    let [served, shown] = settings(&without);
    assert_eq!(served, shown, "what the person set, if anything");
    let with = Scene::new("skills", AS_ASKED)?;
    let plan = Plan {
        skills: Some("/state/skills/named".to_owned()),
        ..with.plan("ses_one")
    };
    run(&plan)?;
    let [given, seen] = settings(&with);
    assert_eq!(seen, shown);
    let given: Value = serde_json::from_str(&given).unwrap_or_default();
    let folders = given.get("skills").and_then(Value::as_array);
    let last = folders.and_then(|folders| folders.last());
    assert_eq!(last, Some(&json!("/state/skills/named")));
    Ok(())
}

#[test]
fn goes_on_with_a_session_there_is_and_says_when_there_is_none() -> Res<()> {
    let scene = Scene::new("resumes", AS_ASKED)?;
    let resumed = Plan {
        resume: true,
        ..scene.plan("ses_one")
    };
    let refused = run(&resumed).err().ok_or("it started")?;
    assert_eq!(refused.to_string(), "opencode has no session ses_one");
    assert_eq!(scene.wrote("shown"), None);
    run(&scene.plan("ses_one"))?;
    let made = scene.sessions();
    let again = Plan {
        title: "another title".to_owned(),
        ..resumed
    };
    run(&again)?;
    assert_eq!(scene.sessions(), made, "the session was made again");
    Ok(())
}

#[test]
fn shows_no_screen_on_a_version_it_does_not_know() -> Res<()> {
    for version in ["2.5.9", "3.0.0"] {
        let says = Says {
            version,
            ..AS_ASKED
        };
        let scene = Scene::new(&format!("version-{version}"), says)?;
        let refused = run(&scene.plan("ses_one")).err().ok_or("it started")?;
        assert_eq!(
            refused.to_string(),
            format!("this is opencode {version}; Bazhen works with opencode 2 from 2.6 on")
        );
        assert_eq!((scene.wrote("shown"), scene.sessions().len()), (None, 0));
    }
    Ok(())
}

#[test]
fn shows_no_screen_when_the_session_lacks_the_rules_it_was_given() -> Res<()> {
    let says = Says {
        keeps_rules: false,
        ..AS_ASKED
    };
    let scene = Scene::new("rules", says)?;
    let refused = run(&scene.plan("ses_one")).err().ok_or("it started")?;
    assert!(matches!(refused, StartError::Rules), "{refused}");
    assert_eq!(scene.wrote("shown"), None);
    // With none given there is nothing to compare: the person's own settings stand.
    let unruled = Plan {
        rules: None,
        ..scene.plan("ses_two")
    };
    run(&unruled)?;
    Ok(())
}

#[test]
fn tells_what_a_server_that_did_not_start_said() -> Res<()> {
    let scene = Scene::new("broken", AS_ASKED)?;
    fs::write(scene.dir.join("broken"), "")?;
    let refused = run(&scene.plan("ses_one")).err().ok_or("it started")?;
    assert_eq!(
        refused.to_string(),
        "opencode's server did not start:\nno room for a database"
    );
    Ok(())
}

#[test]
fn starts_one_server_at_a_time_on_one_home() -> Res<()> {
    let scene = Scene::new("lock", AS_ASKED)?;
    thread::scope(|s| {
        let runs: Vec<_> = (0..4)
            .map(|n| {
                let plan = scene.plan(&format!("ses_{n}"));
                s.spawn(move || run(&plan).map(|ended| ended.code()))
            })
            .collect();
        for one in runs {
            let ended = one.join().map_err(|_| "a start panicked")??;
            assert_eq!(ended, Some(7));
        }
        Res::Ok(())
    })?;
    assert_eq!(scene.wrote("clashed"), None);
    Ok(())
}

#[test]
fn makes_no_session_of_an_id_that_is_taken() -> Res<()> {
    let scene = Scene::new("taken", AS_ASKED)?;
    run(&scene.plan("ses_one"))?;
    let made = scene.sessions();
    let shown = scene.wrote("shown");
    let again = Plan {
        rules: None,
        ..scene.plan("ses_one")
    };
    let refused = run(&again).err().ok_or("it started")?;
    assert_eq!(
        refused.to_string(),
        "opencode has a session ses_one already"
    );
    assert_eq!((scene.sessions(), scene.wrote("shown")), (made, shown));
    Ok(())
}

#[test]
fn shows_no_session_that_has_rules_where_none_were_asked_for() -> Res<()> {
    let scene = Scene::new("unasked", AS_ASKED)?;
    run(&scene.plan("ses_one"))?;
    let shown = scene.wrote("shown");
    let unruled = Plan {
        resume: true,
        rules: None,
        ..scene.plan("ses_one")
    };
    let refused = run(&unruled);
    assert!(matches!(refused, Err(StartError::Unasked)), "{refused:?}");
    assert_eq!(scene.wrote("shown"), shown);
    Ok(())
}

#[test]
fn goes_on_with_a_session_its_agent_moved_to_another_folder_and_leaves_it_there() -> Res<()> {
    let scene = Scene::new("moved", AS_ASKED)?;
    run(&scene.plan("ses_one"))?;
    let place = json!({ "directory": scene.dir });
    if let Some(session) = scene
        .sessions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_mut("ses_one")
        .and_then(Value::as_object_mut)
    {
        session.insert("location".to_owned(), place.clone());
    }
    let ended = run(&Plan {
        resume: true,
        ..scene.plan("ses_one")
    })?;
    assert_eq!(ended.code(), Some(7), "the screen's own code");
    assert_eq!(scene.sessions()["ses_one"]["location"], place);
    Ok(())
}

#[test]
fn makes_the_session_on_the_model_and_agent_named_and_tells_it_its_instructions() -> Res<()> {
    let scene = Scene::new("named", AS_ASKED)?;
    let named = Plan {
        model: Model::parse("fake/two/large"),
        agent: Some("plan".to_owned()),
        instructions: Some("what Bazhen says".to_owned()),
        ..scene.plan("ses_named")
    };
    run(&named)?;
    let made = scene.sessions().remove("ses_named").ok_or("no session")?;
    assert_eq!(
        [
            &made["model"],
            &made["agent"],
            &made["instructions/entries/bazhen"]
        ],
        [
            &json!({ "providerID": "fake", "id": "two/large" }),
            &json!("plan"),
            &json!({ "value": "what Bazhen says" }),
        ]
    );
    let served = scene.wrote("served").ok_or("no server ran")?;
    assert_eq!(served.lines().count(), 1, "a server more than its own");
    Ok(())
}

#[test]
fn starts_on_a_model_the_server_names_only_once_its_plugins_are_loaded() -> Res<()> {
    let says = Says {
        loads_after: 3,
        ..AS_ASKED
    };
    let scene = Scene::new("late", says)?;
    let named = Plan {
        model: Model::parse("fake/one"),
        ..scene.plan("ses_late")
    };
    let ended = run(&named).map(|ended| ended.code());
    assert!(matches!(ended, Ok(Some(7))), "{ended:?}");
    Ok(())
}

/// The models the scene's opencode lists.
fn listed(scene: &Scene) -> Result<Vec<String>, StartError> {
    let plan = scene.plan("ses_none");
    let models = bazhen_opencode::models(&plan.program, &plan.lock)?;
    Ok(models.into_iter().map(|model| model.name).collect())
}

#[test]
fn lists_with_each_model_the_efforts_opencode_names_for_it() -> Res<()> {
    let scene = Scene::new("lists-efforts", AS_ASKED)?;
    let plan = scene.plan("ses_none");
    let efforts: Vec<_> = bazhen_opencode::models(&plan.program, &plan.lock)?
        .into_iter()
        .map(|model| model.efforts)
        .collect();
    assert_eq!(efforts, [vec![], vec!["low".to_owned(), "high".to_owned()]]);
    Ok(())
}

#[test]
fn makes_a_session_at_the_effort_its_model_takes_and_none_at_another() -> Res<()> {
    let scene = Scene::new("effort", AS_ASKED)?;
    let at = |session, model, effort: &str| Plan {
        model: Model::parse(model),
        effort: Some(effort.to_owned()),
        ..scene.plan(session)
    };
    for (model, effort) in [("fake/two/large", "max"), ("fake/one", "high")] {
        let refused = run(&at("ses_no", model, effort))
            .err()
            .ok_or("it started")?;
        assert_eq!(
            refused.to_string(),
            format!("opencode's {model} takes no effort {effort}")
        );
    }
    let made = scene.sessions().contains_key("ses_no");
    assert_eq!((scene.wrote("shown"), made), (None, false));
    run(&at("ses_high", "fake/two/large", "high"))?;
    let made = scene.sessions().remove("ses_high").ok_or("no session")?;
    assert_eq!(
        made["model"],
        json!({ "providerID": "fake", "id": "two/large", "variant": "high" })
    );
    // One that is there keeps the effort it has, whatever its model takes by now.
    let again = Plan {
        resume: true,
        ..at("ses_high", "fake/two/large", "gone")
    };
    run(&again)?;
    Ok(())
}

#[test]
fn lists_the_models_by_name_once_the_plugins_are_loaded_on_a_server_it_ends() -> Res<()> {
    let says = Says {
        loads_after: 3,
        ..AS_ASKED
    };
    let scene = Scene::new("lists", says)?;
    assert_eq!(listed(&scene)?, ["fake/one", "fake/two/large"]);
    let started = Instant::now();
    while scene.wrote("ended").is_none() {
        assert!(started.elapsed() < Duration::from_secs(30), "it still ran");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!((scene.wrote("shown"), scene.wrote("clashed")), (None, None));
    Ok(())
}

#[test]
fn lists_no_models_of_an_opencode_it_does_not_know() -> Res<()> {
    let says = Says {
        version: "3.0.0",
        ..AS_ASKED
    };
    let scene = Scene::new("lists-version", says)?;
    let refused = listed(&scene);
    assert!(
        matches!(refused, Err(StartError::Version(_))),
        "{refused:?}"
    );
    Ok(())
}

#[test]
fn asks_for_no_list_of_models_and_names_nothing_where_the_plan_names_none() -> Res<()> {
    let scene = Scene::new("unnamed", AS_ASKED)?;
    run(&scene.plan("ses_unnamed"))?;
    let made = scene.sessions().remove("ses_unnamed").ok_or("no session")?;
    let mut fields: Vec<&str> = made
        .as_object()
        .ok_or("no object")?
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(fields, ["id", "location", "permissions", "title"]);
    assert_eq!(scene.sessions().get("asked"), None);
    Ok(())
}

#[test]
fn shows_no_screen_on_a_model_opencode_does_not_list() -> Res<()> {
    let scene = Scene::new("models", AS_ASKED)?;
    let on = |name: &str| Plan {
        model: Model::parse(name),
        ..scene.plan("ses_model")
    };
    let missing = run(&on("fake/tw")).map_err(|error| error.to_string());
    assert_eq!(
        missing.err().as_deref(),
        Some("opencode has no model fake/tw; `opencode models` lists those it has")
    );
    assert_eq!(scene.sessions().get("ses_model"), None);
    assert_eq!(scene.wrote("shown"), None);
    Ok(())
}

#[test]
fn puts_the_rules_it_is_given_on_a_session_it_goes_on_with() -> Res<()> {
    let scene = Scene::new("rules-again", AS_ASKED)?;
    run(&scene.plan("ses_again"))?;
    let looser = Plan {
        resume: true,
        rules: Some(vec![Rule {
            action: "edit".to_owned(),
            resource: "*".to_owned(),
            effect: Effect::Allow,
        }]),
        ..scene.plan("ses_again")
    };
    run(&looser)?;
    let held = scene.sessions().remove("ses_again").ok_or("no session")?;
    assert_eq!(held["permissions"], json!(looser.rules));
    Ok(())
}

/// The hook client's stand-in: it keeps each report as a line of `told` and answers it, but keeps
/// and answers nothing while there is a file `away`, as when the daemon is gone. A wait is held
/// until there is a file `mail`, which answers it, or `restarted`, and takes it away. A request
/// is held until there is a file of its id, which answers it, or nobody reads the answer,
/// when it leaves a file of its id that ends in `.gone`.
const HOOK: &str = r#"f() {
  cd 'DIR'; said=$(cat); [ -e away ] && return; echo "$* $said" >>told
  case $1 in
  wait)
    until [ -e restarted ]; do
      [ -e mail ] && { cat mail; rm mail; return; }
      sleep 0.02
    done
    rm restarted ;;
  PermissionRequest)
    trap '' PIPE
    id=$(echo "$said" | sed 's/.*"id":"\([a-z]*_[a-z]*\)".*/\1/')
    until [ -e "$id" ]; do
      echo 2>/dev/null || { touch "$id.gone"; return; }
      sleep 0.02
    done
    cat "$id" ;;
  *) echo taken ;;
  esac
}; f"#;

fn hook(scene: &Scene) -> String {
    HOOK.replace("DIR", &scene.dir.display().to_string())
}

/// The reports of `event` that came, once there are `count` of them.
fn told(scene: &Scene, event: &str, count: usize) -> Res<Vec<Value>> {
    let started = Instant::now();
    loop {
        let all = scene.wrote("told").unwrap_or_default();
        let of_event = all.lines().filter_map(|line| {
            let said = line.strip_prefix(event)?.strip_prefix(' ')?;
            serde_json::from_str(said).ok()
        });
        let of_event: Vec<Value> = of_event.collect();
        if of_event.len() >= count {
            return Ok(of_event);
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(format!("{count} of {event} never came: {all}").into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// A plan for `session`, reported through that stand-in.
fn reporting(scene: &Scene, session: &str) -> Plan {
    Plan {
        hook: Some(hook(scene)),
        ..scene.plan(session)
    }
}

#[test]
fn reports_the_session_through_the_hook_client_once_it_is_open() -> Res<()> {
    let scene = Scene::new("reports", AS_ASKED)?;
    let gone = Plan {
        resume: true,
        ..reporting(&scene, "ses_gone")
    };
    assert!(run(&gone).is_err());
    assert_eq!(scene.wrote("told"), None);
    run(&reporting(&scene, "ses_one"))?;
    let started = told(&scene, "SessionStart", 1)?;
    assert_eq!(started, [json!({ "session_id": "ses_one" })]);
    Ok(())
}

/// Runs `with` while an opencode agent as `plan` says runs, whose screen then ends.
fn while_it_runs(scene: &Scene, plan: Plan, with: impl FnOnce() -> Res<()>) -> Res<()> {
    fs::write(scene.dir.join("stays"), "")?;
    let running = thread::spawn(move || run(&plan).map(|_| ()));
    let done = with();
    fs::remove_file(scene.dir.join("stays"))?;
    running.join().map_err(|_| "the starter panicked")??;
    done
}

/// Waits until `session` has the rules and the instructions of `plan`.
fn is_given(scene: &Scene, session: &str, plan: &Plan) -> Res<()> {
    let started = Instant::now();
    loop {
        let held = scene.sessions().remove(session).unwrap_or_default();
        let told = plan
            .instructions
            .as_ref()
            .map(|told| json!({ "value": told }));
        if held.get("instructions/entries/bazhen") == told.as_ref()
            && held.get("permissions") == Some(&json!(plan.rules))
        {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(format!("{session} was never given them: {held}").into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn gives_each_session_of_its_screen_the_rules_and_instructions_but_not_a_subagents() -> Res<()> {
    let scene = Scene::new("screen", AS_ASKED)?;
    scene.holds("ses_missed", None);
    scene.holds("ses_child", Some("ses_one"));
    scene.holds("ses_made", None);
    scene.holds("ses_older", None);
    scene.holds("ses_untouched", None);
    let running = json!({ "ses_missed": { "type": "running" } });
    let first = [("active".to_owned(), running)];
    scene
        .sessions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .extend(first);
    let plan = Plan {
        instructions: Some("who it is".to_owned()),
        ..scene.plan("ses_one")
    };
    while_it_runs(&scene, plan.clone(), || {
        // One at work before the events are followed.
        is_given(&scene, "ses_missed", &plan)?;
        scene.event("session.created", "ses_gone");
        scene.event("session.created", "ses_child");
        scene.event("session.created", "ses_made");
        is_given(&scene, "ses_made", &plan)?;
        scene.event("session.renamed", "ses_untouched");
        scene.event("session.execution.started", "ses_older");
        is_given(&scene, "ses_older", &plan)
    })?;
    let held = scene.sessions();
    assert_eq!(held["ses_child"], json!({ "parentID": "ses_one" }));
    assert_eq!(held["ses_untouched"], json!({ "parentID": null }));
    Ok(())
}

#[test]
fn gives_the_other_sessions_theirs_while_the_server_fails_on_one_and_that_one_later() -> Res<()> {
    let scene = Scene::new("busy", AS_ASKED)?;
    let put = |id: &str, value: Value| {
        let held = scene.sessions.lock();
        held.unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_owned(), value);
    };
    put("ses_a", json!({ "refused": 0 }));
    put("ses_b", json!({}));
    put("ses_c", json!({ "refused": 0 }));
    put("active", json!({ "ses_a": {}, "ses_b": {}, "ses_c": {} }));
    let plan = scene.plan("ses_one");
    let mut meanwhile = Value::Null;
    while_it_runs(&scene, plan.clone(), || {
        // Asked for again only once all three were tried.
        let started = Instant::now();
        while scene.sessions()["ses_a"]["refused"].as_u64() < Some(2) {
            if started.elapsed() > Duration::from_secs(30) {
                return Err("ses_a was not tried again".into());
            }
            thread::sleep(Duration::from_millis(10));
        }
        meanwhile = scene.sessions()["ses_b"]["permissions"].clone();
        put("active", json!({}));
        put("ses_a", json!({}));
        put("ses_c", json!({}));
        is_given(&scene, "ses_a", &plan)?;
        is_given(&scene, "ses_c", &plan)
    })?;
    assert_eq!(meanwhile, json!(plan.rules));
    Ok(())
}

/// A state as it is told, of an agent on `session`.
fn state(session: &str, active: &[&str], permissions: &[&str], forms: &[&str]) -> Value {
    json!({
        "session_id": session, "active": active, "permissions": permissions, "forms": forms,
        "background": [], "lacking": [],
    })
}

#[test]
fn tells_what_runs_and_what_waits_after_each_event() -> Res<()> {
    let scene = Scene::new("states", AS_ASKED)?;
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        assert_eq!(told(&scene, "State", 1)?, [state("ses_one", &[], &[], &[])]);
        scene.now(&["ses_one"], &[], &[]);
        scene.event("permission.asked", "ses_one");
        let working = state("ses_one", &["ses_one"], &[], &[]);
        assert_eq!(told(&scene, "State", 2)?[1], working);
        // An event that comes before what it tells of can be read.
        scene.event("permission.asked", "ses_one");
        thread::sleep(Duration::from_millis(100));
        scene.now(&["ses_one"], &["per_a"], &[]);
        let asks = state("ses_one", &["ses_one"], &["per_a"], &[]);
        assert_eq!(told(&scene, "State", 3)?[2], asks);
        scene.now(&["ses_one"], &[], &["frm_a"]);
        scene.event("permission.asked", "ses_one");
        let questions = state("ses_one", &["ses_one"], &[], &["frm_a"]);
        assert_eq!(told(&scene, "State", 4)?[3], questions);
        // One that changes nothing is not told.
        scene.event("permission.asked", "ses_one");
        thread::sleep(Duration::from_millis(800));
        assert_eq!(told(&scene, "State", 4)?.len(), 4);
        Ok(())
    })
}

#[test]
fn tells_what_runs_in_the_background_until_it_ends_and_no_more_of_its_words_than_are_kept()
-> Res<()> {
    let scene = Scene::new("jobs", AS_ASKED)?;
    let has = |jobs: Value| {
        let held = scene.sessions.lock();
        let mut held = held.unwrap_or_else(PoisonError::into_inner);
        held.insert("jobs".to_owned(), jobs);
    };
    let job = |id: &str, status: &str, command: &str| json!({ "kind": "shell", "id": id, "sessionID": "ses_one", "status": status, "title": "t", "command": command });
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        let long = "é".repeat(1_001);
        has(json!([
            job("sh_a", "running", &long),
            job("sh_b", "completed", "ls")
        ]));
        scene.event("experimental.job.updated", "ses_one");
        let left = json!([
            { "id": "sh_a", "kind": "shell", "title": "t", "command": "é".repeat(1_000) },
        ]);
        assert_eq!(told(&scene, "State", 2)?[1]["background"], left);
        has(json!([]));
        scene.event("experimental.job.updated", "ses_one");
        let over = &told(&scene, "State", 3)?[2];
        assert_eq!(*over, state("ses_one", &[], &[], &[]));
        Ok(())
    })
}

#[test]
fn tells_each_state_of_a_server_that_knows_no_background_jobs() -> Res<()> {
    let says = Says {
        has_jobs: false,
        ..AS_ASKED
    };
    let scene = Scene::new("no-jobs", says)?;
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        scene.now(&["ses_one"], &[], &[]);
        scene.event("permission.asked", "ses_one");
        let working = state("ses_one", &["ses_one"], &[], &[]);
        let asked = Instant::now();
        while told(&scene, "State", 1)?.len() < 2 && asked.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(told(&scene, "State", 1)?.last(), Some(&working));
        Ok(())
    })
}

#[test]
fn goes_over_to_a_session_that_starts_a_turn_unless_a_session_started_it() -> Res<()> {
    let scene = Scene::new("moves", AS_ASKED)?;
    scene.holds("ses_child", Some("ses_one"));
    scene.holds("ses_two", None);
    scene.holds("ses_short", None);
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        scene.now(&["ses_child", "ses_one"], &[], &[]);
        scene.event("permission.asked", "ses_one");
        let both = state("ses_one", &["ses_child", "ses_one"], &[], &[]);
        assert_eq!(told(&scene, "State", 2)?[1], both);
        scene.now(&["ses_two"], &[], &[]);
        scene.event("permission.asked", "ses_one");
        let moved = state("ses_two", &["ses_two"], &[], &[]);
        assert_eq!(told(&scene, "State", 3)?[2], moved);
        // It goes back only as the first starts a turn again, and stays while the second runs on.
        scene.now(&["ses_one", "ses_two"], &[], &[]);
        scene.event("permission.asked", "ses_one");
        let back = state("ses_one", &["ses_one", "ses_two"], &[], &[]);
        assert_eq!(told(&scene, "State", 4)?[3], back);
        scene.now(&["ses_one", "ses_two"], &["per_a"], &[]);
        scene.event("permission.asked", "ses_one");
        assert_eq!(told(&scene, "State", 5)?[4]["session_id"], "ses_one");
        // A turn that is over before the state is read, and one of a session a session started.
        scene.now(&[], &[], &[]);
        scene.event("session.execution.started", "ses_child");
        assert_eq!(
            told(&scene, "State", 6)?[5],
            state("ses_one", &[], &[], &[])
        );
        scene.event("session.execution.started", "ses_short");
        assert_eq!(
            told(&scene, "State", 7)?[6],
            state("ses_short", &[], &[], &[])
        );
        Ok(())
    })
}

#[test]
fn tells_the_latest_state_again_until_it_is_answered_and_after_a_restart_of_the_daemon() -> Res<()>
{
    let scene = Scene::new("restarts", AS_ASKED)?;
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        let waits = told(&scene, "wait once", 1)?;
        assert_eq!(waits, [json!({ "session_id": "ses_one" })]);
        fs::write(scene.dir.join("away"), "")?;
        scene.now(&["ses_one"], &[], &[]);
        scene.event("permission.asked", "ses_one");
        thread::sleep(Duration::from_millis(300));
        // Still untold when the next one is read.
        scene.now(&["ses_one"], &["per_a"], &[]);
        scene.event("permission.asked", "ses_one");
        thread::sleep(Duration::from_millis(300));
        fs::remove_file(scene.dir.join("away"))?;
        let asks = state("ses_one", &["ses_one"], &["per_a"], &[]);
        assert_eq!(
            told(&scene, "State", 2)?[1],
            asks,
            "the older is never told"
        );
        // It may have been told twice by now, once for each event.
        let before = told(&scene, "State", 2)?.len() + 1;
        fs::write(scene.dir.join("restarted"), "")?;
        let again = told(&scene, "State", before)?;
        assert!(again[1..].iter().all(|state| *state == asks));
        told(&scene, "wait once", 2)?;
        Ok(())
    })
}

#[test]
fn tells_of_a_session_that_goes_on_without_its_rules_and_once_it_has_them() -> Res<()> {
    let scene = Scene::new("lacks", AS_ASKED)?;
    let put = |id: &str, value: Value| {
        let held = scene.sessions.lock();
        held.unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_owned(), value);
    };
    put("ses_busy", json!({ "refused": 0 }));
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        scene.event("session.created", "ses_busy");
        let lacking = |state: &Value| state.get("lacking").cloned();
        assert_eq!(
            lacking(&told(&scene, "State", 2)?[1]),
            Some(json!(["ses_busy"]))
        );
        put("ses_busy", json!({}));
        assert_eq!(lacking(&told(&scene, "State", 3)?[2]), Some(json!([])));
        Ok(())
    })
}

/// Answers the wait that is held with `prompts`.
fn mail(scene: &Scene, prompts: &Value) -> Res<()> {
    fs::write(scene.dir.join("coming"), prompts.to_string())?;
    Ok(fs::rename(
        scene.dir.join("coming"),
        scene.dir.join("mail"),
    )?)
}

/// A state told with the messages opencode took: the session they went to is at work in it.
fn took(session: &str, messages: &[&str]) -> Value {
    json!({
        "session_id": session, "active": [session], "permissions": [], "forms": [],
        "background": [], "lacking": [], "messages": messages,
    })
}

#[test]
fn hands_mail_to_the_session_the_agent_is_on_and_tells_it_took_it_with_the_work_it_began() -> Res<()>
{
    let scene = Scene::new("mail", AS_ASKED)?;
    let prompt = |id: &str| json!({ "id": id, "text": "hello", "delivery": "steer" });
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        told(&scene, "wait once", 1)?;
        mail(&scene, &json!([prompt("msg_1"), prompt("msg_2")]))?;
        let states = told(&scene, "State", 2)?;
        assert_eq!(states[1], took("ses_one", &["msg_1", "msg_2"]));
        told(&scene, "wait once", 2)?;

        let two = json!({ "id": "ses_two", "parentID": null });
        let mut held = scene
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        held.insert("ses_two".to_owned(), two);
        drop(held);
        scene.now(&["ses_two"], &[], &[]);
        scene.event("permission.asked", "ses_one");
        let states = told(&scene, "State", 3)?;
        assert_eq!(states[2], state("ses_two", &["ses_two"], &[], &[]));
        mail(&scene, &json!([prompt("msg_3")]))?;
        let states = told(&scene, "State", 4)?;
        assert_eq!(states[3], took("ses_two", &["msg_3"]));
        let given =
            |session: &str, id| json!([format!("/api/session/{session}/prompt"), prompt(id)]);
        let all = json!([
            given("ses_one", "msg_1"),
            given("ses_one", "msg_2"),
            given("ses_two", "msg_3"),
        ]);
        assert_eq!(scene.sessions().get("prompts"), Some(&all));
        Ok(())
    })
}

#[test]
fn tells_the_work_of_a_turn_that_is_over_already_and_then_its_end() -> Res<()> {
    let scene = Scene::new("mail-short", AS_ASKED)?;
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        told(&scene, "wait once", 1)?;
        mail(&scene, &json!([{ "id": "msg_1", "text": "short" }]))?;
        let states = told(&scene, "State", 3)?;
        let over = state("ses_one", &[], &[], &[]);
        assert_eq!(states[1..], [took("ses_one", &["msg_1"]), over]);
        Ok(())
    })
}

#[test]
fn tells_what_opencode_took_until_the_daemon_is_back_to_hear_it() -> Res<()> {
    let scene = Scene::new("mail-away", AS_ASKED)?;
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        told(&scene, "wait once", 1)?;
        fs::write(scene.dir.join("away"), "")?;
        mail(&scene, &json!([{ "id": "msg_1", "text": "hello" }]))?;
        wait_for("the prompt", || scene.sessions().get("prompts").cloned())?;
        thread::sleep(Duration::from_millis(300));
        fs::remove_file(scene.dir.join("away"))?;
        let states = told(&scene, "State", 2)?;
        assert_eq!(states[1], took("ses_one", &["msg_1"]));
        // Said once: the next state is without it.
        scene.now(&[], &[], &[]);
        scene.event("permission.asked", "ses_one");
        let states = told(&scene, "State", 3)?;
        assert_eq!(states[2], state("ses_one", &[], &[], &[]));
        Ok(())
    })
}

/// Makes `ses_one` and a session it started run, and these the permission requests of each.
fn asks(scene: &Scene, of_one: &Value, of_child: &Value) {
    scene.now(&["ses_one", "ses_child"], &[], &[]);
    let mut held = scene
        .sessions
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let child = json!({ "parentID": "ses_one", "location": { "directory": "/elsewhere" } });
    held.insert("ses_child".to_owned(), child);
    held.insert("ses_one/permission".to_owned(), of_one.clone());
    held.insert("ses_child/permission".to_owned(), of_child.clone());
    drop(held);
    scene.event("permission.asked", "ses_one");
}

/// Waits until `there` gives something.
fn wait_for<T>(what: &str, there: impl Fn() -> Option<T>) -> Res<T> {
    let started = Instant::now();
    loop {
        if let Some(found) = there() {
            return Ok(found);
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(format!("{what} never came").into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn asks_for_each_permission_once_with_its_call_and_folder_and_gives_opencode_the_answer() -> Res<()>
{
    let scene = Scene::new("asks", AS_ASKED)?;
    let source = json!({ "type": "tool", "messageID": "msg_a", "id": "call_2" });
    let of_one = json!({ "id": "per_a", "sessionID": "ses_one", "source": source });
    let of_child = json!({ "id": "per_b", "sessionID": "ses_child" });
    let tool = |id, line| {
        let input = json!({ "command": line });
        json!({ "type": "tool", "id": id, "state": { "status": "running", "input": input } })
    };
    let words = json!({ "type": "text", "id": "call_2", "text": "a word" });
    let parts = [words, tool("call_1", "one"), tool("call_2", "two | three")];
    scene
        .sessions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(
            "ses_one/message/msg_a".to_owned(),
            json!({ "content": parts }),
        );
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        asks(&scene, &json!([of_one]), &json!([]));
        told(&scene, "PermissionRequest", 1)?;
        asks(&scene, &json!([of_one]), &json!([of_child]));
        let asked = told(&scene, "PermissionRequest", 2)?;
        let first = json!({
            "session_id": "ses_one", "cwd": std::env::current_dir()?, "permission": of_one,
            "call": { "input": { "command": "two | three" } },
        });
        let second = json!({
            "session_id": "ses_one", "cwd": "/elsewhere", "permission": of_child, "call": null,
        });
        assert_eq!(asked, [first, second]);

        let reply = json!({ "decision": "reject", "message": "not there" });
        fs::write(scene.dir.join("coming"), reply.to_string())?;
        fs::rename(scene.dir.join("coming"), scene.dir.join("per_b"))?;
        let path = "/api/session/ses_child/permission/per_b/reply";
        let given = wait_for("the reply", || scene.sessions().get(path).cloned())?;
        assert_eq!(given, reply);
        asks(&scene, &json!([of_one]), &json!([]));
        thread::sleep(Duration::from_millis(300));
        assert_eq!(told(&scene, "PermissionRequest", 2)?.len(), 2);
        assert_eq!(scene.wrote("per_a.gone"), None);
        Ok(())
    })
}

#[test]
fn lets_go_of_a_permission_request_once_opencode_has_its_answer() -> Res<()> {
    let scene = Scene::new("lets-go", AS_ASKED)?;
    let request = json!({ "id": "per_a", "sessionID": "ses_one" });
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        asks(&scene, &json!([request]), &json!([]));
        told(&scene, "PermissionRequest", 1)?;
        asks(&scene, &json!([]), &json!([]));
        wait_for("the end of the hook", || scene.wrote("per_a.gone"))?;
        let path = "/api/session/ses_one/permission/per_a/reply";
        assert_eq!(scene.sessions().get(path), None);
        Ok(())
    })
}

/// Makes `ses_one` run and wait on these forms.
fn asks_in_forms(scene: &Scene, forms: &Value) {
    scene.now(&["ses_one"], &[], &[]);
    let mut held = scene
        .sessions
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    held.insert("ses_one/form".to_owned(), forms.clone());
    drop(held);
    scene.event("form.created", "ses_one");
}

#[test]
fn asks_a_question_once_and_gives_its_form_the_answer_under_the_key_it_asks_for() -> Res<()> {
    let scene = Scene::new("forms", AS_ASKED)?;
    let form = |id: &str| {
        let fields = json!([{ "key": "q7", "type": "string", "custom": true }]);
        json!({ "id": id, "sessionID": "ses_one", "fields": fields })
    };
    let (answered, left) = (form("frm_a"), form("frm_b"));
    while_it_runs(&scene, reporting(&scene, "ses_one"), || {
        told(&scene, "State", 1)?;
        asks_in_forms(&scene, &json!([answered]));
        told(&scene, "PermissionRequest", 1)?;
        asks_in_forms(&scene, &json!([answered, left]));
        let asked = told(&scene, "PermissionRequest", 2)?;
        let said =
            |form: &Value| json!({ "session_id": "ses_one", "form": form, "takes": "answers" });
        assert_eq!(asked, [said(&answered), said(&left)]);

        fs::write(
            scene.dir.join("coming"),
            json!({ "answers": [{ "picks": [], "words": "my words" }] }).to_string(),
        )?;
        fs::rename(scene.dir.join("coming"), scene.dir.join("frm_a"))?;
        let path = |id: &str| format!("/api/session/ses_one/form/{id}/reply");
        let given = wait_for("the reply", || {
            scene.sessions().get(&path("frm_a")).cloned()
        })?;
        assert_eq!(given, json!({ "answer": { "q7": "my words" } }));

        asks_in_forms(&scene, &json!([]));
        wait_for("the end of the hook", || scene.wrote("frm_b.gone"))?;
        assert_eq!(scene.sessions().get(&path("frm_b")), None);
        Ok(())
    })
}
