//! An agent's session on a server elsewhere, which its launcher's command finds.
//!
//! The way there comes and goes, and may lead to another computer when it is back, a copy of the
//! right one even. So each time it is new two things are asked before anything goes there: what the
//! command says names the computer, and whether the session is there.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::process::{Command, ExitStatus};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::StartError;
use crate::api::{Api, ApiError, encoded};
use crate::children;
use crate::door;
use crate::events::{Followed, watch};
use crate::find::{LINE_MAX, Unfound, Word, find};
use crate::gate::Gate;
use crate::kin::Kin;
use crate::mail;
use crate::models::{Offered, offered};
use crate::plain::{is_plain, one_line};
use crate::plan::Model;
use crate::report::{Hook, Teller, opened};
use crate::server::{given, password};
use crate::state::{EVENTS, State, tell_each};
use crate::usage::UsageCache;
use crate::version::joins;

/// How long to wait before the server is looked for again: twice as long each time.
const AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(10)];

/// How often it is looked whether the server is there again, before the screen is started anew.
const LOOK: Duration = Duration::from_millis(200);

/// How long mail handed over is kept for a way that was lost meanwhile. The daemon takes it back
/// after ten minutes.
const HANDED: Duration = Duration::from_mins(8);

/// How often mail is offered to a server that is there and doesn't take it.
const REFUSED: u32 = 3;

/// How soon what the agent does is read again when the server couldn't say, at first and at most.
const READ_AGAIN: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(4)];

/// How long the events may be silent: the server sends something every 15 seconds.
const SILENCE: Duration = Duration::from_secs(20);

/// How often a session is made before the start is given up. Each may leave an empty one.
const MAKES: u32 = 5;

/// The longest folder there.
const FOLDER_MAX: usize = 4096;

/// How many models are named when the one asked for isn't among them.
const NAMED: usize = 20;

/// One start on a server elsewhere.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Join {
    /// opencode's program here, which shows the screen.
    pub program: String,
    /// The name of the launcher, for what a person is told.
    pub launcher: String,
    /// The launcher's command, which says where the server is and starts nothing.
    pub server: Vec<String>,
    /// Whether the launcher has another command, which opens the way there. A person runs it, never
    /// this.
    #[serde(default)]
    pub connects: bool,
    /// What named the computer the session is on, when that is known; no other is taken.
    #[serde(rename = "box", default)]
    pub on: Option<String>,
    /// The session to go on with; none, and one is made.
    #[serde(default)]
    pub session: Option<String>,
    /// The folder there that a new session is in.
    #[serde(default)]
    pub folder: Option<String>,
    /// The title a new session gets.
    pub title: String,
    /// The model a new session is on; none, and the settings there stand.
    #[serde(default)]
    pub model: Option<Model>,
    /// How hard that model thinks, by one of the names opencode has for it.
    #[serde(default)]
    pub effort: Option<String>,
    /// The hook client as a shell command, which gets the event appended.
    #[serde(default)]
    pub hook: Option<String>,
}

/// A title is a person's text, and the command may hold what is theirs: they show only their length.
impl fmt::Debug for Join {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Join")
            .field("program", &self.program)
            .field("launcher", &self.launcher)
            .field("server", &self.server.len())
            .field("connects", &self.connects)
            .field("on", &self.on)
            .field("session", &self.session)
            .field("folder", &self.folder)
            .field("title", &self.title.len())
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("hook", &self.hook)
            .finish()
    }
}

/// Why no session was opened on a server elsewhere.
#[derive(Debug)]
pub enum JoinError {
    /// The server can't be reached now, or isn't known to be the right one, for this reason.
    Away(String),
    /// The server isn't known, as the launcher's command failed, with these last words.
    Command(String),
    /// The session was deleted there.
    Gone(String),
    /// The version there isn't one this works with.
    Version(String),
    /// A new session was given no folder, or one that isn't a path from the root.
    Folder,
    /// The folder isn't there.
    NoFolder(String),
    /// The server took the folder `asked` for, and names another or none: before a session is made,
    /// or as the one `made` is in.
    OtherFolder {
        asked: String,
        named: Option<String>,
        made: bool,
    },
    /// The server doesn't offer the model; with those it does.
    NoModel { model: Model, offered: Vec<String> },
    /// The model doesn't take the effort; with those it does.
    NoEffort {
        model: Model,
        effort: String,
        offered: Vec<String>,
    },
    /// No session could be made, for this reason.
    NotMade(String),
    /// The door for the screen couldn't be opened, or no password made for it.
    Door(io::Error),
    /// opencode's program here couldn't be run.
    Program { program: String, source: io::Error },
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let named = |all: &[String]| match all {
            [] => "none".to_owned(),
            all if all.len() > NAMED => {
                let some = all.iter().take(NAMED).cloned().collect::<Vec<_>>();
                format!("{} and {} more", some.join(", "), all.len() - NAMED)
            }
            all => all.join(", "),
        };
        match self {
            Self::Away(why) | Self::Command(why) | Self::NotMade(why) => f.write_str(why),
            Self::Gone(id) => write!(f, "the session {id} was deleted there"),
            Self::Version(found) => write!(
                f,
                "opencode there is {found}; Bazhen opens sessions on opencode 2 from 2.5.1 on"
            ),
            Self::Folder => f.write_str("a new session needs a folder there, from / on"),
            Self::NoFolder(folder) => write!(f, "there is no folder {folder} there"),
            Self::OtherFolder { asked, named, made } => match (named, made) {
                (Some(named), false) => {
                    write!(
                        f,
                        "opencode there would work in {named}, not in {asked}. Start it in \
                         {named}, or have the connection there pass the folder on"
                    )
                }
                (None, false) => {
                    write!(
                        f,
                        "opencode there doesn't say that it would work in {asked}"
                    )
                }
                (Some(named), true) => {
                    write!(
                        f,
                        "the session made there is in {named}, not in {asked}, and stays there, \
                         empty. Start it in {named}, or have the connection there pass the folder on"
                    )
                }
                (None, true) => {
                    write!(
                        f,
                        "the session made there doesn't say that it is in {asked}, and stays \
                         there, empty"
                    )
                }
            },
            Self::NoModel { model, offered } => {
                write!(
                    f,
                    "there is no model {model} there; it has {}",
                    named(offered)
                )
            }
            Self::NoEffort {
                model,
                effort,
                offered,
            } => write!(
                f,
                "{model} takes no effort {effort} there; it takes {}",
                named(offered)
            ),
            Self::Door(source) => write!(f, "cannot open a way for opencode's screen: {source}"),
            Self::Program { program, source } => write!(f, "cannot run {program}: {source}"),
        }
    }
}

impl std::error::Error for JoinError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Door(source) | Self::Program { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// What a server elsewhere said, or why it said nothing, as one line.
impl From<ApiError> for JoinError {
    fn from(error: ApiError) -> Self {
        Self::Away(one_line(&error.to_string(), LINE_MAX))
    }
}

impl From<StartError> for JoinError {
    fn from(error: StartError) -> Self {
        Self::Away(one_line(&error.to_string(), LINE_MAX))
    }
}

/// A server that was just seen to be there.
pub(crate) struct There {
    pub(crate) at: SocketAddr,
    pub(crate) on: Option<String>,
    /// What the server says of itself.
    info: String,
}

/// A session that was just seen to be there.
struct Seen {
    there: There,
    /// As the server gives it.
    session: Value,
}

/// Runs `server` and looks at what is there: the computer named `on`, where that is known.
pub(crate) fn seek(
    server: &[String],
    on: Option<&str>,
    apart: bool,
    tell: &mut dyn FnMut(Word<'_>),
) -> Result<There, JoinError> {
    let found = find(server, apart, tell).map_err(|unfound| match unfound {
        Unfound::Said(words) => JoinError::Command(words),
        Unfound::Other(why) => JoinError::Away(why),
    })?;
    if on.is_some() && on != found.on.as_deref() {
        return Err(JoinError::Away(
            "its command leads to another box now".to_owned(),
        ));
    }
    let api = Api::open_at(found.at);
    let info = api.get("/api/info")?;
    let version = info.get("version").and_then(Value::as_str);
    if !version.is_some_and(joins) {
        let version =
            version.map_or_else(|| "of no version it names".to_owned(), |v| one_line(v, 40));
        return Err(JoinError::Version(version));
    }
    Ok(There {
        at: found.at,
        on: found.on,
        info: info.to_string(),
    })
}

/// As [`seek`], with the session `id` there. That it was deleted is believed only when it is seen
/// twice: another box may have come between what the command said and the look for the session.
fn seek_session(
    server: &[String],
    on: Option<&str>,
    id: &str,
    apart: bool,
    tell: &mut dyn FnMut(Word<'_>),
) -> Result<Seen, JoinError> {
    match seek_session_once(server, on, id, apart, tell) {
        Err(JoinError::Gone(_)) => seek_session_once(server, on, id, apart, tell),
        seen => seen,
    }
}

fn seek_session_once(
    server: &[String],
    on: Option<&str>,
    id: &str,
    apart: bool,
    tell: &mut dyn FnMut(Word<'_>),
) -> Result<Seen, JoinError> {
    let there = seek(server, on, apart, tell)?;
    let session = session_of(&Api::open_at(there.at), id, on.is_some())?;
    Ok(Seen { there, session })
}

/// The session `id` there. One that isn't was deleted, if the box `is_known` to be the right one.
fn session_of(api: &Api, id: &str, is_known: bool) -> Result<Value, JoinError> {
    match api.get(&format!("/api/session/{id}")) {
        Ok(mut said) => {
            let session = said.get_mut("data").map_or(Value::Null, Value::take);
            if session.get("id").and_then(Value::as_str) == Some(id) {
                Ok(session)
            } else {
                Err(JoinError::Away("it did not give the session".to_owned()))
            }
        }
        Err(ApiError::Status { status: 404, .. }) if is_known => {
            Err(JoinError::Gone(id.to_owned()))
        }
        Err(ApiError::Status { status: 404, .. }) => Err(JoinError::Away(format!(
            "there is no session {id} there: it was deleted, or this is another box"
        ))),
        Err(error) => Err(error.into()),
    }
}

/// Refuses a folder that isn't there: opencode makes a session in any, and says nothing. Refuses one
/// that the server names another for, too: what leads there may drop the folder a request names, and
/// opencode then takes the one it was started in.
pub(crate) fn check_folder(api: &Api, folder: &str) -> Result<(), JoinError> {
    if !is_folder(folder) {
        return Err(JoinError::Folder);
    }
    match api.get(&format!(
        "/api/location?location[directory]={}",
        encoded(folder)
    )) {
        Ok(said) => check_named(folder, said.get("directory"), false),
        Err(ApiError::Status { status: 404, .. }) => Err(JoinError::NoFolder(folder.to_owned())),
        // As it does for a file. Another try wouldn't change that.
        Err(ApiError::Status { status, .. }) => Err(JoinError::NotMade(format!(
            "opencode can't work in {folder} there: it answered {status}"
        ))),
        Err(error) => Err(error.into()),
    }
}

/// Refuses what the server `named` where the folder `asked` for was meant: of a session it `made`, or
/// of one it would make.
fn check_named(asked: &str, named: Option<&Value>, made: bool) -> Result<(), JoinError> {
    let named = named.and_then(Value::as_str);
    if named.is_some_and(|named| is_same_folder(asked, named)) {
        return Ok(());
    }
    Err(JoinError::OtherFolder {
        asked: asked.to_owned(),
        named: named.map(|named| one_line(named, LINE_MAX)),
        made,
    })
}

/// Whether two whole paths are one: opencode gives a path back without what changes nothing in it,
/// such as a slash at its end. It follows no link.
pub(crate) fn is_same_folder(one: &str, other: &str) -> bool {
    let parts = |path: &str| {
        let mut parts: Vec<String> = Vec::new();
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => drop(parts.pop()),
                part => parts.push(part.to_owned()),
            }
        }
        parts
    };
    other.starts_with('/') && parts(one) == parts(other)
}

/// Whether `folder` is a whole path, which can stand among a command's words and in a line.
pub(crate) fn is_folder(folder: &str) -> bool {
    folder.starts_with('/') && is_plain(folder, FOLDER_MAX)
}

/// The models the server offers in `folder`, by names that can be shown and typed.
pub(crate) fn plain_models(api: &Api, folder: &str) -> Result<Vec<Offered>, JoinError> {
    let mut models = offered(api, Some(folder))?;
    models.retain(|model| is_plain(&model.name, LINE_MAX));
    for model in &mut models {
        model.efforts.retain(|effort| is_plain(effort, LINE_MAX));
    }
    Ok(models)
}

fn check_model(plan: &Join, api: &Api, folder: &str) -> Result<(), JoinError> {
    let Some(model) = &plan.model else {
        return Ok(());
    };
    let all = plain_models(api, folder)?;
    let name = model.to_string();
    let Some(found) = all.iter().find(|one| one.name == name) else {
        return Err(JoinError::NoModel {
            model: model.clone(),
            offered: all.into_iter().map(|one| one.name).collect(),
        });
    };
    match &plan.effort {
        Some(effort) if !found.efforts.contains(effort) => Err(JoinError::NoEffort {
            model: model.clone(),
            effort: effort.clone(),
            offered: found.efforts.clone(),
        }),
        _ => Ok(()),
    }
}

/// What the daemon is told of the agent, where there is a hook for it.
#[derive(Clone, Default)]
struct Report(Option<(Arc<Teller>, Sender<()>)>);

impl Report {
    /// Of the agent in `state`, from now until this program ends.
    fn begin(hook: Option<&str>, state: State) -> Self {
        let Some(hook) = hook.map(Hook::new) else {
            return Self(None);
        };
        // Nothing here passes a request on to the daemon, or an answer back: they are given on the
        // screen alone.
        let (asks, _) = channel();
        let (tell, changes) = channel();
        opened(hook.clone(), &state.session);
        let teller = Arc::new(Teller::new(hook, state, asks));
        tell_each(Arc::clone(&teller), changes);
        Self(Some((teller, tell)))
    }

    /// Has what `read` gives be told of the agent.
    fn read(
        &self,
        read: impl FnOnce(Option<&mut UsageCache>) -> Result<State, ApiError>,
    ) -> Result<(), ApiError> {
        let Some((teller, changed)) = &self.0 else {
            return read(None).map(drop);
        };
        if teller.put_read(|cache| read(Some(cache)))? {
            let _ = changed.send(());
        }
        Ok(())
    }

    fn away(&self, session: &str, on: Option<&str>, why: &str) {
        let _ = self.read(|cache| {
            if let Some(cache) = cache {
                *cache = UsageCache::default();
            }
            Ok(State::away(session, on, why))
        });
        if let Some((teller, _)) = &self.0 {
            teller.let_go();
        }
    }

    /// Takes the agent's mail from the daemon and gives it to opencode, behind `gate`, for as long
    /// as this program runs.
    fn take_mail(&self, gate: &Arc<Gate>) {
        let Some((teller, _)) = self.0.clone() else {
            return;
        };
        let gate = Arc::clone(gate);
        thread::spawn(move || {
            let api = Api::behind(gate);
            let session = teller.latest().session;
            let mut kin = Kin::new(&session);
            teller.hold_while_there(&mut |handed| {
                let took = hand_over(&api, &session, handed);
                // opencode counts a session at work before it answers its prompt.
                while teller.latest().there.is_some()
                    && teller
                        .put_read(|cache| {
                            let latest = teller.latest();
                            let state = State::of(&api, &session, kin.active(&api)?, Some(cache))?;
                            Ok(state.seen(latest.on, latest.there))
                        })
                        .is_err()
                {
                    thread::sleep(AGAIN[0]);
                }
                took
            });
        });
    }
}

/// Gives opencode what the daemon `handed` over for `session`, again where the way was lost over it:
/// opencode keeps one prompt of an id. Answers the ids of what it has. What it refuses is left to the
/// daemon.
fn hand_over(api: &Api, session: &str, handed: &[u8]) -> Vec<String> {
    let all = bazhen_json::from_slice(handed).ok();
    let all = all.as_ref().and_then(Value::as_array).map_or(0, Vec::len);
    let began = Instant::now();
    let mut refused = 0;
    loop {
        let took = mail::hand(api, session, handed);
        if api.get(&format!("/api/session/{session}")).is_ok() {
            refused += 1;
        }
        if took.len() >= all || refused >= REFUSED || began.elapsed() >= HANDED {
            return took;
        }
        thread::sleep(AGAIN[0]);
    }
}

/// The waits between two looks for the server.
struct Pauses(Duration);

impl Pauses {
    fn new() -> Self {
        Self(AGAIN[0])
    }

    fn next(&mut self) -> Duration {
        let now = self.0;
        self.0 = AGAIN[1].min(now * 2);
        now
    }
}

/// The agent's session, once it was seen on the right server.
struct Opened {
    at: SocketAddr,
    on: Option<String>,
    session: String,
    folder: Option<String>,
    info: String,
}

/// Opens the agent's session on the server its launcher's command finds, and shows it until its
/// screen ends, whose end this gives back. It waits for a server that is away, before the screen is
/// there and after. `tell` is given lines for the person until the screen comes.
///
/// # Errors
///
/// [`JoinError`] when the screen was never shown; never [`JoinError::Away`] or
/// [`JoinError::Command`].
pub fn join(plan: &Join, tell: &mut dyn FnMut(&str)) -> Result<ExitStatus, JoinError> {
    let word = password().map_err(JoinError::Door)?;
    let hook = plan.hook.as_deref();
    let known = plan.session.as_deref();
    let report = known.map_or_else(Report::default, |id| {
        Report::begin(hook, State::away(id, plan.on.as_deref(), "connecting"))
    });
    let opened = first(plan, &report, tell)?;
    let report = if known.is_some() {
        report
    } else {
        Report::begin(hook, State::idle(&opened.session))
    };
    let gate = Arc::new(Gate::default());
    let turn = gate.open(opened.at, Some(opened.info.clone()));
    let folder = opened.folder.as_deref();
    let address =
        door::open(Arc::clone(&gate), &opened.session, folder, &word).map_err(JoinError::Door)?;
    let mut screen = given(Command::new(&plan.program), &word);
    screen.args(["--server", &address, "--session", &opened.session]);
    let (server, session, door) = (
        plan.server.clone(),
        opened.session.clone(),
        Arc::clone(&gate),
    );
    report.take_mail(&gate);
    let keeping = thread::spawn(move || keep(&server, &gate, turn, &opened, &report));
    let mut at = Some(turn);
    loop {
        let started = children::start(&mut screen);
        let ended = started
            .and_then(|mut screen| screen.wait())
            .map_err(|source| JoinError::Program {
                program: plan.program.clone(),
                source,
            })?;
        // Only a screen that never came for want of its server is started again.
        if ended.success() || door.is_shown() || door.turn() == at {
            return Ok(ended);
        }
        tell(&format!(
            "{}: the connection ended before opencode's screen was there. It starts once there is \
             one again.",
            plan.launcher
        ));
        at = loop {
            let found = door.turn();
            if found.is_some() {
                break found;
            }
            if keeping.is_finished() {
                return Err(JoinError::Gone(session));
            }
            thread::sleep(LOOK);
        };
    }
}

/// Looks for the server until the session is open there.
fn first(plan: &Join, report: &Report, tell: &mut dyn FnMut(&str)) -> Result<Opened, JoinError> {
    let mut pauses = Pauses::new();
    let mut makes = 0;
    let mut says_how = plan.connects;
    tell(&format!("Connecting to {}…", plan.launcher));
    loop {
        let why = match once(plan, &mut makes, tell) {
            Err(JoinError::Away(why) | JoinError::Command(why)) => why,
            ended => return ended,
        };
        if makes >= MAKES {
            return Err(JoinError::NotMade(format!(
                "no session could be made there: {why}"
            )));
        }
        if let Some(session) = &plan.session {
            report.away(session, plan.on.as_deref(), &why);
        }
        let pause = pauses.next();
        tell(&format!(
            "{}: {why}\nTrying again in {} s.",
            plan.launcher,
            pause.as_secs()
        ));
        if std::mem::take(&mut says_how) {
            tell(&format!(
                "If it isn't connected, a person connects it: in this agent's Details, or with \
                 bazhen agents connect {}",
                plan.launcher
            ));
        }
        thread::sleep(pause);
    }
}

/// One try to open the session.
fn once(plan: &Join, makes: &mut u32, tell: &mut dyn FnMut(&str)) -> Result<Opened, JoinError> {
    let mut said = |word: Word<'_>| match word {
        Word::Said(line) => tell(line),
        Word::Late => tell(&format!("{}'s command is still running…", plan.launcher)),
    };
    let on = plan.on.as_deref();
    let (session, on) = if let Some(session) = &plan.session {
        (session.clone(), plan.on.clone())
    } else {
        let there = seek(&plan.server, on, false, &mut said)?;
        let session = make(plan, &Api::open_at(there.at), makes)?;
        (session, there.on)
    };
    // The way may have changed since it was made, which then is on another server.
    let seen = match seek_session(&plan.server, on.as_deref(), &session, false, &mut said) {
        Err(JoinError::Gone(_)) if plan.session.is_none() => {
            return Err(JoinError::Away(
                "the session made there is not there any more".to_owned(),
            ));
        }
        seen => seen?,
    };
    let folder = seen.session.pointer("/location/directory");
    if let (None, Some(asked)) = (&plan.session, &plan.folder) {
        check_named(asked, folder, true)?;
    }
    Ok(Opened {
        at: seen.there.at,
        on: seen.there.on,
        session,
        folder: folder_of(&seen.session),
        info: seen.there.info,
    })
}

/// The folder that `session` is in, as its server gives both.
fn folder_of(session: &Value) -> Option<String> {
    let folder = session.pointer("/location/directory")?.as_str()?;
    is_folder(folder).then(|| folder.to_owned())
}

/// Makes the plan's session under an id no try before had, so one left on another server is never
/// taken for it.
fn make(plan: &Join, api: &Api, makes: &mut u32) -> Result<String, JoinError> {
    let folder = plan.folder.as_deref().ok_or(JoinError::Folder)?;
    check_folder(api, folder)?;
    check_model(plan, api, folder)?;
    let random = password().map_err(JoinError::Door)?;
    let id: String = "ses_".chars().chain(random.chars().take(26)).collect();
    let mut session = json!({
        "id": id,
        "title": plan.title,
        "location": { "directory": folder },
    });
    if let (Some(model), Some(fields)) = (&plan.model, session.as_object_mut()) {
        let mut on = json!({ "providerID": model.provider, "id": model.id });
        if let (Some(effort), Some(on)) = (&plan.effort, on.as_object_mut()) {
            on.insert("variant".to_owned(), json!(effort));
        }
        fields.insert("model".to_owned(), on);
    }
    *makes += 1;
    api.post("/api/session", &session)?;
    Ok(id)
}

/// Whether `error` says that the way to the server is lost, or that `session` isn't there. Any other
/// answer is one of a server that is there.
fn is_lost(error: &ApiError, session: &str) -> bool {
    match error {
        ApiError::Io(_) => true,
        ApiError::Status { status, path, .. } => {
            *status == 404 && *path == format!("/api/session/{session}")
        }
        ApiError::Failed(_) => false,
    }
}

/// Follows the agent's session for as long as this program runs, and looks for the server again
/// each time the way to it is lost. Ends only when the session was deleted.
fn keep(server: &[String], gate: &Arc<Gate>, turn: u64, opened: &Opened, report: &Report) {
    let (mut turn, mut on) = (turn, opened.on.clone());
    let mut there = (opened.at, opened.folder.clone());
    let session = opened.session.as_str();
    let api = Api::behind(Arc::clone(gate));
    // One that is deleted ends with no other event.
    let mut events = Followed::new(&format!("{EVENTS}&types=session.deleted"));
    let mut kin = Kin::new(session);
    let mut pauses = Pauses::new();
    loop {
        let began = Instant::now();
        let mut soon = READ_AGAIN[0];
        let ended = watch(&api, &events.path(), Some(SILENCE), &mut |_| {
            let read = |cache: Option<&mut UsageCache>| {
                let state = State::of(&api, session, kin.active(&api)?, cache)?;
                Ok(state.seen(on.clone(), Some(there.clone())))
            };
            match report.read(read) {
                Ok(()) => {
                    soon = READ_AGAIN[0];
                    Ok(None)
                }
                Err(error) if is_lost(&error, session) => Err(error),
                // What the agent does isn't known now, so nothing is told of it.
                Err(_) => {
                    let wait = soon;
                    soon = READ_AGAIN[1].min(soon * 2);
                    Ok(Some(wait))
                }
            }
        });
        if events.drops_jobs(&ended) {
            continue;
        }
        if began.elapsed() >= AGAIN[1] {
            pauses = Pauses::new();
        }
        if ended.is_err_and(|error| !is_lost(&error, session)) {
            // It is there and gives no events now.
            thread::sleep(pauses.next());
            continue;
        }
        // The server is asked who it is before anything goes there again.
        gate.lost(turn);
        report.away(session, on.as_deref(), "the connection ended");
        let seen = loop {
            thread::sleep(pauses.next());
            let mut late = |word: Word<'_>| {
                if matches!(word, Word::Late) {
                    report.away(session, on.as_deref(), "its command is still running");
                }
            };
            match seek_session(server, on.as_deref(), session, true, &mut late) {
                Ok(seen) => break seen,
                Err(error) => {
                    report.away(session, on.as_deref(), &error.to_string());
                    if matches!(error, JoinError::Gone(_)) {
                        return;
                    }
                }
            }
        };
        there = (seen.there.at, folder_of(&seen.session));
        on = seen.there.on;
        turn = gate.open(seen.there.at, Some(seen.there.info));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_twice_as_long_each_time_up_to_ten_seconds() {
        let mut pauses = Pauses::new();
        let waits: Vec<u64> = (0..7).map(|_| pauses.next().as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 10, 10, 10]);
    }

    #[test]
    fn names_the_models_there_are_but_not_hundreds() {
        let refused = |count: usize| {
            JoinError::NoModel {
                model: Model::parse("a/b").unwrap(),
                offered: (0..count).map(|n| format!("m/{n}")).collect(),
            }
            .to_string()
        };
        assert_eq!(refused(2), "there is no model a/b there; it has m/0, m/1");
        assert!(refused(25).ends_with("m/19 and 5 more"), "{}", refused(25));
    }

    #[test]
    fn takes_a_folder_for_the_one_asked_however_its_path_is_written_and_no_other() {
        for same in [
            "/work/app",
            "/work/app/",
            "//work//app",
            "/work/./app",
            "/work/x/../app",
        ] {
            assert!(is_same_folder(same, "/work/app"), "{same}");
        }
        for other in ["/work", "/work/app/in", "/work/App", "work/app", "/", ""] {
            assert!(!is_same_folder("/work/app", other), "{other}");
        }
    }

    #[test]
    fn takes_only_a_whole_path_for_a_folder() {
        assert!(is_folder("/workspace/an app"));
        for refused in ["app", "~/app", "--help", "", "/a\u{1b}[2J"] {
            assert!(!is_folder(refused), "{refused:?}");
        }
    }
}
