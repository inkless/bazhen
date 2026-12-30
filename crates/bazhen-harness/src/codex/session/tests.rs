//! The connection to Codex's app-server, against a fake server and what the TypeScript daemon did.

use super::*;
use crate::codex::tests::{
    HOME, THREAD, activity, agent, ask, command, commands, ends, fixture, launch_request, left,
    notify, ready, runs, through_gateway, tool, turn,
};
use crate::codex::{Codex, launch};
use crate::{
    Answer, Given, Harness, HarnessActivity, HarnessDoctor, IngestContext, ModelInUse, Output,
    Pending, Report, Resolution, RunError, RunPort, SessionRef,
};
use bazhen_protocol::agents::{PermissionMode, StartPhase};
use bazhen_protocol::daemon::{CommandSocket, ServerDown};
use bazhen_protocol::ids::EnvironmentId;
use std::time::Duration;

/// Another thread than [`THREAD`], which a title can name.
const OTHER: &str = "019a8f40-0000-7000-8000-000000000003";
/// The prefix a title cut short names [`OTHER`] by.
const OTHER_TITLE: &str = "019a8f40-0000-7000-8000-00000...";
const SOCKET: &str = "/run/bazhen.sock";

type Answers = dyn Fn(&str, &Value) -> Result<Value, ChannelError> + Send + Sync;

/// An app-server that answers each request as `answers` says, and records all it was sent.
struct Wire {
    answers: Box<Answers>,
    sent: Mutex<Vec<Value>>,
    /// Each request sent with a bound of its own, and the bound.
    bounded: Mutex<Vec<(String, Duration)>>,
}

impl Wire {
    fn new(
        answers: impl Fn(&str, &Value) -> Result<Value, ChannelError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            answers: Box::new(answers),
            sent: Mutex::default(),
            bounded: Mutex::default(),
        }
    }

    fn sent(&self) -> Vec<Value> {
        self.sent.lock().unwrap().clone()
    }

    /// The methods of the requests sent, in order.
    fn asked(&self) -> Vec<String> {
        let sent = self.sent();
        sent.iter()
            .filter_map(|s| s["method"].as_str().map(str::to_owned))
            .collect()
    }
}

impl ChannelPort for Wire {
    fn request<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        let answer = (self.answers)(method, &params);
        self.sent
            .lock()
            .unwrap()
            .push(json!({ "method": method, "params": params }));
        Box::pin(std::future::ready(answer))
    }

    fn request_within<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        within: Duration,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        self.bounded
            .lock()
            .unwrap()
            .push((method.to_owned(), within));
        self.request(method, params)
    }

    fn notify<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        self.sent
            .lock()
            .unwrap()
            .push(json!({ "notify": method, "params": params }));
        Box::pin(std::future::ready(Ok(())))
    }
}

fn refused(what: &str) -> ChannelError {
    ChannelError {
        kind: ChannelErrorKind::Refused,
        message: what.to_owned(),
    }
}

/// Codex for the daemon at [`SOCKET`], in [`HOME`], with links resolved as `links` says.
fn served(links: &'static [(&'static str, &'static str)]) -> Codex {
    let real_path: Arc<Lookup> = Arc::new(|path| {
        links
            .iter()
            .find(|(link, _)| *link == path)
            .map(|(_, real)| (*real).to_owned())
    });
    let starts = launch::Starts {
        home: Home::new(HOME.to_owned(), real_path),
        socket: Some(SOCKET.to_owned()),
        cli: None,
    };
    Codex::on(starts)
}

fn session(codex: &Codex) -> Box<dyn Session> {
    codex.session().expect("Codex keeps a connection")
}

/// What a pickup on a new connection handed on as each resume answered, and what it returned.
fn connected_each(
    s: &mut dyn Session,
    wire: &Wire,
    bound: &[Bound],
) -> (Vec<Vec<Keyed>>, Vec<Keyed>) {
    let found = std::sync::Mutex::new(Vec::new());
    let returned = ready(s.connected(wire, bound, &|facts| found.lock().unwrap().push(facts)));
    (found.into_inner().unwrap(), returned)
}

/// Everything a pickup on a new connection said, in the order it said it.
fn connected(s: &mut dyn Session, wire: &Wire, bound: &[Bound]) -> Vec<Keyed> {
    let (found, returned) = connected_each(s, wire, bound);
    found.into_iter().flatten().chain(returned).collect()
}

fn environment() -> EnvironmentId {
    EnvironmentId::parse("env_0190a1b2c3d47abc8def0123456789ab").unwrap()
}

fn thread_ref(thread: &str) -> ExternalRef {
    ExternalRef {
        environment_id: environment(),
        kind: ExternalRefKind::CodexThread,
        id: thread.to_owned(),
    }
}

/// The agent on `thread`, started to compact at 9000 tokens.
fn bound_to(thread: &str) -> Bound {
    Bound {
        agent: agent(),
        session: thread_ref(thread),
        launch: launch_request(&json!({ "compactWindowTokens": 9000 })),
    }
}

/// The read of Codex's config for an agent's work directory that comes before each resume.
fn config_read() -> Value {
    json!({ "method": "config/read", "params": { "cwd": "/work", "includeLayers": false } })
}

/// A resume of `thread` as an agent started on [`SOCKET`] and to compact at 9000 tokens asks it.
fn resume_of(thread: &str) -> Value {
    json!({ "method": "thread/resume", "params": {
        "threadId": thread,
        "excludeTurns": true,
        "config": {
            "shell_environment_policy.set.BAZHEN_SOCKET": SOCKET,
            "shell_environment_policy.set.BAZHEN_AGENT_ID": "",
            "shell_environment_policy.set.BAZHEN_AGENT_AUTH_FILE": "",
            "model_auto_compact_token_limit": 9000,
        },
    } })
}

/// The `thread/resume` result the fixtures name `name`.
/// What a pickup asks of a thread it resumed.
fn list_of(thread: &str) -> Value {
    json!({ "method": "thread/backgroundTerminals/list", "params": { "threadId": thread } })
}

fn result(name: &str) -> Value {
    let cases = fixture("results.json");
    let case = cases.as_array().unwrap().iter().find(|c| c["name"] == name);
    case.expect("a recorded result")["result"].clone()
}

fn on_thread(thread: &str, value: ActivityValue, detail: Option<&str>) -> Keyed {
    on(
        thread,
        Observed::Activity(HarnessActivity {
            value,
            detail: detail.map(str::to_owned),
            limit: None,
        }),
    )
}

fn resumed(thread: &str) -> Keyed {
    on(thread, Observed::Resumed)
}

fn initialized(home: &str, user_agent: &str) -> Wire {
    let answer = json!({ "codexHome": home, "userAgent": user_agent });
    Wire::new(move |method, _| match method {
        "initialize" => Ok(answer.clone()),
        _ => Err(refused(method)),
    })
}

#[test]
fn codexs_server_is_the_one_its_cli_starts_in_the_users_codex_home() {
    let endpoint = session(&served(&[])).endpoint();
    assert_eq!(
        endpoint.address.as_deref(),
        Some("/home/u/.codex/app-server-control/app-server-control.sock")
    );
    let mut start = vec![json!("codex")];
    start.extend(
        fixture("daemon.json")["startArgs"]
            .as_array()
            .unwrap()
            .clone(),
    );
    assert_eq!(json!(endpoint.start), json!(start));
}

#[test]
fn codexs_start_installs_its_server_until_the_users_codex_home_selects_a_package() {
    let install = session(&served(&[])).endpoint().install;
    assert_eq!(
        install.and_then(|install| install.done),
        Some("/home/u/.codex/packages/app-server-daemon/current".to_owned())
    );
}

/// What a session's start waits on, for how long, and in what words.
fn waits(codex: &Codex) -> Option<(StartPhase, Duration, String)> {
    let install = session(codex).endpoint().install?;
    Some((install.phase, install.within, install.doing))
}

/// Nobody sees a launcher's command ask for a sign-in, so its start isn't given an install's time.
#[test]
fn a_launchers_first_start_is_given_less_time_than_codexs_install_and_named() {
    let own = "installing Codex's server into its home".to_owned();
    let through = "starting Codex through gateway".to_owned();
    assert_eq!(
        [waits(&served(&[])), waits(&through_gateway())],
        [
            Some((StartPhase::Installing, Duration::from_mins(10), own)),
            Some((StartPhase::Launching, Duration::from_mins(3), through)),
        ]
    );
}

/// What a start prints of a server in the Codex home `home`.
fn started_in(home: &str) -> String {
    format!(
        "{}\n",
        json!({ "status": "started", "socketPath": control_socket(home) })
    )
}

#[test]
fn a_launchers_server_is_started_by_its_command_and_is_where_that_says() {
    let codex = through_gateway();
    let mut s = session(&codex);
    let before = s.endpoint();
    let read = s.started(&started_in("/w/codex"));
    let start = ["wrap", "--fast", "app-server", "daemon", "start"];
    assert_eq!(
        (before.address, before.start, read),
        (None, start.map(str::to_owned).to_vec(), Ok(()))
    );
    // Where it installs its server isn't known before, so that it may is taken for granted.
    let done = |endpoint: Endpoint| endpoint.install.map(|install| install.done);
    assert_eq!(before.through, LauncherName::parse("gateway"));
    assert_eq!(before.install.map(|install| install.done), Some(None));
    let current = "/w/codex/packages/app-server-daemon/current";
    assert_eq!(done(s.endpoint()), Some(Some(current.to_owned())));
    // Every session and start of the same server has it from then on.
    let now = session(&codex).endpoint().address;
    assert_eq!(
        (now, codex.starts.home.remote()),
        (
            Some(control_socket("/w/codex")),
            Ok(launch::app_server_address("/w/codex"))
        )
    );
}

#[test]
fn a_start_that_prints_anything_else_leaves_the_server_unknown_and_quotes_none_of_it() {
    let codex = through_gateway();
    let mut s = session(&codex);
    let refused = s.started("token=s3cret\n");
    assert_eq!(
        (refused, s.endpoint().address, codex.starts.home.remote()),
        (
            Err(EXPECTED.to_owned()),
            None,
            Err("the launcher gateway hasn't started Codex's server yet".to_owned())
        )
    );
}

/// Its agents would be on the account the user's other Codex agents are on.
#[test]
fn a_launchers_server_in_the_users_own_codex_home_is_refused_and_one_in_a_folder_of_it_isnt() {
    let codex = through_gateway();
    let mut s = session(&codex);
    let new = [HOME, "/link"].map(|home| s.started(&started_in(home)));
    let found = s.started(&started_in(HOME).replace("started", "alreadyRunning"));
    s.kept(&control_socket(HOME));
    let unknown = s.endpoint().address;
    let left = Err(format!("{SHARED}{LEFT}"));
    assert_eq!(
        (new, found, unknown),
        ([left.clone(), left], Err(SHARED.to_owned()), None)
    );
    let inside = format!("{HOME}/work");
    assert_eq!(
        (s.started(&started_in(&inside)), s.endpoint().address),
        (Ok(()), Some(control_socket(&inside)))
    );
}

#[test]
fn a_launchers_agents_say_their_server_is_gone_and_what_starts_it_again() {
    let bound = [bound_to(THREAD), bound_to(OTHER)];
    let says = "the Codex server it was on is gone; respawn it, or launch another agent through \
                gateway, to start the server again";
    let gone = |thread| on_thread(thread, ActivityValue::Unknown, Some(says));
    assert_eq!(
        [&served(&[]), &through_gateway()].map(|codex| session(codex).unserved(&bound)),
        [vec![], vec![gone(THREAD), gone(OTHER)]]
    );
}

#[test]
fn a_launchers_server_is_joined_where_it_was_last_reached() {
    let codex = through_gateway();
    let mut s = session(&codex);
    s.kept("/w/elsewhere.sock");
    let odd = s.endpoint().address;
    s.kept(&control_socket("/w/codex"));
    assert_eq!(
        (odd, s.endpoint().address),
        (None, Some(control_socket("/w/codex")))
    );
}

#[test]
fn a_launchers_server_of_another_home_than_its_start_named_fails_the_handshake() {
    let codex = through_gateway();
    let mut s = session(&codex);
    s.started(&started_in("/w/codex")).unwrap();
    let same = ready(s.handshake(&initialized("/w/codex", "bazhen/1")));
    let other = ready(s.handshake(&initialized(HOME, "bazhen/1")));
    assert_eq!(
        (same, other.map_err(|err| err.message)),
        (
            Ok(Some("1".to_owned())),
            Err(format!("the app-server belongs to {HOME}, not /w/codex"))
        )
    );
}

#[test]
fn codexs_own_server_stays_in_the_users_home_whatever_its_start_prints() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let read = s.started(&started_in("/w/codex"));
    s.kept(&control_socket("/w/codex"));
    assert_eq!(
        (read, s.endpoint().address),
        (Ok(()), Some(control_socket(HOME)))
    );
}

#[test]
fn the_handshake_initializes_and_names_the_servers_version() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = initialized(HOME, "bazhen/0.167.1 (Linux 6.8; x86_64) codex");
    assert_eq!(ready(s.handshake(&wire)), Ok(Some("0.167.1".to_owned())));
    assert_eq!(
        wire.sent(),
        vec![
            json!({ "method": "initialize", "params": {
                "clientInfo": { "name": "bazhen", "version": "0" },
                "capabilities": { "experimentalApi": true },
            } }),
            json!({ "notify": "initialized", "params": null }),
        ]
    );
}

#[test]
fn the_servers_version_is_the_token_after_the_clients_name() {
    let cases = [
        ("bazhen/0.167.1 (Linux; x86_64)", Some("0.167.1")),
        ("bazhen/0.167.1", Some("0.167.1")),
        ("bazhen/0.167.1\tx", Some("0.167.1")),
        ("a/b/c", Some("b/c")),
        ("bazhen 0.167.1", None),
        ("bazhen /0.167.1", None),
        ("/0.167.1", None),
        ("bazhen/", None),
        ("bazhen/ 0.167.1", None),
        ("", None),
    ];
    for (user_agent, version) in cases {
        assert_eq!(
            server_version(user_agent).as_deref(),
            version,
            "{user_agent:?}"
        );
    }
}

#[test]
fn a_server_for_another_codex_home_fails_the_handshake_to_be_tried_again() {
    let codex = served(&[(HOME, "/data/codex"), ("/link", "/data/codex")]);
    let mut s = session(&codex);
    // The same directory by another path is the same home.
    let same = initialized("/link", "bazhen/1");
    assert_eq!(ready(s.handshake(&same)), Ok(Some("1".to_owned())));
    let other = initialized("/elsewhere", "bazhen/1");
    assert_eq!(
        ready(s.handshake(&other)),
        Err(ChannelError {
            kind: ChannelErrorKind::Failed,
            message: "the app-server belongs to /elsewhere, not /data/codex".to_owned(),
        })
    );
    assert_eq!(other.asked(), ["initialize"]);
    assert_eq!(other.sent().len(), 1, "nothing follows it");
}

#[test]
fn an_initialize_answer_without_the_home_and_the_user_agent_fails_the_handshake() {
    let codex = served(&[]);
    let mut s = session(&codex);
    for answer in [
        json!({ "codexHome": HOME }),
        json!({ "userAgent": "bazhen/1" }),
        json!({ "codexHome": 1, "userAgent": "bazhen/1" }),
        json!(null),
    ] {
        let wire = Wire::new(move |_, _| Ok(answer.clone()));
        let got = ready(s.handshake(&wire));
        assert_eq!(got.map_err(|e| e.kind), Err(ChannelErrorKind::Failed));
        assert_eq!(wire.sent().len(), 1, "nothing follows a failure");
    }
    let wire = Wire::new(|method, _| Err(refused(method)));
    assert_eq!(ready(s.handshake(&wire)), Err(refused("initialize")));
}

/// `codex --version`, as it ran, and how long it was given.
struct Version {
    exit: Result<Output, RunError>,
    ran: Mutex<Vec<(Vec<String>, Duration)>>,
}

impl RunPort for Version {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.ran.lock().unwrap().push((argv.to_vec(), timeout));
        Box::pin(std::future::ready(self.exit.clone()))
    }
}

fn version(exit: Result<Output, RunError>) -> Version {
    Version {
        exit,
        ran: Mutex::default(),
    }
}

fn printed(code: Option<i32>, stdout: &str) -> Output {
    Output {
        code,
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }
}

#[test]
fn doctor_says_whose_include_only_keeps_bazhen_socket_from_a_codex_agents_commands() {
    let codex = served(&[]);
    let cli = version(Ok(printed(Some(0), "codex-cli 0.167.1\n")));
    let managed = Wire::new(|method, params| {
        assert_eq!(method, "config/read");
        assert_eq!(*params, json!({ "cwd": null, "includeLayers": false }));
        let origin = json!({ "name": { "type": "mdm" }, "version": "v" });
        Ok(json!({
            "config": { "shell_environment_policy": { "include_only": ["PATH"] } },
            "origins": { "shell_environment_policy.include_only.0": origin },
        }))
    });
    let refusing = Wire::new(|method, _| Err(refused(method)));
    let socket = |wire: &Wire| {
        ready(codex.doctor(Some(wire), &cli))
            .unwrap()
            .command_socket
    };
    assert_eq!(socket(&managed), Some(CommandSocket::Mdm));
    assert_eq!(socket(&refusing), Some(CommandSocket::Unread));
}

/// A server that no connection is up to, which fails every request.
struct Down(ServerDown);

impl ChannelPort for Down {
    fn request<'a>(
        &'a self,
        method: &'a str,
        _: Value,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        assert!(!self.0.starting, "{method} would wait for the start");
        Box::pin(std::future::ready(Err(refused(&self.0.why))))
    }

    fn request_within<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _: Duration,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        self.request(method, params)
    }

    fn notify<'a>(&'a self, _: &'a str, _: Value) -> BoxFuture<'a, Result<(), ChannelError>> {
        Box::pin(std::future::ready(Ok(())))
    }

    fn down(&self) -> Option<ServerDown> {
        Some(self.0.clone())
    }
}

#[test]
fn doctor_says_why_the_server_is_down_and_nothing_of_a_policy_it_couldnt_be_asked_for() {
    let codex = served(&[]);
    let cli = version(Ok(printed(Some(0), "codex-cli 0.180.0\n")));
    let broken = version(Ok(printed(Some(1), "")));
    for starting in [false, true] {
        let why = "it says why".to_owned();
        let down = Down(ServerDown { starting, why });
        for run in [&cli, &broken] {
            let said = ready(codex.doctor(Some(&down), run)).unwrap();
            assert_eq!(
                (said.server_down, said.command_socket),
                (Some(down.0.clone()), None)
            );
        }
    }
}

#[test]
fn doctor_says_nothing_of_the_server_where_there_is_no_codex_to_start_it() {
    let codex = served(&[]);
    let missing = version(Err(RunError {
        message: "no codex".to_owned(),
    }));
    let down = Down(ServerDown {
        starting: false,
        why: "it couldn't start: no such file".to_owned(),
    });
    let said = ready(codex.doctor(Some(&down), &missing)).unwrap();
    assert_eq!((said.server_down, said.command_socket), (None, None));
}

/// A server whose policy for every work directory is the user's `include_only` of PATH, while
/// `reads` is true, and that refuses to say once it is false.
fn policy_wire(reads: bool) -> Wire {
    Wire::new(move |method, _| match method {
        "config/read" if reads => Ok(json!({
            "config": { "shell_environment_policy": { "include_only": ["PATH"] } },
            "origins": {
                "shell_environment_policy.include_only.0": { "name": { "type": "user" } },
            },
        })),
        "thread/resume" => Ok(result("idle")),
        _ => Err(refused(method)),
    })
}

/// `agent` as if started in `cwd`.
fn in_dir(mut agent: Bound, cwd: &str) -> Bound {
    agent.launch.cwd = cwd.to_owned();
    agent
}

/// The `include_only` each resume `wire` was sent gave its thread.
fn lists_resumed(wire: &Wire) -> Vec<Value> {
    wire.sent()
        .iter()
        .filter(|s| s["method"] == "thread/resume")
        .map(|s| s["params"]["config"]["shell_environment_policy.include_only"].clone())
        .collect()
}

#[test]
fn a_pickup_reads_codex_s_policy_once_for_each_work_directory_and_briefly() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let bound = [
        bound_to(THREAD),
        bound_to(OTHER),
        in_dir(
            bound_to("019a8f40-0000-7000-8000-000000000009"),
            "/elsewhere",
        ),
    ];
    let wire = policy_wire(true);
    connected(&mut *s, &wire, &bound);
    let read_at: Vec<Value> = wire
        .sent()
        .iter()
        .filter(|s| s["method"] == "config/read")
        .map(|s| s["params"]["cwd"].clone())
        .collect();
    assert_eq!(read_at, [json!("/work"), json!("/elsewhere")]);
    let widened = json!(["PATH", "BAZHEN_SOCKET"]);
    assert_eq!(
        lists_resumed(&wire),
        [widened.clone(), widened.clone(), widened]
    );
    let bounded = wire.bounded.lock().unwrap().clone();
    let five = Duration::from_secs(5);
    let bounded_reads = bounded.iter().filter(|(of, _)| of == "config/read");
    let bounds: Vec<Duration> = bounded_reads.map(|(_, bound)| *bound).collect();
    assert_eq!(bounds, [five, five]);
}

#[test]
fn a_pickup_keeps_the_policy_codex_said_last_where_it_won_t_say_now() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let kept = bound_to(THREAD);
    let elsewhere = in_dir(bound_to(OTHER), "/elsewhere");
    let widened = json!(["PATH", "BAZHEN_SOCKET"]);
    connected(&mut *s, &policy_wire(true), std::slice::from_ref(&kept));
    s.disconnected();
    let wire = policy_wire(false);
    connected(&mut *s, &wire, &[kept.clone(), elsewhere.clone()]);
    // The directory it read before keeps that answer; one it never read gets no list.
    assert_eq!(lists_resumed(&wire), [widened, Value::Null]);
    // A directory no bound agent works in any more is forgotten.
    s.disconnected();
    connected(
        &mut *s,
        &policy_wire(true),
        std::slice::from_ref(&elsewhere),
    );
    s.disconnected();
    let wire = policy_wire(false);
    connected(&mut *s, &wire, std::slice::from_ref(&kept));
    assert_eq!(lists_resumed(&wire), [Value::Null]);
}

#[test]
fn doctor_names_the_version_the_server_last_named_and_the_clis() {
    let codex = served(&[]);
    let cli = version(Ok(printed(Some(0), "codex-cli 0.167.1\n")));
    let doctor = |run: &Version| ready(codex.doctor(None, run));
    let reads = |server: Option<&str>, cli: Option<&str>| {
        Some(HarnessDoctor {
            server: server.map(str::to_owned),
            cli: cli.map(str::to_owned),
            command_socket: None,
            server_down: None,
        })
    };
    assert_eq!(doctor(&cli), reads(None, Some("0.167.1")));
    assert_eq!(
        *cli.ran.lock().unwrap(),
        [(
            vec!["codex".to_owned(), "--version".to_owned()],
            Duration::from_secs(1)
        )]
    );
    let mut s = session(&codex);
    ready(s.handshake(&initialized(HOME, "bazhen/0.167.1"))).unwrap();
    assert_eq!(doctor(&cli), reads(Some("0.167.1"), Some("0.167.1")));
    // It stands once the connection ends.
    s.disconnected();
    assert_eq!(doctor(&cli), reads(Some("0.167.1"), Some("0.167.1")));
    let failed = version(Ok(printed(Some(1), "codex-cli 0.167.1\n")));
    assert_eq!(doctor(&failed), reads(Some("0.167.1"), None));
    let killed = version(Ok(printed(None, "codex-cli 0.167.1\n")));
    assert_eq!(doctor(&killed), reads(Some("0.167.1"), None));
    let missing = version(Err(RunError {
        message: "no codex".to_owned(),
    }));
    assert_eq!(doctor(&missing), reads(Some("0.167.1"), None));
    // A server that names no version is reported as naming none.
    assert_eq!(ready(s.handshake(&initialized(HOME, "bazhen"))), Ok(None));
    assert_eq!(doctor(&cli), reads(None, Some("0.167.1")));
}

#[test]
fn the_clis_version_is_read_as_the_typescript_daemon_read_it() {
    let cases = fixture("daemon.json")["cliVersion"].clone();
    for case in cases.as_array().unwrap() {
        let output = case["output"].as_str().unwrap();
        assert_eq!(json!(cli_version(output)), case["version"], "{output:?}");
    }
    // What the TypeScript regex took apart that no recorded output shows.
    assert_eq!(cli_version("codex-cli\t0.1"), None);
    assert_eq!(cli_version("codex-cli  0.1"), None);
    assert_eq!(cli_version("codex-cli 0.1\u{a0}x"), None);
}

/// A server whose resume of each thread answers as `answers` names it, by thread.
fn resumes(answers: &'static [(&'static str, Option<&'static str>)]) -> Wire {
    Wire::new(move |method, params| {
        let thread = params["threadId"].as_str().unwrap_or_default();
        let answer = answers.iter().find(|(t, _)| *t == thread);
        match (method, answer) {
            ("thread/resume", Some((_, Some(name)))) => Ok(result(name)),
            _ => Err(refused("no such thread")),
        }
    })
}

#[test]
fn each_bound_thread_is_resumed_on_a_new_connection_and_said_picked_up_only_if_it_was() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = resumes(&[(THREAD, Some("working")), (OTHER, None)]);
    let bound = [bound_to(OTHER), bound_to(THREAD)];
    let (found, returned) = connected_each(&mut *s, &wire, &bound);
    assert_eq!(
        wire.sent(),
        vec![
            config_read(),
            resume_of(OTHER),
            resume_of(THREAD),
            list_of(THREAD)
        ]
    );
    // Each thread's facts are handed on as its own resume answers; only the marker is returned.
    assert_eq!(
        found,
        vec![vec![
            activity(ActivityValue::Working, None),
            on_model(THREAD)
        ]]
    );
    assert_eq!(returned, vec![resumed(THREAD)]);
    // Said picked up after every thread says how it is.
    let wire = resumes(&[(THREAD, Some("idle")), (OTHER, Some("no status"))]);
    let (found, returned) = connected_each(&mut *s, &wire, &bound);
    assert_eq!(
        found,
        vec![
            vec![on_model(OTHER)],
            vec![activity(ActivityValue::Idle, None), on_model(THREAD)]
        ]
    );
    assert_eq!(returned, vec![resumed(OTHER), resumed(THREAD)]);
}

#[test]
fn a_pickup_resumes_no_thread_of_an_agent_in_a_mode_codex_doesnt_take_and_the_rest_as_ever() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = resumes(&[(THREAD, Some("idle")), (OTHER, Some("idle"))]);
    let mut planning = bound_to(OTHER);
    planning.launch.permission_mode = Some(PermissionMode::Plan);
    let (_, returned) = connected_each(&mut *s, &wire, &[planning, bound_to(THREAD)]);
    assert_eq!(
        wire.sent(),
        vec![config_read(), resume_of(THREAD), list_of(THREAD)]
    );
    assert_eq!(returned, vec![resumed(THREAD)]);
}

#[test]
fn a_turn_a_server_restart_cut_off_is_auto_continued_or_interrupted() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let a = agent();
    let both = [bound_to(THREAD), bound_to(OTHER)];
    let working = json!({ "threadId": OTHER, "status": { "type": "active", "activeFlags": [] } });
    notify(&codex, Some(&a), "thread/status/changed", &working);
    let approving = json!({ "threadId": THREAD,
        "status": { "type": "active", "activeFlags": ["waitingOnApproval"] } });
    notify(&codex, Some(&a), "thread/status/changed", &approving);
    s.disconnected();
    let wire = resumes(&[(THREAD, Some("working")), (OTHER, Some("idle"))]);
    assert_eq!(
        connected(&mut *s, &wire, &both),
        vec![
            activity(ActivityValue::Working, Some(AUTO_CONTINUED)),
            on_model(THREAD),
            on_thread(OTHER, ActivityValue::Idle, Some(INTERRUPTED)),
            on_model(OTHER),
            resumed(THREAD),
            resumed(OTHER),
        ]
    );
    // Once: a thread idle when the next connection ends was cut off from nothing.
    notify(&codex, Some(&a), "turn/completed", &turn(Some("completed")));
    s.disconnected();
    assert_eq!(
        connected(&mut *s, &wire, &both[..1]),
        vec![
            activity(ActivityValue::Working, None),
            on_model(THREAD),
            resumed(THREAD)
        ]
    );
}

/// The model the recorded resumes answer with, where they name one.
fn on_model(thread: &str) -> Keyed {
    on(
        thread,
        Observed::Model(ModelInUse {
            name: "gpt-5.5".to_owned(),
            effort: None,
        }),
    )
}

#[test]
fn a_thread_cut_off_waiting_on_the_human_is_cut_off() {
    for flag in ["waitingOnApproval", "waitingOnUserInput"] {
        let codex = served(&[]);
        let mut s = session(&codex);
        let waiting = json!({ "threadId": THREAD,
            "status": { "type": "active", "activeFlags": [flag] } });
        notify(&codex, Some(&agent()), "thread/status/changed", &waiting);
        s.disconnected();
        let wire = resumes(&[(THREAD, Some("idle"))]);
        assert_eq!(
            connected(&mut *s, &wire, &[bound_to(THREAD)]),
            vec![
                activity(ActivityValue::Idle, Some(INTERRUPTED)),
                on_model(THREAD),
                resumed(THREAD)
            ],
            "{flag}"
        );
    }
}

#[test]
fn a_thread_picked_up_again_alone_is_loaded_once_its_resume_says_so() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let agent = bound_to(THREAD);
    let wire = resumes(&[(THREAD, Some("not loaded"))]);
    assert_eq!(ready(s.reload(&agent, &wire)), Reloaded::NotYet);
    assert_eq!(wire.sent(), vec![config_read(), resume_of(THREAD)]);
    let wire = resumes(&[]);
    assert_eq!(ready(s.reload(&agent, &wire)), Reloaded::NotYet);
    let wire = resumes(&[(THREAD, Some("waiting on approval"))]);
    assert_eq!(
        ready(s.reload(&agent, &wire)),
        Reloaded::Loaded(vec![
            activity(ActivityValue::NeedsApproval, None),
            on_model(THREAD)
        ])
    );
    // No Resumed: what the connection asked stands.
    let wire = resumes(&[(THREAD, Some("no status"))]);
    assert_eq!(
        ready(s.reload(&agent, &wire)),
        Reloaded::Loaded(vec![on_model(THREAD)])
    );
}

#[test]
fn the_idle_a_resume_answers_after_a_failed_turn_doesnt_hide_it() {
    let codex = served(&[]);
    let mut s = session(&codex);
    notify(
        &codex,
        Some(&agent()),
        "turn/completed",
        &turn(Some("failed")),
    );
    let idle = resumes(&[(THREAD, Some("idle"))]);
    assert_eq!(
        ready(s.reload(&bound_to(THREAD), &idle)),
        Reloaded::Loaded(vec![on_model(THREAD)])
    );
    let working = resumes(&[(THREAD, Some("working"))]);
    assert_eq!(
        ready(s.reload(&bound_to(THREAD), &working)),
        Reloaded::Loaded(vec![
            activity(ActivityValue::Working, None),
            on_model(THREAD)
        ])
    );
    // On this connection only: the turn working then was cut off, and the idle after is shown.
    s.disconnected();
    assert_eq!(
        connected(&mut *s, &idle, &[bound_to(THREAD)]),
        vec![
            activity(ActivityValue::Idle, Some(INTERRUPTED)),
            on_model(THREAD),
            resumed(THREAD)
        ]
    );
}

#[test]
fn a_request_asked_on_a_connection_that_ended_is_settled_by_nothing_said_after_it() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let a = agent();
    ask(
        &codex,
        Some(&a),
        "item/commandExecution/requestApproval",
        &command(),
        "7",
    );
    let question = json!({ "threadId": THREAD, "turnId": "t1", "itemId": "call-3",
        "questions": [{ "id": "q1", "header": "Name", "question": "What should it be called?" }] });
    ask(
        &codex,
        Some(&a),
        "item/tool/requestUserInput",
        &question,
        "9",
    );
    s.disconnected();
    // The new server numbers its own requests from the start again.
    let resolved = json!({ "threadId": THREAD, "requestId": 7 });
    assert_eq!(
        notify(&codex, None, "serverRequest/resolved", &resolved),
        vec![]
    );
    let key = tool("call-3");
    let pending = Pending::ServerRequest {
        method: "item/tool/requestUserInput",
        key: &key,
    };
    assert_eq!(
        codex.answer(
            &pending,
            Resolution::Answers(&[Given {
                picks: Vec::new(),
                words: "Ada".to_owned(),
            }])
        ),
        Answer::Unavailable
    );
}

#[test]
fn a_title_naming_no_thread_leaves_the_agent_where_it_was_asking_nothing() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = resumes(&[]);
    assert_eq!(
        ready(s.follow(&bound_to(THREAD), "my project", &wire)),
        Followed::Untracked {
            detail: "thread switches are not being tracked".to_owned()
        }
    );
    assert_eq!(wire.sent(), Vec::<Value>::new());
}

#[test]
fn a_title_naming_the_agents_own_thread_keeps_it_there() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = resumes(&[]);
    let agent = bound_to(THREAD);
    assert_eq!(
        ready(s.follow(&agent, "019a8f3c-5b7e-7d21-9f4a-0c1e2", &wire)),
        Followed::Bound {
            session: thread_ref(THREAD),
            forked_from: None,
            facts: vec![]
        }
    );
    assert_eq!(wire.sent(), Vec::<Value>::new());
}

#[test]
fn a_title_naming_a_thread_the_server_announced_moves_the_agent_once_it_is_resumed() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let started = json!({ "thread": { "id": OTHER, "ephemeral": false } });
    notify(&codex, None, "thread/started", &started);
    let wire = resumes(&[(OTHER, Some("idle"))]);
    assert_eq!(
        ready(s.follow(&bound_to(THREAD), OTHER_TITLE, &wire)),
        Followed::Bound {
            session: thread_ref(OTHER),
            forked_from: None,
            facts: vec![on_thread(OTHER, ActivityValue::Idle, None), on_model(OTHER)]
        }
    );
    assert_eq!(
        wire.sent(),
        vec![config_read(), resume_of(OTHER), list_of(OTHER)]
    );
}

/// A server that lists `pages`, each its threads and the next one's cursor, from the cursor each
/// was asked for, and resumes the threads `resumable` names.
fn lists(
    pages: &'static [(
        Option<&'static str>,
        &'static [&'static str],
        Option<&'static str>,
    )],
    resumable: &'static [&'static str],
) -> Wire {
    Wire::new(move |method, params| match method {
        "thread/list" => {
            let cursor = params.get("cursor").and_then(Value::as_str);
            let page = pages.iter().find(|(at, _, _)| *at == cursor);
            let (_, threads, next) = page.ok_or_else(|| refused("no page"))?;
            let data: Vec<Value> = threads.iter().map(|id| json!({ "id": id })).collect();
            Ok(json!({ "data": data, "nextCursor": next }))
        }
        "thread/resume" if resumable.contains(&params["threadId"].as_str().unwrap()) => {
            Ok(result("idle"))
        }
        _ => Err(refused(method)),
    })
}

fn listed_at(wire: &Wire) -> Vec<Value> {
    wire.sent()
        .into_iter()
        .filter(|s| s["method"] == "thread/list")
        .map(|s| s["params"].clone())
        .collect()
}

#[test]
fn a_title_naming_a_thread_the_server_lists_moves_the_agent_once_it_is_resumed() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = lists(
        &[
            (None, &[THREAD], Some("c2")),
            (
                Some("c2"),
                &[OTHER, "019a8f41-0000-7000-8000-000000000001"],
                None,
            ),
        ],
        &[OTHER],
    );
    assert_eq!(
        ready(s.follow(&bound_to(THREAD), OTHER_TITLE, &wire)),
        Followed::Bound {
            session: thread_ref(OTHER),
            forked_from: None,
            facts: vec![on_thread(OTHER, ActivityValue::Idle, None), on_model(OTHER)]
        }
    );
    assert_eq!(
        listed_at(&wire),
        [
            json!({ "limit": 50 }),
            json!({ "limit": 50, "cursor": "c2" })
        ]
    );
    assert!(wire.sent().ends_with(&[resume_of(OTHER), list_of(OTHER)]));
}

#[test]
fn a_move_to_a_copy_of_a_thread_names_the_thread_it_was_copied_from() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = Wire::new(|method, _| match method {
        "thread/list" => Ok(json!({ "data": [{ "id": OTHER }], "nextCursor": null })),
        "thread/resume" => Ok(json!({ "thread": {
            "id": OTHER, "status": { "type": "idle" }, "forkedFromId": THREAD
        } })),
        _ => Err(refused(method)),
    });
    assert_eq!(
        ready(s.follow(&bound_to(THREAD), OTHER_TITLE, &wire)),
        Followed::Bound {
            session: thread_ref(OTHER),
            forked_from: Some(THREAD.to_owned()),
            facts: vec![on_thread(OTHER, ActivityValue::Idle, None)]
        }
    );
}

#[test]
fn a_titles_thread_is_looked_for_far_back_first_and_then_only_on_the_first_page() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let agent = bound_to(THREAD);
    let endless = || lists(&[(None, &[], Some("c")), (Some("c"), &[], Some("c"))], &[]);
    let wire = endless();
    assert_eq!(
        ready(s.follow(&agent, OTHER_TITLE, &wire)),
        Followed::Pending
    );
    assert_eq!(listed_at(&wire).len(), 40);
    let wire = endless();
    assert_eq!(
        ready(s.follow(&agent, OTHER_TITLE, &wire)),
        Followed::Pending
    );
    assert_eq!(listed_at(&wire), [json!({ "limit": 50 })]);
    // Another title is a move of its own.
    let wire = endless();
    let another = "019a8f41-0000-7000-8000-00000...";
    assert_eq!(ready(s.follow(&agent, another, &wire)), Followed::Pending);
    assert_eq!(listed_at(&wire).len(), 40);
    // A list that fails, or ends, ends the looking.
    let wire = lists(&[(None, &[], Some("c"))], &[]);
    assert_eq!(
        ready(s.follow(&agent, OTHER_TITLE, &wire)),
        Followed::Pending
    );
    assert_eq!(listed_at(&wire).len(), 2);
    let wire = lists(&[(None, &[], None)], &[]);
    let last = "019a8f42-0000-7000-8000-00000...";
    assert_eq!(ready(s.follow(&agent, last, &wire)), Followed::Pending);
    assert_eq!(listed_at(&wire).len(), 1);
}

/// How many pages a second try at [`OTHER_TITLE`] lists, after a first that found nothing and
/// `between`.
fn next_try_lists(between: impl FnOnce(&Codex, &mut dyn Session)) -> usize {
    let codex = served(&[]);
    let mut s = session(&codex);
    let agent = bound_to(THREAD);
    let endless = || lists(&[(None, &[], Some("c")), (Some("c"), &[], Some("c"))], &[]);
    let wire = endless();
    assert_eq!(
        ready(s.follow(&agent, OTHER_TITLE, &wire)),
        Followed::Pending
    );
    between(&codex, s.as_mut());
    let wire = endless();
    assert_eq!(
        ready(s.follow(&agent, OTHER_TITLE, &wire)),
        Followed::Pending
    );
    listed_at(&wire).len()
}

/// The agent's terminal titled `title`, as the daemon reports it.
fn retitled(codex: &Codex, title: &str) {
    let own = SessionRef {
        kind: ExternalRefKind::CodexThread,
        id: THREAD.to_owned(),
    };
    codex.ingest(
        Report::TerminalTitle { title },
        &IngestContext {
            agent: Some(&agent()),
            session: Some(&own),
            elsewhere: false,
            ..IngestContext::default()
        },
    );
}

#[test]
fn a_move_given_up_or_left_behind_is_looked_for_far_back_again() {
    assert_eq!(next_try_lists(|_, _| {}), 1, "still waiting");
    assert_eq!(next_try_lists(|_, s| s.settled(&agent())), 40, "settled");
    let gone = |_: &Codex, s: &mut dyn Session| drop(connected(&mut *s, &resumes(&[]), &[]));
    assert_eq!(next_try_lists(gone), 40, "the agent gone");
    let still = |_: &Codex, s: &mut dyn Session| {
        let wire = resumes(&[(THREAD, Some("idle"))]);
        drop(connected(&mut *s, &wire, &[bound_to(THREAD)]));
    };
    assert_eq!(next_try_lists(still), 1, "the agent still bound");
    let blank = |codex: &Codex, _: &mut dyn Session| retitled(codex, "");
    assert_eq!(next_try_lists(blank), 40, "a blank title");
    let back = |codex: &Codex, _: &mut dyn Session| {
        retitled(codex, "019a8f3c-5b7e-7d21-9f4a-0c1e2...");
    };
    assert_eq!(next_try_lists(back), 40, "back on its own thread");
    let again = |codex: &Codex, _: &mut dyn Session| retitled(codex, OTHER_TITLE);
    assert_eq!(next_try_lists(again), 1, "the same title again");
}

#[test]
fn a_title_more_than_one_thread_matches_is_not_followed() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = lists(
        &[(None, &[OTHER, "019a8f40-0000-7000-8000-000000000004"], None)],
        &[OTHER],
    );
    assert_eq!(
        ready(s.follow(&bound_to(THREAD), OTHER_TITLE, &wire)),
        Followed::Untracked {
            detail: UNTRACKED.to_owned()
        }
    );
    assert_eq!(wire.asked(), ["thread/list"]);
}

#[test]
fn a_thread_that_cant_be_resumed_yet_is_tried_again_without_looking_again() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let agent = bound_to(THREAD);
    let wire = lists(&[(None, &[OTHER], None)], &[]);
    assert_eq!(
        ready(s.follow(&agent, OTHER_TITLE, &wire)),
        Followed::Pending
    );
    assert_eq!(
        wire.asked(),
        ["thread/list", "config/read", "thread/resume"]
    );
    let wire = lists(&[], &[OTHER]);
    assert_eq!(
        ready(s.follow(&agent, OTHER_TITLE, &wire)),
        Followed::Bound {
            session: thread_ref(OTHER),
            forked_from: None,
            facts: vec![on_thread(OTHER, ActivityValue::Idle, None), on_model(OTHER)]
        }
    );
    assert_eq!(
        wire.sent(),
        vec![config_read(), resume_of(OTHER), list_of(OTHER)]
    );
    // Bound, so the move is over: the same title is looked for again from the start.
    let wire = lists(&[(None, &[], None)], &[]);
    assert_eq!(
        ready(s.follow(&agent, OTHER_TITLE, &wire)),
        Followed::Pending
    );
    assert_eq!(wire.asked(), ["thread/list"]);
}

#[test]
fn a_follow_may_find_a_thread_the_server_announced_only_if_its_title_names_it() {
    let s = session(&served(&[]));
    let announced = SessionKey(THREAD.to_owned());
    assert!(s.may_follow_to("019a8f3c-5b7e-7d21-9f4a-0c1e2", &announced));
    assert!(s.may_follow_to(THREAD, &announced));
    assert!(s.may_follow_to(" 019a8f3c-5b7e-7d21-9f4a-0c1e2…", &announced));
    assert!(!s.may_follow_to(OTHER_TITLE, &announced));
    assert!(!s.may_follow_to("my project", &announced));
}

#[test]
fn reads_what_a_resume_answers_as_the_typescript_daemon_did() {
    for case in fixture("results.json").as_array().unwrap() {
        let result = Js::parse(case["result"].to_string().as_bytes()).unwrap();
        let name = &case["name"];
        assert_eq!(json!(result_activity(&result)), case["activity"], "{name}");
        assert_eq!(
            json!(result_not_loaded(&result)),
            case["notLoaded"],
            "{name}"
        );
    }
}

#[test]
fn reads_a_list_and_matches_a_title_to_its_threads_as_the_typescript_daemon_did() {
    for case in fixture("lists.json").as_array().unwrap() {
        let page = read_thread_list(&Js::parse(case["result"].to_string().as_bytes()).unwrap());
        let name = &case["name"];
        assert_eq!(json!(page.threads), case["threads"], "{name}");
        assert_eq!(json!(page.next_cursor), case["nextCursor"], "{name}");
    }
    for case in fixture("titles.json")["matching"].as_array().unwrap() {
        let ids = case["ids"].as_array().unwrap();
        let found = matching(
            case["prefix"].as_str().unwrap(),
            ids.iter().map(|id| id.as_str().unwrap()),
        );
        assert_eq!(json!(found), case["matches"]);
    }
}

#[test]
fn only_the_newest_threads_the_server_announced_are_kept_to_follow_a_title_to() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let announce = |thread: &str| {
        let started = json!({ "thread": { "id": thread, "ephemeral": false } });
        notify(&codex, None, "thread/started", &started);
    };
    let agent = bound_to(THREAD);
    let mut follow = || {
        let wire = lists(&[(None, &[], None)], &[OTHER]);
        let followed = ready(s.follow(&agent, OTHER_TITLE, &wire));
        (followed, wire.asked())
    };
    let found = (
        Followed::Bound {
            session: thread_ref(OTHER),
            forked_from: None,
            facts: vec![on_thread(OTHER, ActivityValue::Idle, None), on_model(OTHER)],
        },
        [
            "config/read",
            "thread/resume",
            "thread/backgroundTerminals/list",
        ]
        .map(str::to_owned)
        .to_vec(),
    );
    announce(OTHER);
    // A thread announced again is kept once.
    for _ in 0..2000 {
        announce("019a9000-0000-7000-8000-000000000000");
    }
    assert_eq!(follow(), found);
    for n in 0..1998 {
        announce(&format!("019a9001-0000-7000-8000-{n:012}"));
    }
    assert_eq!(follow(), found);
    announce("019a9002-0000-7000-8000-000000000000");
    let lost = (Followed::Pending, vec!["thread/list".to_owned()]);
    assert_eq!(follow(), lost);
}

#[test]
fn a_thread_no_agent_is_on_any_more_is_cut_off_from_nothing() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let working = json!({ "threadId": THREAD, "status": { "type": "active", "activeFlags": [] } });
    notify(&codex, Some(&agent()), "thread/status/changed", &working);
    s.disconnected();
    notify(&codex, None, "thread/status/changed", &working);
    let wire = resumes(&[(THREAD, Some("working"))]);
    assert_eq!(
        connected(&mut *s, &wire, &[bound_to(THREAD)]),
        vec![
            activity(ActivityValue::Working, None),
            on_model(THREAD),
            resumed(THREAD)
        ]
    );
}

#[test]
fn a_turn_started_before_a_connection_ended_isnt_taken_for_the_new_servers_own() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let a = agent();
    let working = json!({ "threadId": THREAD, "status": { "type": "active", "activeFlags": [] } });
    notify(&codex, Some(&a), "thread/status/changed", &working);
    s.disconnected();
    let idle = resumes(&[(THREAD, Some("idle"))]);
    connected(&mut *s, &idle, &[bound_to(THREAD)]);
    // The user's turn on the interrupted thread, whose first item hasn't come yet.
    notify(&codex, Some(&a), "turn/started", &turn(None));
    s.disconnected();
    let item = json!({ "threadId": THREAD, "turnId": "t1", "item": { "type": "agentMessage", "id": "i1" } });
    assert_eq!(notify(&codex, Some(&a), "item/started", &item), vec![]);
}

fn stop_of(thread: &str) -> [Value; 2] {
    [
        json!({ "method": "turn/interrupt", "params": { "threadId": thread, "turnId": "" } }),
        json!({ "method": "thread/backgroundTerminals/clean", "params": { "threadId": thread } }),
    ]
}

/// What stopping [`THREAD`] says, and what `wire` was asked for it.
fn stopped(wire: &Wire) -> (Result<(), String>, Vec<Value>) {
    let codex = served(&[]);
    let stopped = ready(session(&codex).stop(&SessionKey(THREAD.to_owned()), wire));
    (stopped.map_err(|err| err.message), wire.sent())
}

#[test]
fn ends_the_turn_a_thread_runs_whichever_it_is_and_then_its_commands() {
    let wire = Wire::new(|_, _| Ok(json!({})));
    assert_eq!(stopped(&wire), (Ok(()), stop_of(THREAD).to_vec()));
}

#[test]
fn ends_a_threads_commands_though_its_turn_couldnt_be_ended_and_says_why() {
    let wire = Wire::new(|method, _| match method {
        "turn/interrupt" => Err(refused("not now")),
        _ => Ok(json!({})),
    });
    assert_eq!(
        stopped(&wire),
        (Err("not now".to_owned()), stop_of(THREAD).to_vec())
    );
}

#[test]
fn has_nothing_to_end_on_a_thread_its_server_hasnt_loaded() {
    let wire = Wire::new(|method, _| {
        Err(refused(&format!(
            "{method}: thread not found: {THREAD} (-32600)"
        )))
    });
    assert_eq!(stopped(&wire).0, Ok(()));
}

#[test]
fn names_a_threads_loaded_subagents_each_after_the_one_that_started_it() {
    let codex = served(&[]);
    let wire = Wire::new(|_, params| {
        let thread = |id: &str, status: &str| json!({ "id": id, "status": { "type": status } });
        Ok(if params["cursor"] == "c2" {
            json!({ "data": [thread("t-done", "notLoaded"), thread("t-first", "idle")] })
        } else {
            json!({ "data": [thread("t-its-own", "active")], "nextCursor": "c2" })
        })
    });
    let named = ready(session(&codex).subagents(&SessionKey(THREAD.to_owned()), &wire));
    let page = |cursor: Value| {
        json!({
            "ancestorThreadId": THREAD, "cursor": cursor, "limit": 50, "useStateDbOnly": true,
        })
    };
    assert_eq!(
        (named, listed_at(&wire)),
        (
            Ok(["t-first", "t-its-own"]
                .map(|id| SessionKey(id.to_owned()))
                .to_vec()),
            vec![page(Value::Null), page(json!("c2"))]
        )
    );
}

/// A server that resumes every thread as `status` says, and lists `running` as what it runs, each
/// an id and a command, or won't say.
fn running(status: &'static str, running: Option<&'static [(&'static str, &'static str)]>) -> Wire {
    Wire::new(move |method, _| match (method, running) {
        ("thread/resume", _) => Ok(result(status)),
        ("thread/backgroundTerminals/list", Some(running)) => {
            let item = |(id, command): &(&str, &str)| json!({ "itemId": id, "command": command });
            Ok(json!({ "data": running.iter().map(item).collect::<Vec<_>>(), "nextCursor": null }))
        }
        _ => Err(refused("unknown method")),
    })
}

#[test]
fn a_thread_picked_up_again_has_in_the_background_what_its_server_lists() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let bound = [bound_to(THREAD)];
    let mut on = |wire: &Wire| left(&connected(&mut *s, wire, &bound));
    let listed = on(&running("idle", Some(&[("c1", "make"), ("c2", "sleep 9")])));
    assert_eq!(listed, vec![commands(&[("c1", "make"), ("c2", "sleep 9")])]);
    // One that ended unheard is gone, and a server that won't say takes nothing away.
    assert_eq!(
        on(&running("idle", Some(&[("c2", "sleep 9")]))),
        vec![commands(&[("c2", "sleep 9")])]
    );
    assert_eq!(on(&running("idle", None)), Vec::<Vec<_>>::new());
    assert_eq!(ends(&codex, "c2").len(), 1);
}

#[test]
fn a_thread_picked_up_in_a_turn_has_in_the_background_only_what_was_there_before_it() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = running("working", Some(&[("c1", "make")]));
    let picked_up = left(&connected(&mut *s, &wire, &[bound_to(THREAD)]));
    let turn_ends = notify(
        &codex,
        Some(&agent()),
        "turn/completed",
        &turn(Some("completed")),
    );
    assert_eq!(
        (picked_up, left(&turn_ends)),
        (Vec::new(), vec![commands(&[("c1", "make")])])
    );
}

#[test]
fn what_codex_says_of_a_command_while_it_lists_them_wins_over_the_list() {
    let codex = Arc::new(served(&[]));
    let mut s = session(&codex);
    runs(&codex, "c1", "make", Some("71"));
    // As its list was taken, c1 still ran and c2 wasn't in it yet.
    let heard = Arc::clone(&codex);
    let wire = Wire::new(move |method, _| {
        if method == "thread/resume" {
            return Ok(result("working"));
        }
        ends(&heard, "c1");
        runs(&heard, "c2", "sleep 9", Some("72"));
        Ok(json!({ "data": [{ "itemId": "c1", "command": "make" }], "nextCursor": null }))
    });
    connected(&mut *s, &wire, &[bound_to(THREAD)]);
    let turn = turn(Some("completed"));
    let turn_ends = notify(&codex, Some(&agent()), "turn/completed", &turn);
    assert_eq!(left(&turn_ends), vec![commands(&[("c2", "sleep 9")])]);
}

#[test]
fn an_agent_that_moves_to_another_thread_leaves_what_the_last_one_ran_there() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let wire = running("idle", Some(&[("c1", "make")]));
    connected(&mut *s, &wire, &[bound_to(THREAD)]);
    let started = json!({ "thread": { "id": OTHER, "ephemeral": false } });
    notify(&codex, None, "thread/started", &started);
    let Followed::Bound { facts, .. } =
        ready(s.follow(&bound_to(THREAD), OTHER_TITLE, &running("idle", Some(&[]))))
    else {
        panic!("not followed")
    };
    assert_eq!(left(&facts), vec![Vec::new()]);
}

#[test]
fn what_a_server_ran_in_the_background_is_gone_with_it() {
    let codex = served(&[]);
    let mut s = session(&codex);
    let before = s.disconnected();
    runs(&codex, "c1", "make", Some("71"));
    let turn = turn(Some("completed"));
    notify(&codex, Some(&agent()), "turn/completed", &turn);
    assert_eq!(
        [before, s.disconnected(), s.disconnected()].map(|facts| left(&facts)),
        [vec![], vec![Vec::new()], vec![]]
    );
}

#[test]
fn an_agent_started_on_a_thread_again_has_nothing_its_last_one_left_running() {
    let codex = served(&[]);
    let turn_ends = || {
        let turn = turn(Some("completed"));
        left(&notify(&codex, Some(&agent()), "turn/completed", &turn))
    };
    runs(&codex, "c1", "make", Some("71"));
    let before = turn_ends();
    let wire = running("idle", None);
    let request = launch_request(&json!({ "theme": "light" }));
    let thread = thread_ref(THREAD);
    ready(codex.resume(&request, &thread, Some(&wire)).unwrap()).unwrap();
    runs(&codex, "c2", "sleep 9", Some("72"));
    assert_eq!(
        [before, turn_ends()],
        [
            vec![commands(&[("c1", "make")])],
            vec![commands(&[("c2", "sleep 9")])]
        ]
    );
}
