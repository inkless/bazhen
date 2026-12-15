use std::io::BufRead as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex as StdMutex;

use bazhen_harness::{ChannelError, HarnessDeps, Harnesses, compiled};
use serde_json::{Value, json};

use super::*;
use crate::agents::tests::{Fixture, Setup, request, setup_with};
use crate::routes::Stop;
use crate::testing::{TempDir, runtime};

const LONG: Duration = Duration::from_secs(30);

/// A harness command that takes a second to answer, each run's argv kept in order.
#[derive(Debug)]
struct Counted {
    ran: StdMutex<Vec<Vec<String>>>,
    answer: StdMutex<Output>,
}

impl Counted {
    fn answering(code: i32, stdout: &str) -> Arc<Self> {
        Arc::new(Self {
            ran: StdMutex::default(),
            answer: StdMutex::new(Output {
                code: Some(code),
                stdout: stdout.to_owned(),
                stderr: String::new(),
            }),
        })
    }

    fn runs(&self) -> usize {
        self.ran.lock().unwrap().len()
    }
}

impl RunPort for Counted {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.ran.lock().unwrap().push(argv.to_vec());
        Box::pin(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            Ok(self.answer.lock().unwrap().clone())
        })
    }
}

/// A runtime whose clock moves only when every task waits, so each wait is as long as asked.
fn paused() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
}

fn version() -> Vec<String> {
    ["codex", "--version"].map(str::to_owned).to_vec()
}

fn runs_over(port: &Arc<Counted>) -> Runs {
    Runs::new(Arc::clone(port) as Arc<dyn RunPort>)
}

#[test]
fn gives_agents_asking_doctor_within_a_minute_the_answer_one_run_gave() {
    let port = Counted::answering(0, "codex-cli 0.166.0");
    let runs = runs_over(&port);
    paused().block_on(async {
        runs.asked(true).run(&version(), LONG).await.unwrap();
        tokio::time::sleep(Duration::from_secs(50)).await;
        runs.asked(true).run(&version(), LONG).await.unwrap();
    });
    assert_eq!(port.runs(), 1);
}

#[test]
fn runs_a_command_again_for_an_agent_once_its_answer_is_a_minute_old() {
    let port = Counted::answering(0, "codex-cli 0.166.0");
    let runs = runs_over(&port);
    paused().block_on(async {
        runs.asked(true).run(&version(), LONG).await.unwrap();
        tokio::time::sleep(REUSED_FOR).await;
        runs.asked(true).run(&version(), LONG).await.unwrap();
    });
    assert_eq!(port.runs(), 2);
}

#[test]
fn starts_one_run_between_agents_asking_doctor_at_once() {
    let port = Counted::answering(0, "codex-cli 0.166.0");
    let runs = runs_over(&port);
    let answers = paused().block_on(async {
        let (first, second) = (runs.asked(true), runs.asked(true));
        let (argv, again) = (version(), version());
        tokio::join!(first.run(&argv, LONG), second.run(&again, LONG))
    });
    assert_eq!(
        (port.runs(), answers.0.unwrap(), answers.1.unwrap().code),
        (1, port.answer.lock().unwrap().clone(), Some(0))
    );
}

#[test]
fn runs_a_command_of_its_own_for_each_doctor_the_human_asks() {
    let port = Counted::answering(0, "codex-cli 0.166.0");
    let runs = runs_over(&port);
    paused().block_on(async {
        runs.asked(true).run(&version(), LONG).await.unwrap();
        runs.asked(false).run(&version(), LONG).await.unwrap();
        runs.asked(false).run(&version(), LONG).await.unwrap();
    });
    assert_eq!(port.runs(), 3);
}

#[test]
fn gives_agents_waiting_on_a_run_that_failed_what_it_answered() {
    let port = Counted::answering(1, "");
    let runs = runs_over(&port);
    let codes = paused().block_on(async {
        let asked = [runs.asked(true), runs.asked(true), runs.asked(true)];
        let argv = version();
        let [first, second, third] = &asked;
        let answers = tokio::join!(
            first.run(&argv, LONG),
            second.run(&argv, LONG),
            third.run(&argv, LONG)
        );
        [answers.0, answers.1, answers.2].map(|answer| answer.unwrap().code)
    });
    assert_eq!((port.runs(), codes), (1, [Some(1); 3]));
}

#[test]
fn runs_a_command_that_failed_again_for_the_next_agent() {
    let port = Counted::answering(1, "");
    let runs = runs_over(&port);
    paused().block_on(async {
        runs.asked(true).run(&version(), LONG).await.unwrap();
        runs.asked(true).run(&version(), LONG).await.unwrap();
    });
    assert_eq!(port.runs(), 2);
}

/// A Codex app-server for the Codex home at `home`, naming its version as Codex 0.166.0 does.
#[derive(Debug)]
struct Server {
    home: String,
}

impl ChannelPort for Server {
    fn request<'a>(
        &'a self,
        method: &'a str,
        _params: Value,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        assert_eq!(method, "initialize");
        Box::pin(std::future::ready(Ok(json!({
            "codexHome": self.home,
            "userAgent": "bazhen/0.166.0 (Linux 6.8; x86_64) xterm",
        }))))
    }

    fn request_within<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        _within: Duration,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        self.request(method, params)
    }

    fn notify<'a>(
        &'a self,
        _method: &'a str,
        _params: Value,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        Box::pin(std::future::ready(Ok(())))
    }
}

/// The compiled harnesses, for a user whose home is `home`.
fn served_for(home: &str) -> Harnesses {
    compiled(HarnessDeps {
        new_session_id: Box::new(|| "session-1".to_owned()),
        hook_command: "exec '/state/hook/bazhen-hook'".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: home.to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: "/run/b.sock".to_owned(),
        real_path: Arc::new(|path| Some(path.to_owned())),
        agent_cli: None,
    })
}

#[test]
fn says_in_its_codex_block_which_app_server_shook_hands_and_which_cli_the_agents_run() {
    let home = "/home/u";
    let served = served_for(home);
    let mut session = served
        .get(HarnessId::Codex)
        .and_then(bazhen_harness::Harness::session)
        .unwrap();
    let f = setup_with(Setup {
        harnesses: served,
        ..Setup::default()
    });
    let port = Counted::answering(0, "codex-cli 0.166.1\n");
    let shared = Shared::new(&"f".repeat(64), Stop::default(), f.store.clone())
        .with_agents(Arc::clone(&f.agents))
        .with_runs(runs_over(&port));
    let block = paused().block_on(async {
        let app_server = Server {
            home: format!("{home}/.codex"),
        };
        session.handshake(&app_server).await.unwrap();
        codex(&shared, false).await
    });
    assert_eq!(
        (block, port.ran.lock().unwrap().clone()),
        (
            Some(Codex {
                daemon: Some("0.166.0".to_owned()),
                cli: Some("0.166.1".to_owned()),
                tool_calls: Nullable::Null,
                command_socket: Nullable::Null,
            }),
            vec![version()]
        )
    );
}

#[test]
fn says_notifications_are_on_only_where_asked_for_and_a_notifier_was_found_naming_it_either_way() {
    let found = Some(Path::new("/usr/bin/notify-send"));
    let said = |asked, notifier| {
        let Notifications {
            desktop,
            notifier,
            permission,
        } = notifications(asked, notifier);
        (desktop, notifier, permission)
    };
    assert_eq!(
        [said(true, found), said(false, found), said(true, None)],
        [
            (true, Some("/usr/bin/notify-send".to_owned()), None),
            (false, Some("/usr/bin/notify-send".to_owned()), None),
            (false, None, None),
        ]
    );
}

#[test]
fn says_notifications_are_off_where_macos_denies_them_and_what_macos_said_either_way() {
    let app = Some(Path::new("/r/apps/notify-mac/dist/Bazhen.app"));
    let said = |asked, permission| {
        let Notifications {
            desktop,
            permission,
            ..
        } = permitted(notifications(asked, app), permission);
        (desktop, permission)
    };
    let (allowed, denied, unasked) = (
        Some(NotificationPermission::Allowed),
        Some(NotificationPermission::Denied),
        Some(NotificationPermission::NotDetermined),
    );
    assert_eq!(
        [
            said(true, allowed),
            said(true, denied),
            said(true, unasked),
            said(true, None),
            said(false, allowed),
        ],
        [
            (true, allowed),
            (false, denied),
            (true, unasked),
            (true, None),
            (false, allowed),
        ]
    );
}

/// Listens at `$ARGV[1]` and says so, takes one connection, at once or, where `$ARGV[2]` is
/// `told`, once a line comes on stdin, and says so, then waits for its stdin to end.
const LISTEN: &str = r#"use IO::Socket::UNIX;
my $s = IO::Socket::UNIX->new(Type => SOCK_STREAM(), Local => $ARGV[1], Listen => 8)
    or die "listen: $!";
$| = 1;
print "up\n";
<STDIN> if $ARGV[2] eq "told";
my $c = $s->accept;
print "accepted\n";
<STDIN>;"#;

/// When a [`Listener`] takes its connection.
#[derive(Clone, Copy)]
enum Accepts {
    AtOnce,
    WhenTold,
}

/// A process of its own listening at `socket`, as Codex's app-server does where `as_codex`: its
/// `argv[0]` is then `codex`, and `app-server` is one of its arguments either way.
struct Listener {
    child: Child,
    stdin: Option<ChildStdin>,
    said: std::io::BufReader<std::process::ChildStdout>,
    socket: PathBuf,
}

impl Listener {
    fn at(socket: &Path, as_codex: bool) -> Self {
        Self::accepting(socket, as_codex, Accepts::AtOnce)
    }

    fn accepting(socket: &Path, as_codex: bool, accepts: Accepts) -> Self {
        let mut command = Command::new("perl");
        if as_codex {
            command.arg0("codex");
        }
        let when = match accepts {
            Accepts::AtOnce => "now",
            Accepts::WhenTold => "told",
        };
        let mut child = command
            .args(["-e", LISTEN, "app-server"])
            .arg(socket)
            .arg(when)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let said = std::io::BufReader::new(child.stdout.take().unwrap());
        let stdin = child.stdin.take();
        let mut listener = Self {
            child,
            stdin,
            said,
            socket: socket.to_owned(),
        };
        assert_eq!(listener.line(), "up\n");
        listener
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        self.said.read_line(&mut line).unwrap();
        line
    }

    /// Lets a listener that accepts when told take its connection.
    fn tell(&mut self) {
        std::io::Write::write_all(self.stdin.as_mut().unwrap(), b"\n").unwrap();
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Listener {
    /// Ends the listener's wait on stdin, after a connection of its own in case none came, so it
    /// exits by itself.
    fn drop(&mut self) {
        let _ = UnixStream::connect(&self.socket);
        drop(self.stdin.take());
        let _ = self.child.wait();
    }
}

/// A daemon serving the compiled harnesses for a home under `/tmp`, so Codex's control socket's
/// path fits macOS's limit, with one agent where `bound`, made Codex's and bound to a thread.
struct Codexed {
    shared: Shared,
    socket: PathBuf,
    _f: Fixture,
    _dir: TempDir,
}

fn codexed(bound: bool) -> Codexed {
    let dir = TempDir::short("doctor");
    let home = dir.path().to_string_lossy().into_owned();
    let socket = dir
        .path()
        .join(".codex/app-server-control/app-server-control.sock");
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let f = setup_with(Setup {
        harnesses: served_for(&home),
        ..Setup::default()
    });
    if bound {
        let launched = runtime().block_on(f.launch(request("bound"))).unwrap();
        let agent = launched.agent_id.as_str().to_owned();
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    w.connection().execute(
                        "UPDATE agent_sessions SET harness = 'codex', external_ref = \
                         json_object('kind', 'codex-thread', 'id', 't-1') WHERE id = ?",
                        [agent.as_str()],
                    )?;
                    Ok::<_, bazhen_store::AppendError>(())
                })
            }))
            .unwrap()
            .unwrap();
    }
    let port = Counted::answering(0, "codex-cli 0.166.1\n");
    let shared = Shared::new(&"f".repeat(64), Stop::default(), f.store.clone())
        .with_agents(Arc::clone(&f.agents))
        .with_runs(runs_over(&port));
    Codexed {
        shared,
        socket,
        _f: f,
        _dir: dir,
    }
}

impl Codexed {
    /// The Codex block's `toolCalls`, for a doctor the human asked.
    fn tool_calls(&self) -> Nullable<ToolCalls> {
        runtime()
            .block_on(crate::testing::bounded(codex(&self.shared, false)))
            .unwrap()
            .tool_calls
    }
}

/// The listener is Codex's app-server by `bazhen_peer::is_codex_app_server`'s rules: `argv[0]`'s
/// file name is `codex`, and `app-server` is one of its arguments.
#[test]
fn says_tool_calls_are_marked_where_codex_s_app_server_listens_while_a_codex_agent_is_bound() {
    let d = codexed(true);
    let _server = Listener::at(&d.socket, true);
    assert_eq!(d.tool_calls(), Nullable::Value(ToolCalls::Marked));
}

#[test]
fn says_tool_calls_are_unmarked_where_another_program_listens_on_codex_s_socket() {
    let d = codexed(true);
    let _other = Listener::at(&d.socket, false);
    assert_eq!(d.tool_calls(), Nullable::Value(ToolCalls::Unmarked));
}

#[test]
fn says_tool_calls_are_unread_where_nothing_listens_on_codex_s_socket() {
    let d = codexed(true);
    assert_eq!(d.tool_calls(), Nullable::Value(ToolCalls::Unread));
}

#[test]
fn says_nothing_of_tool_calls_while_no_codex_agent_is_bound() {
    let d = codexed(false);
    let _server = Listener::at(&d.socket, true);
    assert_eq!(d.tool_calls(), Nullable::Null);
}

/// The pid a connection the daemon made to `listener`'s socket is read as: pinned as it is made
/// and read then, where `before_accept`, before the listener takes it; else once it has.
fn read_listener(listener: &mut Listener, before_accept: bool) -> u32 {
    let socket = listener.socket.clone();
    let rt = runtime();
    let connection = rt
        .block_on(tokio::net::UnixStream::connect(&socket))
        .unwrap();
    if !before_accept {
        assert_eq!(listener.line(), "accepted\n");
    }
    let read = rt.block_on(Peers::default().read(&PeerSocket::accepted_now(connection.as_fd())));
    if before_accept {
        listener.tell();
        assert_eq!(listener.line(), "accepted\n");
    }
    let PeerRead::Read(peer) = read else {
        panic!("{read:?}");
    };
    peer.pid.as_raw_pid().cast_unsigned()
}

/// Codex's app-server accepts when it gets to it, so doctor's reading can come before the accept:
/// the kernel's name for the other end is the listener's then, on macOS too, where it names the
/// peer socket's last user rather than who listened.
#[test]
fn reads_the_listener_at_the_other_end_of_a_connection_it_made_before_it_is_accepted() {
    let dir = TempDir::short("doctor-peer");
    let mut listener = Listener::accepting(&dir.path().join("s.sock"), false, Accepts::WhenTold);
    let pid = read_listener(&mut listener, true);
    assert_eq!(pid, listener.pid());
}

/// The same once the listener has accepted, as doctor's reading can come after the accept too.
#[test]
fn reads_the_listener_at_the_other_end_of_a_connection_it_made_once_it_is_accepted() {
    let dir = TempDir::short("doctor-peer");
    let mut listener = Listener::accepting(&dir.path().join("s.sock"), false, Accepts::AtOnce);
    let pid = read_listener(&mut listener, false);
    assert_eq!(pid, listener.pid());
}

#[test]
fn says_a_server_is_unread_where_its_reading_is_refused_or_late() {
    let dir = TempDir::short("doctor-unread");
    let socket = dir.path().join("s.sock");
    let _listening = UnixListener::bind(&socket).unwrap();
    let refused = Peers::with(crate::peer::READ, |_, _| Err(bazhen_peer::Refused::Endless));
    let late = Peers::with(Duration::from_millis(10), |socket, accepted| {
        std::thread::sleep(Duration::from_millis(200));
        bazhen_peer::of(socket, accepted.at, accepted.connector)
    });
    let said = runtime().block_on(async {
        (
            server_marked(&refused, &socket).await,
            server_marked(&late, &socket).await,
        )
    });
    assert_eq!(said, (ToolCalls::Unread, ToolCalls::Unread));
}

/// A reading that says `said` after a turn of waiting, counted in `reads`.
async fn reading(reads: &AtomicU64, said: ToolCalls) -> ToolCalls {
    reads.fetch_add(1, Ordering::Relaxed);
    tokio::task::yield_now().await;
    said
}

#[test]
fn gives_agents_the_server_s_reading_of_the_last_minute_and_the_human_one_of_their_own() {
    let runs = runs_over(&Counted::answering(0, ""));
    let reads = AtomicU64::new(0);
    let said = paused().block_on(async {
        let first = runs
            .read_server(true, reading(&reads, ToolCalls::Marked))
            .await;
        tokio::time::sleep(Duration::from_secs(50)).await;
        let reused = runs
            .read_server(true, reading(&reads, ToolCalls::Unmarked))
            .await;
        let human = runs
            .read_server(false, reading(&reads, ToolCalls::Unmarked))
            .await;
        tokio::time::sleep(REUSED_FOR).await;
        let stale = runs
            .read_server(true, reading(&reads, ToolCalls::Marked))
            .await;
        [first, reused, human, stale]
    });
    assert_eq!(
        (said, reads.load(Ordering::Relaxed)),
        (
            [
                ToolCalls::Marked,
                ToolCalls::Marked,
                ToolCalls::Unmarked,
                ToolCalls::Marked
            ],
            3
        )
    );
}

#[test]
fn reads_the_server_again_for_an_agent_after_a_reading_that_couldn_t_tell() {
    let runs = runs_over(&Counted::answering(0, ""));
    let reads = AtomicU64::new(0);
    let said = paused().block_on(async {
        runs.read_server(true, reading(&reads, ToolCalls::Unread))
            .await;
        runs.read_server(true, reading(&reads, ToolCalls::Marked))
            .await
    });
    assert_eq!(
        (said, reads.load(Ordering::Relaxed)),
        (ToolCalls::Marked, 2)
    );
}

/// A notifier that says `said`, counting how often it was asked.
#[derive(Debug)]
struct CountedNotifier {
    said: Option<NotificationPermission>,
    asked: AtomicU64,
}

impl AsksPermission for CountedNotifier {
    fn permission(&self) -> BoxFuture<'_, Option<NotificationPermission>> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        Box::pin(std::future::ready(self.said))
    }
}

#[test]
fn gives_an_agent_the_permission_read_last_and_the_human_a_reading_of_their_own() {
    let asked = |said, who: &[bool]| {
        let counted = Arc::new(CountedNotifier {
            said,
            asked: AtomicU64::new(0),
        });
        let permissions = Permissions::new(Arc::clone(&counted) as Arc<dyn AsksPermission>);
        let read = runtime().block_on(async {
            let mut read = Vec::new();
            for &agent in who {
                read.push(permissions.ask(agent).await);
            }
            read
        });
        (read, counted.asked.load(Ordering::Relaxed))
    };
    let denied = Some(NotificationPermission::Denied);
    assert_eq!(
        [
            asked(denied, &[true, true]),
            asked(denied, &[false, false, true]),
            asked(None, &[true, true]),
        ],
        [
            (vec![denied; 2], 1),
            (vec![denied; 3], 2),
            (vec![None; 2], 2),
        ]
    );
}
