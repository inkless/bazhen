//! Starting a Codex agent's TUI: the thread Bazhen starts or resumes for it on the app-server,
//! then `codex resume` on that thread as another client of the same server (foundation-design
//! §5.8). And handing it mail, through `codex queue`.

use super::mail::{
    Turns, Unreadable, message_text, queue_args, read_queue, read_queued_first, read_turns,
};
use super::policy::{self, Admission};
use super::session::{Home, LIST_PAGE};
use super::signals::result_model;
use super::threads::{
    LoadedPage, Setting, compact_config, read_loaded, read_past_threads, thread_config,
    toml_string, tools_config,
};
use super::wire::{field, string};
use crate::ModelInUse;
use crate::js::Js;
use crate::skills::Refusal;
use crate::{
    ChannelError, ChannelErrorKind, ChannelPort, Handed, Install, LaunchError, LaunchRequest,
    LaunchSpec, Outgoing, PAST_SESSIONS_MAX, PastSession, PushPort, Pushed, SKILLS_OF, SessionRef,
    SkillFolders, StillWaits,
};
use bazhen_protocol::agents::{ExternalRefKind, PermissionMode, StartPhase};
use bazhen_protocol::ids::AgentId;
use serde_json::{Map, Value, json};
use std::time::Duration;

/// How long one `codex queue` may run.
const QUEUE_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a start that installs the server first may take: it reads and writes up to 2 GB, which
/// a disk at 3.4 MB/s does in this.
const INSTALL_WITHIN: Duration = Duration::from_secs(600);

/// How long a launcher's first start may take. Shorter than an install of Codex's own, as it can't
/// be stopped, and one that waits for a sign-in never ends: nobody sees it ask. An install it cuts
/// off is made again from the start by the next one, or by the command run in a terminal.
const LAUNCHER_WITHIN: Duration = Duration::from_mins(3);

/// The socket Codex's app-server listens on for the Codex home `codex_home`.
pub(super) fn control_socket(codex_home: &str) -> String {
    format!("{codex_home}/app-server-control/app-server-control.sock")
}

/// What starting Codex's app-server first installs in `home`: a copy of the CLI's whole package,
/// which it links here last. A launcher's home may not be known yet, and its command may do more
/// than that, such as wait for a sign-in.
pub(super) fn server_install(home: &Home) -> Install {
    let done = home
        .path()
        .map(|home| format!("{home}/packages/app-server-daemon/current"));
    match home.launcher() {
        None => Install {
            done,
            within: INSTALL_WITHIN,
            phase: StartPhase::Installing,
            doing: "installing Codex's server into its home".to_owned(),
        },
        Some(name) => Install {
            done,
            within: LAUNCHER_WITHIN,
            phase: StartPhase::Launching,
            doing: format!("starting Codex through {name}"),
        },
    }
}

/// Where Codex's app-server listens for the Codex home `codex_home`, as `--remote` takes it.
pub(super) fn app_server_address(codex_home: &str) -> String {
    format!("unix://{}", control_socket(codex_home))
}

/// What a resume of `thread` asks for, with the config the agent was started with: the server
/// keeps a thread's config from the client that loaded it.
pub(super) fn resume_params(
    starts: &Starts,
    thread: &str,
    request: &LaunchRequest,
    admission: &Admission,
) -> Value {
    let mut params = Map::new();
    params.insert("threadId".to_owned(), json!(thread));
    params.insert("excludeTurns".to_owned(), json!(true));
    config_field(&config(starts, request, admission), &mut params);
    folders_field(request, &mut params);
    Value::Object(params)
}

/// What Codex's policy means for the socket a thread in `cwd` is given; nothing to read where it is
/// given none. Then whether its config is known to set no `tui.theme`.
pub(super) async fn admission(
    socket: Option<&str>,
    cwd: &str,
    channel: &dyn ChannelPort,
) -> (Admission, bool) {
    match socket {
        Some(_) => policy::read(channel, Some(cwd)).await,
        None => (Admission::OPEN, false),
    }
}

/// The first item of every agent's thread. A thread with no history can't be resumed, and a
/// developer message makes one without a model call.
fn binding(instructions: Option<&str>, served: bool) -> Value {
    let mut text = OPENING.to_owned();
    if let Some(instructions) = instructions {
        // Said of the commands the instructions name, so a thread given none isn't told it.
        if served {
            text.push_str(SERVED);
        }
        text.push_str("\n\n");
        text.push_str(instructions);
    }
    developer(&text)
}

/// What every agent's thread is told first.
const OPENING: &str = "This thread belongs to an agent that Bazhen runs.";

/// What an agent is told before its text, on a thread its launch gives the agent's verbs as tools.
pub(super) fn opening() -> String {
    format!("{OPENING}{SERVED}")
}

/// What an agent whose launch gives its thread the agent's verbs as tools is told of them: the
/// sandbox may refuse the command the daemon's socket, and the tools reach it. A thread its TUI
/// started since has none, so it is said as a condition.
const SERVED: &str = " If this thread has the tools of the bazhen MCP server, they are its \
    bazhen commands: call the tool for one rather than run the command, which this thread's \
    sandbox may keep from the daemon.";

fn developer(text: &str) -> Value {
    json!({
        "type": "message",
        "role": "developer",
        "content": [{ "type": "input_text", "text": text }],
    })
}

/// What a resumed thread is given when its agent's instructions changed since its last start. The
/// thread keeps the earlier ones, so these say that they replace them, or that none do.
fn superseding(instructions: Option<&str>) -> Value {
    let mut text = "Your instructions have changed. ".to_owned();
    if let Some(instructions) = instructions {
        text.push_str("These replace the ones this thread was given earlier:\n\n");
        text.push_str(instructions);
    } else {
        text.push_str(
            "The ones this thread was given earlier no longer apply, and none replace them.",
        );
    }
    developer(&text)
}

/// What one start of an agent gives the threads it loads: this daemon's socket, when there is
/// one, with what keeps it through the user's `include_only`, the agent's verbs as tools, when a
/// `bazhen` is built to serve them, and the compaction window it asks for.
fn config(
    starts: &Starts,
    request: &LaunchRequest,
    admission: &Admission,
) -> Vec<(&'static str, Setting)> {
    let socket = starts.socket.as_deref();
    let mut config = socket.map_or_else(Vec::new, thread_config);
    if socket.is_some() {
        config.extend(admission.config());
    }
    if let Some((socket, cli, agent)) = starts.server(request) {
        config.extend(tools_config(socket, cli, agent, request.permission_mode));
    }
    config.extend(compact_config(request.compact_window_tokens));
    config.extend(launch_config(request));
    config
}

/// The model, effort and permissions the launch named, as Codex's own settings; nothing for those it left
/// to the user's.
fn launch_config(request: &LaunchRequest) -> Vec<(&'static str, Setting)> {
    let model = request
        .model
        .as_ref()
        .map(|model| ("model", Setting::Text(model.as_str().to_owned())));
    let effort = request.effort.as_ref().map(|effort| {
        let effort = Setting::Text(effort.as_str().to_owned());
        ("model_reasoning_effort", effort)
    });
    let mode = request.permission_mode.and_then(codex_mode).into_iter();
    let mode = mode.flat_map(|(approval, sandbox)| {
        [
            ("approval_policy", Setting::Text(approval.to_owned())),
            ("sandbox_mode", Setting::Text(sandbox.to_owned())),
        ]
    });
    model.into_iter().chain(effort).chain(mode).collect()
}

/// What a Codex takes for the settings a permission mode sets, as its `--help` lists them.
#[derive(Debug, Clone, Copy)]
pub struct CodexTakes {
    /// The Codex it lists, as package.json pins it.
    pub codex: &'static str,
    /// The values `approval_policy` takes.
    pub approval_policies: &'static [&'static str],
    /// The values `sandbox_mode` takes.
    pub sandbox_modes: &'static [&'static str],
}

/// What the pinned Codex takes. The harness's tests hold each mode to it, and the api tests hold
/// it to that Codex's own `--help`, so a pin bump that drops a value fails a check, not a launch.
pub const CODEX_TAKES: CodexTakes = CodexTakes {
    codex: "0.180.0",
    approval_policies: &["on-request", "never"],
    sandbox_modes: &["read-only", "workspace-write", "danger-full-access"],
};

/// Codex's approval policy and sandbox for `mode`; none for a mode that doesn't fit Codex, which
/// [`LaunchRequest::fitting`] refuses first. `ask` reads freely and asks before anything else;
/// `auto` edits in the folder and asks before going past it; `readOnly` reads and never asks.
pub(super) fn codex_mode(mode: PermissionMode) -> Option<(&'static str, &'static str)> {
    match mode {
        PermissionMode::Ask => Some(("on-request", "read-only")),
        PermissionMode::Auto => Some(("on-request", "workspace-write")),
        PermissionMode::ReadOnly => Some(("never", "read-only")),
        PermissionMode::AcceptEdits | PermissionMode::Plan => None,
    }
}

/// `config` as a thread request's field.
fn config_field(config: &[(&'static str, Setting)], params: &mut Map<String, Value>) {
    if config.is_empty() {
        return;
    }
    let config = config
        .iter()
        .map(|(key, value)| {
            let value = match value {
                Setting::Text(text) => json!(text),
                Setting::Number(n) => json!(n),
                Setting::Flag(on) => json!(on),
                Setting::List(items) => json!(items),
                Setting::Approved(tools) => tools
                    .iter()
                    .map(|&tool| (tool.to_owned(), json!({ "approval_mode": "approve" })))
                    .collect::<Map<_, _>>()
                    .into(),
            };
            ((*key).to_owned(), value)
        })
        .collect();
    params.insert("config".to_owned(), Value::Object(config));
}

/// The folders `request`'s agent works in, as a thread request's field, where it is given one beyond
/// its own. The thread's sandbox writes in them and in those the user's config lists, and the thread
/// keeps them when it is loaded again. Not a setting in `config`: a list there replaces the user's,
/// and a TUI on a server exits when given one.
fn folders_field(request: &LaunchRequest, params: &mut Map<String, Value>) {
    if let Some(folder) = &request.folder {
        let folders = json!([request.cwd, folder]);
        params.insert("runtimeWorkspaceRoots".to_owned(), folders);
    }
}

/// The flags the TUI sends with each new thread. Effort stays on `-c` despite the warning:
/// only `exec` takes `--effort`, and without the override `/new` uses the server's default.
fn config_flags(config: &[(&'static str, Setting)]) -> impl Iterator<Item = String> {
    config.iter().flat_map(|(key, value)| {
        let value = match value {
            Setting::Text(model) if *key == "model" => {
                return ["--model".to_owned(), model.clone()];
            }
            Setting::Text(text) => toml_string(text),
            Setting::Number(n) => n.to_string(),
            Setting::Flag(on) => on.to_string(),
            Setting::List(items) => format!(
                "[{}]",
                items
                    .iter()
                    .map(|item| toml_string(item))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Setting::Approved(tools) => format!(
                "{{{}}}",
                tools
                    .iter()
                    .map(|tool| format!("{tool} = {{ approval_mode = \"approve\" }}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        ["-c".to_owned(), format!("{key}={value}")]
    })
}

/// The thread request's field that names folders of skills, which the thread keeps. Codex takes it on
/// `thread/start` alone.
const SKILLS_FIELD: &str = "selectedCapabilityRoots";

/// Why the person's skills weren't given, as `bazhen skills` says it.
const NO_SUCH_FIELD: &str = "this version of it doesn't take them";

/// Starts the thread `params` ask for with the person's `skills`, where there are some; and without
/// them where the server says that it can't take the field. It reads a request before it does anything,
/// so no thread was started then. After any other failure one may have been, and nothing asks again.
async fn start(
    params: Map<String, Value>,
    skills: Option<&SkillFolders>,
    refusal: &Refusal,
    channel: &dyn ChannelPort,
) -> Result<Value, ChannelError> {
    let Some(skills) = skills else {
        return channel.request("thread/start", params.into()).await;
    };
    let mut with = params.clone();
    let place = json!({ "type": "environment", "environmentId": "local", "path": skills.plugin });
    let root = json!([{ "id": SKILLS_OF, "location": place }]);
    with.insert(SKILLS_FIELD.to_owned(), root);
    match channel.request("thread/start", with.into()).await {
        Err(err) if untaken(&err) => {
            let started = channel.request("thread/start", params.into()).await?;
            // Only now is it known that the field was why.
            refusal.is(Some(NO_SUCH_FIELD));
            Ok(started)
        }
        answer => {
            if answer.is_ok() {
                refusal.is(None);
            }
            answer
        }
    }
}

/// Whether `error` says that a request with [`SKILLS_FIELD`] couldn't be read: it names the field, or
/// it is what Codex says of a request that isn't of the form it knows, which names no field.
fn untaken(error: &ChannelError) -> bool {
    error.kind == ChannelErrorKind::Refused
        && (error.message.contains(SKILLS_FIELD) || error.message.starts_with("Invalid request: "))
}

/// The thread a `thread/start` or `thread/resume` result is about.
fn thread_of(result: &Value) -> Result<String, LaunchError> {
    let result = Js::parse(result.to_string().as_bytes());
    result
        .as_ref()
        .and_then(|r| string(field(r, "thread")?, "id"))
        .map(str::to_owned)
        .ok_or_else(|| {
            LaunchError::Unavailable("Codex's app-server answered with no thread".to_owned())
        })
}

/// The model a `thread/start`, `thread/fork` or `thread/resume` result says its thread is on.
fn model_of(result: &Value) -> Option<ModelInUse> {
    result_model(&Js::parse(result.to_string().as_bytes())?)
}

/// What Codex is started with on every launch: the app-server it joins, and this daemon's socket.
#[derive(Clone)]
pub(super) struct Starts {
    /// The home of the app-server its TUIs and its mail reach.
    pub(super) home: Home,
    pub(super) socket: Option<String>,
    /// The `bazhen` its threads run as their tool server; none, and they are given none.
    pub(super) cli: Option<String>,
}

/// How long each request that lets go of a thread, or ends what runs there, may take: an agent's
/// move or close waits for it.
const LET_GO_WITHIN: Duration = Duration::from_secs(3);

/// What a request says of a thread the app-server hasn't loaded, where nothing runs.
const NOT_FOUND: &str = "thread not found";

/// What a resume says of a thread the app-server is still unloading.
const CLOSING: &str = "Codex is still closing its conversation; try again shortly";

/// Has the server stop telling the daemon of `thread`, which it unloads once nobody is told of it:
/// the status it answers, such as `unsubscribed`.
pub(super) async fn unsubscribe(
    thread: &str,
    channel: &dyn ChannelPort,
) -> Result<String, ChannelError> {
    let params = json!({ "threadId": thread });
    let answer = channel
        .request_within("thread/unsubscribe", params, LET_GO_WITHIN)
        .await?;
    let status = answer.get("status").and_then(Value::as_str);
    Ok(status.unwrap_or("no status").to_owned())
}

/// Ends the turn of `thread`, whichever it is, and then its commands, which outlive their turn. An
/// empty turn id names the running turn, and is no error where none runs.
pub(super) async fn stop(thread: &str, channel: &dyn ChannelPort) -> Result<(), ChannelError> {
    let turn = json!({ "threadId": thread, "turnId": "" });
    let interrupted = channel
        .request_within("turn/interrupt", turn, LET_GO_WITHIN)
        .await;
    let commands = json!({ "threadId": thread });
    let cleaned = channel
        .request_within("thread/backgroundTerminals/clean", commands, LET_GO_WITHIN)
        .await;
    for asked in [interrupted, cleaned] {
        if let Err(err) = asked
            && !err.message.contains(NOT_FOUND)
        {
            return Err(err);
        }
    }
    Ok(())
}

/// Whether Codex `version` knows `deferImages`, which one before 0.178.0 ignores.
fn leaves_images_out(version: &str) -> bool {
    let (release, early) = version
        .split_once('-')
        .map_or((version, false), |(release, _)| (release, true));
    let numbers: Result<Vec<u32>, _> = release.split('.').map(str::parse).collect();
    numbers.is_ok_and(|numbers| match numbers.as_slice() {
        &[major, minor, patch] => (major, minor, patch, !early) >= (0, 178, 0, true),
        _ => false,
    })
}

/// The most turns Codex lists at once.
const TURNS_LISTED: u32 = 100;

/// The most messages a thread's queue holds, and Codex lists at once.
const QUEUE_LISTED: u32 = 100;

/// Those of `handed` that opened one of the newest [`TURNS_LISTED`] turns of `thread`, a running one
/// among them: Codex's queue starts a turn for each message.
pub(super) async fn taken(
    thread: &str,
    handed: &[String],
    version: Option<&str>,
    channel: &dyn ChannelPort,
) -> Result<Vec<String>, StillWaits> {
    let mut taken = turns(thread, version, channel).await?.mail();
    taken.retain(|id| handed.contains(id));
    Ok(taken)
}

/// Those of `handed`, the oldest first, that Codex dropped, by the queue of `thread` and its newest
/// [`TURNS_LISTED`] turns. The queue is read first: a message leaves it for a turn, so one that goes
/// between the two is found in either.
pub(super) async fn lost(
    thread: &str,
    handed: &[Handed],
    version: Option<&str>,
    channel: &dyn ChannelPort,
) -> Result<Vec<String>, StillWaits> {
    let list = json!({ "threadId": thread, "limit": QUEUE_LISTED });
    let listed = channel
        .request_within("thread/queue/list", list, GO_ON_WITHIN)
        .await
        .map_err(|error| match error.kind {
            ChannelErrorKind::Refused => StillWaits {
                why: "Codex refused to list the queue of its thread",
                again: false,
            },
            ChannelErrorKind::Failed => StillWaits {
                why: "Codex didn't answer, or failed, when asked for the queue of its thread",
                again: true,
            },
        })?;
    let queued = Js::parse(listed.to_string().as_bytes())
        .as_ref()
        .ok_or(Unreadable)
        .and_then(read_queue)
        .map_err(|Unreadable| StillWaits {
            why: "Codex listed its queue in a form Bazhen can't read",
            again: false,
        })?;
    let mut gone = handed.to_vec();
    gone.retain(|message| !queued.contains(&message.id));
    if gone.is_empty() {
        return Ok(Vec::new());
    }
    Ok(turns(thread, version, channel).await?.lost(&gone))
}

/// The newest [`TURNS_LISTED`] turns of `thread`. A summary of a turn is what opened it and its last
/// reply, so no whole turn is asked for. Images pasted in one are left out, as those of 100 turns
/// could be more than a connection takes, which would end it for every agent on it. A Codex of
/// `version` that would send them whole isn't asked.
async fn turns(
    thread: &str,
    version: Option<&str>,
    channel: &dyn ChannelPort,
) -> Result<Turns, StillWaits> {
    if !version.is_some_and(leaves_images_out) {
        return Err(StillWaits {
            why: "Codex is older than 0.178.0, or didn't say its version, so it isn't asked for turns",
            again: false,
        });
    }
    let list = json!({
        "threadId": thread,
        "limit": TURNS_LISTED,
        "itemsView": "summary",
        "deferImages": true,
    });
    let listed = channel
        .request_within("thread/turns/list", list, GO_ON_WITHIN)
        .await
        .map_err(|error| match error.kind {
            ChannelErrorKind::Refused => StillWaits {
                why: "Codex refused to list the turns of its thread",
                again: false,
            },
            ChannelErrorKind::Failed => StillWaits {
                why: "Codex didn't answer, or failed, when asked for the turns of its thread",
                again: true,
            },
        })?;
    Js::parse(listed.to_string().as_bytes())
        .as_ref()
        .ok_or(Unreadable)
        .and_then(read_turns)
        .map_err(|Unreadable| StillWaits {
            why: "Codex listed the turns of its thread in a form Bazhen can't read",
            again: false,
        })
}

/// How long each request about the mail a thread was handed may take: the agent's later mail waits
/// for it.
const GO_ON_WITHIN: Duration = Duration::from_secs(3);

/// What Codex says of a queue it has nothing to start from now: its thread isn't loaded, runs a
/// turn, which goes on with the queue as it ends, or its queue has gone on already.
const NOTHING_TO_START: [&str; 5] = [
    NOT_FOUND,
    "resume the thread before starting a queued message",
    "thread already has an active or pending turn",
    "queue is empty",
    "queued submission not found",
];

/// Starts what `thread`'s queue holds first, where it is one of `handed`. Codex holds a queue after
/// a turn that was interrupted, as [`stop`] does, until something starts a turn; each one then
/// started goes on with the next as it completes. Named by its id, so that a message of the user's
/// put before it meanwhile isn't started in its place.
pub(super) async fn go_on(
    thread: &str,
    handed: &[String],
    channel: &dyn ChannelPort,
) -> Result<(), StillWaits> {
    let list = json!({ "threadId": thread, "limit": 1 });
    let listed = channel
        .request_within("thread/queue/list", list, GO_ON_WITHIN)
        .await;
    let listed = match listed {
        Ok(listed) => listed,
        Err(why) => return still_waits(&why),
    };
    let first = Js::parse(listed.to_string().as_bytes())
        .as_ref()
        .ok_or(Unreadable)
        .and_then(read_queued_first)
        .map_err(|Unreadable| StillWaits {
            why: "Codex listed its queue in a form Bazhen can't read",
            again: false,
        })?;
    let ours = first.filter(|first| {
        first
            .message_id
            .as_ref()
            .is_some_and(|id| handed.contains(id))
    });
    let Some(ours) = ours else {
        return Ok(());
    };
    let start = json!({ "threadId": thread, "queuedSubmissionId": ours.id });
    let started = channel
        .request_within("thread/queue/start", start, GO_ON_WITHIN)
        .await;
    match started {
        Ok(_) => Ok(()),
        Err(why) => still_waits(&why),
    }
}

/// What `error`, of a request to go on, leaves waiting: nothing where there was nothing to start.
fn still_waits(error: &ChannelError) -> Result<(), StillWaits> {
    match error.kind {
        ChannelErrorKind::Refused
            if NOTHING_TO_START
                .iter()
                .any(|said| error.message.contains(said)) =>
        {
            Ok(())
        }
        ChannelErrorKind::Refused => Err(StillWaits {
            why: "Codex refused to go on with its queue",
            again: false,
        }),
        ChannelErrorKind::Failed => Err(StillWaits {
            why: "Codex didn't answer, or failed, when asked to go on with its queue",
            again: true,
        }),
    }
}

/// One page of the threads of `thread`'s subagents, and of theirs, newest first.
pub(super) async fn descendants(
    thread: &str,
    cursor: Option<&str>,
    channel: &dyn ChannelPort,
) -> Result<LoadedPage, ChannelError> {
    let params = json!({
        "ancestorThreadId": thread,
        "cursor": cursor,
        "limit": LIST_PAGE,
        "useStateDbOnly": true,
    });
    let listed = channel
        .request_within("thread/list", params, LET_GO_WITHIN)
        .await?;
    Ok(Js::parse(listed.to_string().as_bytes())
        .as_ref()
        .map_or_else(Default::default, read_loaded))
}

/// Puts `text` on `thread` as a developer's words, so that it doesn't pass for the user's.
pub(super) async fn remind(
    text: &str,
    thread: &str,
    channel: &dyn ChannelPort,
) -> Result<(), ChannelError> {
    inject(thread, &[developer(text)], channel).await
}

/// Puts `items` on `thread`, after what it holds and with no model call.
async fn inject(
    thread: &str,
    items: &[Value],
    channel: &dyn ChannelPort,
) -> Result<(), ChannelError> {
    let params = json!({ "threadId": thread, "items": items });
    channel.request("thread/inject_items", params).await?;
    Ok(())
}

impl Starts {
    /// The daemon's socket, the `bazhen` and the agent a thread of `request` serves the agent's
    /// verbs as tools with; none, and it is given no server.
    fn server<'a>(&'a self, request: &'a LaunchRequest) -> Option<(&'a str, &'a str, &'a AgentId)> {
        Some((
            self.socket.as_deref()?,
            self.cli.as_deref()?,
            request.agent.as_ref()?,
        ))
    }

    fn serves(&self, request: &LaunchRequest) -> bool {
        self.server(request).is_some()
    }

    /// Refuses a start whose thread would be given a tool server that isn't there: Codex starts such a
    /// thread all the same, without its tools, and nothing on its screen says so.
    fn can_serve(&self, request: &LaunchRequest) -> Result<(), LaunchError> {
        self.server(request)
            .map_or(Ok(()), |(_, cli, _)| self.home.there(cli))
    }

    /// A new thread for the agent, with the item that binds it, and the TUI on it.
    pub(super) async fn launch(
        &self,
        request: &LaunchRequest,
        refusal: &Refusal,
        channel: &dyn ChannelPort,
    ) -> Result<LaunchSpec, LaunchError> {
        self.can_serve(request)?;
        let (admission, unthemed) = admission(self.socket.as_deref(), &request.cwd, channel).await;
        let config = config(self, request, &admission);
        let mut params = Map::new();
        params.insert("cwd".to_owned(), json!(request.cwd));
        config_field(&config, &mut params);
        folders_field(request, &mut params);
        let started = start(params, request.skills.as_ref(), refusal, channel).await?;
        let thread = thread_of(&started)?;
        // The thread keeps the item, so the instructions outlive a resume, as a flag would not. A
        // compaction drops it, and the daemon then has it put back.
        self.bind(request, &thread, channel).await?;
        self.tui(&thread, model_of(&started), request, &config, unthemed)
    }

    /// A copy of the past thread `session` for the agent, with the item that binds it, and the TUI
    /// on the copy: the original may be open in a TUI Bazhen doesn't see.
    pub(super) async fn fork(
        &self,
        request: &LaunchRequest,
        session: &str,
        channel: &dyn ChannelPort,
    ) -> Result<LaunchSpec, LaunchError> {
        self.can_serve(request)?;
        let (admission, unthemed) = admission(self.socket.as_deref(), &request.cwd, channel).await;
        let config = config(self, request, &admission);
        let mut params = Map::new();
        params.insert("threadId".to_owned(), json!(session));
        params.insert("cwd".to_owned(), json!(request.cwd));
        params.insert("excludeTurns".to_owned(), json!(true));
        config_field(&config, &mut params);
        folders_field(request, &mut params);
        let forked = channel
            .request("thread/fork", Value::Object(params))
            .await?;
        let thread = thread_of(&forked)?;
        if thread == session {
            return Err(LaunchError::Unavailable(format!(
                "asked to fork thread {session}, the app-server answered with it unforked"
            )));
        }
        self.bind(request, &thread, channel).await?;
        self.tui(&thread, model_of(&forked), request, &config, unthemed)
    }

    /// Puts the item that binds `thread`, just started, to its agent on it. One that can't be fails
    /// the launch, and no agent will be on the thread, so it is let go.
    async fn bind(
        &self,
        request: &LaunchRequest,
        thread: &str,
        channel: &dyn ChannelPort,
    ) -> Result<(), LaunchError> {
        if let Err(err) = self.instruct(request, thread, channel).await {
            // The launch fails with its own error, whether or not this works.
            let _ = unsubscribe(thread, channel).await;
            return Err(err.into());
        }
        Ok(())
    }

    /// Puts the item that binds `thread` to its agent on it, after what it holds.
    pub(super) async fn instruct(
        &self,
        request: &LaunchRequest,
        thread: &str,
        channel: &dyn ChannelPort,
    ) -> Result<(), ChannelError> {
        let items = [binding(
            request.instructions.as_deref(),
            self.serves(request),
        )];
        inject(thread, &items, channel).await
    }

    /// The folder's past threads, newest first.
    pub(super) async fn past(
        cwd: &str,
        channel: &dyn ChannelPort,
    ) -> Result<Vec<PastSession>, LaunchError> {
        let params = json!({
            "cwd": cwd,
            "limit": PAST_SESSIONS_MAX,
            "sortKey": "updated_at",
        });
        let listed = channel.request("thread/list", params).await?;
        Ok(Js::parse(listed.to_string().as_bytes())
            .as_ref()
            .map_or_else(Vec::new, |listed| read_past_threads(listed, cwd)))
    }

    /// The TUI again, on the agent's own thread. A thread with no subscriber unloads, so it is
    /// resumed first, which loads it from disk.
    pub(super) async fn resume(
        &self,
        request: &LaunchRequest,
        session: &str,
        channel: &dyn ChannelPort,
    ) -> Result<LaunchSpec, LaunchError> {
        self.can_serve(request)?;
        let (admission, unthemed) = admission(self.socket.as_deref(), &request.cwd, channel).await;
        let config = config(self, request, &admission);
        let params = resume_params(self, session, request, &admission);
        let resumed = channel
            .request("thread/resume", params)
            .await
            .map_err(|err| {
                // The one refusal Codex asks to be tried again after.
                if err.message.contains(" is closing; retry ") {
                    LaunchError::Unloading(CLOSING.to_owned())
                } else {
                    err.into()
                }
            })?;
        // The agent stays on its own thread; a server that answered with another would rebind it.
        // The server took the request, so this is no refusal of it, as the TypeScript daemon read it.
        let thread = thread_of(&resumed)?;
        if thread != session {
            return Err(LaunchError::Unavailable(format!(
                "asked to resume thread {session}, the app-server resumed {thread}"
            )));
        }
        if request.instructions_changed {
            let items = [superseding(request.instructions.as_deref())];
            inject(&thread, &items, channel).await?;
        }
        self.tui(&thread, model_of(&resumed), request, &config, unthemed)
    }

    fn tui(
        &self,
        thread: &str,
        model: Option<ModelInUse>,
        request: &LaunchRequest,
        config: &[(&'static str, Setting)],
        unthemed: bool,
    ) -> Result<LaunchSpec, LaunchError> {
        let remote = self.home.remote().map_err(LaunchError::Unavailable)?;
        let mut argv = [
            "codex",
            "resume",
            thread,
            // Without it the TUI picks a server of its own.
            "--remote",
            &remote,
            // The TUI keeps its terminal's title set to the thread it shows, through /new and
            // /resume.
            "-c",
            r#"tui.terminal_title=["thread-id"]"#,
        ]
        .map(str::to_owned)
        .to_vec();
        argv.extend(config_flags(config));
        if !self.home.is_own() {
            // Codex takes a server in another home than its own for one on another machine, and
            // opens each thread `/new` starts in that server's folder unless told this one.
            argv.extend(["--cd".to_owned(), request.cwd.clone()]);
        }
        // Only the colours of code, and the user's own choice of them stands: these are the
        // terminal's, light or dark as it is. Codex takes its others from the terminal's background.
        if unthemed {
            argv.extend(["-c", r#"tui.theme="ansi""#].map(str::to_owned));
        }
        Ok(LaunchSpec {
            argv,
            // Set at all, it has Codex send each copy to its terminal too, whose view may be on
            // another device than this machine.
            env: vec![("HC_TERMINAL_ID".to_owned(), "bazhen".to_owned())],
            theme: request.theme,
            session: Some(SessionRef {
                kind: ExternalRefKind::CodexThread,
                id: thread.to_owned(),
            }),
            model,
        })
    }

    /// Stores one message in Codex: on the app-server, which wakes an idle thread and otherwise
    /// waits for the turn boundary, else in the Codex home, which holds it until a server comes
    /// up. Either way it waits there as queued, and is delivered once a turn takes it. Only the
    /// user's own Codex home is tried so: a `codex` run here reaches no launcher's, and would
    /// leave the message where no server of the agent's ever looks. Mail for a launcher's agent
    /// waits in the daemon's own queue instead, which it reads again on every new connection, until
    /// the server that is up has the agent's thread: the launcher's command can have changed since
    /// the agent started, and reach a server in another home, on another account.
    pub(super) async fn push(&self, mail: &Outgoing<'_>, run: &dyn PushPort) -> Pushed {
        let Some(session) = mail.session else {
            return Pushed::NotNow;
        };
        if !self.home.is_own() {
            let Some(channel) = run.channel() else {
                return Pushed::NotNow;
            };
            let thread = json!({ "threadId": session.id, "includeTurns": false });
            match channel.request("thread/read", thread).await {
                Ok(_) => {}
                Err(error) if error.kind == ChannelErrorKind::Refused => return Pushed::NotNow,
                Err(error) => {
                    let detail =
                        format!("no word of the thread from its server: {}", error.message);
                    return Pushed::Failed { detail };
                }
            }
        }
        let text = message_text(mail.message_id, mail.body);
        let mut failures = Vec::new();
        let remote = match self.home.remote() {
            Ok(remote) => remote,
            Err(detail) => return Pushed::Failed { detail },
        };
        let own = self.home.is_own().then_some(None);
        for remote in std::iter::once(Some(remote.as_str())).chain(own) {
            let mut argv = vec!["codex".to_owned()];
            argv.extend(queue_args(&session.id, &text, remote));
            let to = remote.unwrap_or("the Codex home");
            match run.run(&argv, QUEUE_TIMEOUT).await {
                Ok(out) if out.code == Some(0) => {
                    return Pushed::Accepted {
                        offline: remote.is_none(),
                    };
                }
                Ok(out) => {
                    let how = out
                        .code
                        .map_or_else(|| "on a signal".to_owned(), |c| c.to_string());
                    // Only how much Codex said: a refused argument is quoted, and the message is one.
                    failures.push(match out.stderr.trim().len() {
                        0 => format!("codex queue to {to} exited {how}"),
                        said => {
                            format!("codex queue to {to} exited {how} with {said} bytes on stderr")
                        }
                    });
                }
                Err(err) => failures.push(format!("codex queue to {to} failed: {err}")),
            }
        }
        Pushed::Failed {
            detail: failures.join("; "),
        }
    }
}
