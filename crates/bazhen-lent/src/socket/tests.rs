//! The sockets, to a stand-in for opencode's server.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bazhen_protocol::ids::AgentId;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinSet;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

use super::{LATE, STOPPING, STRANGER, Server, TOO_MANY, UNTOLD};
use crate::lending::follow_within;
use crate::limits::{ABOVE, ASKED_AT_ONCE, AT_ONCE, MESSAGE, TIMES, Times, WAITING};
use crate::{Later, Lender, Lent, Place, Told, Tool};

const SOON: Duration = Duration::from_secs(5);

/// Runs `test` on threads of its own, for no longer than a test may take.
fn run(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(60), test).await })
        .unwrap();
}

fn agent(n: u8) -> AgentId {
    AgentId::parse(&format!("agent_019000000000700080000000000000{n:02x}")).unwrap()
}

/// What a server was asked that changes something there, as `<method> <path> <body>`.
type Asked = Arc<Mutex<Vec<String>>>;

/// What a server does that not every one does.
#[derive(Default)]
struct Ways {
    /// The one folder that everything asked for is taken to.
    fixed: Option<&'static str>,
    /// How often it still refuses words among a session's instructions.
    refuses: AtomicUsize,
    /// How many questions wait for their answer, and how many did at most.
    held: AtomicUsize,
    most: AtomicUsize,
}

/// A server that has some sessions, each with what else is said of it, `after` so many milliseconds
/// where it says so.
struct Box_ {
    at: SocketAddr,
    asked: Asked,
    sockets: mpsc::UnboundedReceiver<There>,
    serving: JoinSet<()>,
}

impl Box_ {
    async fn with(sessions: &[(&str, Value)]) -> Self {
        Self::which(sessions, Ways::default()).await.0
    }

    async fn which(sessions: &[(&str, Value)], ways: Ways) -> (Self, Arc<Ways>) {
        let (listener, ways) = (TcpListener::bind("127.0.0.1:0").await, Arc::new(ways));
        let far = Self::on(listener.unwrap(), sessions, Arc::clone(&ways));
        (far, ways)
    }

    fn on(listener: TcpListener, sessions: &[(&str, Value)], ways: Arc<Ways>) -> Self {
        let at = listener.local_addr().unwrap();
        let asked = Asked::default();
        let (opened, sockets) = mpsc::unbounded_channel();
        let sessions: Vec<(String, Value)> = sessions
            .iter()
            .map(|(id, more)| ((*id).to_owned(), more.clone()))
            .collect();
        let log = Arc::clone(&asked);
        let mut serving = JoinSet::new();
        serving.spawn(async move {
            let mut answering = JoinSet::new();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                answering.spawn(one(
                    stream,
                    sessions.clone(),
                    Arc::clone(&log),
                    opened.clone(),
                    Arc::clone(&ways),
                ));
            }
        });
        Self {
            at,
            asked,
            sockets,
            serving,
        }
    }

    /// The next socket opened, once its tools were listed.
    async fn socket(&mut self) -> There {
        let mut there = tokio::time::timeout(SOON, self.sockets.recv())
            .await
            .unwrap()
            .unwrap();
        let version = json!({ "protocolVersion": "2025-11-25" });
        there.say(0, "initialize", version).await;
        let begun = there.hears().await;
        assert_eq!(
            begun.pointer("/result/protocolVersion"),
            Some(&json!("2025-11-25"))
        );
        there.say(1, "tools/list", json!({})).await;
        let listed = there.hears().await;
        assert_eq!(listed.pointer("/result/tools/0/name"), Some(&json!("do")));
        there
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    async fn was_asked(&self, what: &str) {
        for _ in 0..250 {
            if self.asked().iter().any(|one| one.starts_with(what)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("it wasn't asked {what}, but {:?}", self.asked());
    }
}

/// Serves one connection: a socket, or one request and its answer.
async fn one(
    mut stream: TcpStream,
    sessions: Vec<(String, Value)>,
    asked: Asked,
    opened: mpsc::UnboundedSender<There>,
    ways: Arc<Ways>,
) {
    let mut seen = vec![0; 16 << 10];
    let (head, at) = loop {
        let count = stream.peek(&mut seen).await.unwrap_or(0);
        if count == 0 {
            return;
        }
        if let Some(at) = seen[..count]
            .windows(4)
            .position(|four| four == b"\r\n\r\n".as_slice())
        {
            let at = at + 4;
            break (String::from_utf8_lossy(&seen[..at]).into_owned(), at);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let mut words = head.split(' ');
    let (method, path) = (words.next().unwrap(), words.next().unwrap());
    if path.starts_with("/api/experimental/client-mcp?name=bazhen&location[directory]=/") {
        let socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let _ = opened.send(There(socket));
        return;
    }
    let length = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut request = vec![0; at + length];
    if stream.read_exact(&mut request).await.is_err() {
        return;
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let (status, body) =
        if let Some((_, folder)) = path.split_once("/api/location?location[directory]=") {
            let taken = ways.fixed.unwrap_or(folder);
            ("200 OK", json!({ "directory": taken }))
        } else if method == "GET" {
            let id = path.rsplit('/').next().unwrap();
            match sessions.iter().find(|(one, _)| one == id) {
                Some((id, more)) => {
                    let mut data = json!({ "id": id });
                    data.as_object_mut()
                        .unwrap()
                        .extend(more.as_object().unwrap().clone());
                    if let Some(after) = more["after"].as_u64() {
                        let now = ways.held.fetch_add(1, Ordering::SeqCst) + 1;
                        ways.most.fetch_max(now, Ordering::SeqCst);
                        // The asker closes it when it gives up.
                        let gone = stream.read(&mut seen);
                        let _ = tokio::time::timeout(Duration::from_millis(after), gone).await;
                        ways.held.fetch_sub(1, Ordering::SeqCst);
                    }
                    ("200 OK", json!({ "data": data }))
                }
                None => ("404 Not Found", json!({})),
            }
        } else {
            let body = request.split("\r\n\r\n").nth(1).unwrap_or_default();
            asked
                .lock()
                .unwrap()
                .push(format!("{method} {path} {body}"));
            let less = |left: usize| left.checked_sub(1);
            match ways
                .refuses
                .try_update(Ordering::SeqCst, Ordering::SeqCst, less)
            {
                Ok(_) => ("500 No", json!({})),
                Err(_) => ("200 OK", json!({})),
            }
        };
    let body = body.to_string();
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(answer.as_bytes()).await;
}

/// The server's side of a socket.
struct There(WebSocketStream<TcpStream>);

impl There {
    async fn say(&mut self, id: u64, method: &str, params: Value) {
        let said = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.0.send(Message::text(said.to_string())).await.unwrap();
    }

    async fn call(&mut self, id: u64, session: &str, words: &str) {
        let meta = json!({ "ai.opencode/sessionID": session });
        let params = json!({ "name": "do", "arguments": { "words": words }, "_meta": meta });
        self.say(id, "tools/call", params).await;
    }

    async fn hears(&mut self) -> Value {
        loop {
            let next = tokio::time::timeout(SOON, self.0.next()).await.unwrap();
            if let Message::Text(text) = next.expect("the socket ended").unwrap() {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }

    /// The words of the next answer to a call, and which it answers.
    async fn told(&mut self) -> (u64, String) {
        let said = self.hears().await;
        let words = said.pointer("/result/content/0/text").unwrap();
        (
            said["id"].as_u64().unwrap(),
            words.as_str().unwrap().to_owned(),
        )
    }

    async fn asks(&mut self, session: &str) -> String {
        self.call(7, session, "x").await;
        self.told().await.1
    }
}

/// Does nothing but say whose call it was, once it is let.
#[derive(Default)]
struct Says {
    done: Mutex<Vec<String>>,
    /// Whether each call is held until it is let go of.
    holds: bool,
    go: Notify,
}

impl Lender for Says {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool {
            name: "do",
            description: "does",
            arguments: json!({ "type": "object" }),
        }]
    }

    fn words<'a>(&'a self, _agent: &'a AgentId) -> Later<'a, Result<String, String>> {
        Box::pin(async { Ok("there are tools".to_owned()) })
    }

    fn call<'a>(
        &'a self,
        agent: &'a AgentId,
        _tool: &'a str,
        arguments: Map<String, Value>,
    ) -> Later<'a, Told> {
        Box::pin(async move {
            let words = arguments["words"].as_str().unwrap_or_default();
            self.done.lock().unwrap().push(words.to_owned());
            if self.holds {
                self.go.notified().await;
            }
            Told::done(format!("done for {agent}"))
        })
    }
}

/// The lending, until this is dropped.
struct Lending {
    lent: Lent,
    says: Arc<Says>,
    stop: CancellationToken,
    following: JoinSet<()>,
}

impl Lending {
    fn new(says: Says) -> Self {
        Self::within(says, TIMES)
    }

    fn within(says: Says, times: Times) -> Self {
        let (lent, says, stop) = (Lent::default(), Arc::new(says), CancellationToken::new());
        let lender = Arc::clone(&says) as Arc<dyn Lender>;
        let mut following = JoinSet::new();
        following.spawn(follow_within(lent.clone(), lender, stop.clone(), times));
        Self {
            lent,
            says,
            stop,
            following,
        }
    }

    fn put(&self, n: u8, session: &str, at: SocketAddr) {
        self.put_in("/work", n, session, at);
    }

    fn put_in(&self, folder: &str, n: u8, session: &str, at: SocketAddr) {
        let place = Place {
            session: session.to_owned(),
            at,
            folder: folder.to_owned(),
        };
        self.lent.put(&agent(n), Some(place));
    }

    fn done(&self) -> Vec<String> {
        self.says.done.lock().unwrap().clone()
    }

    /// Until `count` calls were passed on.
    async fn did(&self, count: usize) {
        for _ in 0..500 {
            if self.done().len() == count {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{count} calls weren't passed on, but {:?}", self.done());
    }
}

#[test]
fn does_a_call_for_the_agent_whose_session_made_it_or_began_the_one_that_did_and_for_no_other() {
    run(async {
        let mut far = Box_::with(&[
            ("ses_a", json!({})),
            ("ses_b", json!({})),
            ("ses_child", json!({ "parentID": "ses_a" })),
            ("ses_grandchild", json!({ "parentID": "ses_child" })),
            ("ses_fork", json!({ "fork": { "sessionID": "ses_a" } })),
            ("ses_other", json!({})),
        ])
        .await;
        let lending = Lending::new(Says::default());
        lending.put(1, "ses_a", far.at);
        lending.put(2, "ses_b", far.at);
        let mut there = far.socket().await;
        for (session, by) in [
            ("ses_a", 1),
            ("ses_b", 2),
            ("ses_grandchild", 1),
            ("ses_child", 1),
            ("ses_grandchild", 1),
        ] {
            assert_eq!(
                there.asks(session).await,
                format!("done for {}", agent(by)),
                "{session}"
            );
        }
        let done = lending.done().len();
        for session in ["ses_fork", "ses_other", "ses_none", "../ses_a", ""] {
            assert_eq!(there.asks(session).await, STRANGER, "{session}");
        }
        there
            .say(9, "tools/call", json!({ "name": "do", "arguments": {} }))
            .await;
        assert_eq!(there.told().await, (9, STRANGER.to_owned()));
        assert_eq!(lending.done().len(), done, "one of these was done");
    });
}

#[test]
fn says_nothing_to_a_server_that_has_no_session_of_an_agent() {
    run(async {
        let mut other = Box_::with(&[("ses_other", json!({}))]).await;
        let lending = Lending::new(Says::default());
        lending.put(1, "ses_a", other.at);
        let opened = tokio::time::timeout(Duration::from_secs(3), other.sockets.recv()).await;
        assert!(opened.is_err(), "a socket was opened there");
        assert_eq!(other.asked(), Vec::<String>::new());
    });
}

#[test]
fn opens_a_cut_socket_again_and_none_where_another_server_took_the_port() {
    run(async {
        let mut far = Box_::with(&[("ses_a", json!({}))]).await;
        let lending = Lending::new(Says::default());
        lending.put(1, "ses_a", far.at);
        drop(far.socket().await);
        let mut there = far.socket().await;
        assert_eq!(there.asks("ses_a").await, format!("done for {}", agent(1)));

        let at = far.at;
        far.serving.shutdown().await;
        drop((there, far.sockets));
        let listener = loop {
            match TcpListener::bind(at).await {
                Ok(listener) => break listener,
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        let mut other = Box_::on(listener, &[("ses_other", json!({}))], Arc::default());
        let opened = tokio::time::timeout(Duration::from_secs(5), other.sockets.recv()).await;
        assert!(opened.is_err(), "a socket was opened to another server");
        assert_eq!(lending.done(), ["x"]);
    });
}

#[test]
fn refuses_the_session_of_an_agent_that_is_on_another_server() {
    run(async {
        // A copy, which has the same sessions.
        let mut one = Box_::with(&[("ses_a", json!({})), ("ses_b", json!({}))]).await;
        let mut copy = Box_::with(&[("ses_a", json!({})), ("ses_b", json!({}))]).await;
        let lending = Lending::new(Says::default());
        lending.put(1, "ses_a", one.at);
        lending.put(2, "ses_b", copy.at);
        let (mut here, mut there) = (one.socket().await, copy.socket().await);
        assert_eq!(here.asks("ses_a").await, format!("done for {}", agent(1)));
        assert_eq!(there.asks("ses_a").await, STRANGER);
        assert_eq!(here.asks("ses_b").await, STRANGER);
        assert_eq!(lending.done().len(), 1);
    });
}

#[test]
fn has_two_calls_of_an_agent_run_and_four_wait_and_none_of_that_hold_up_another_agent() {
    run(async {
        let mut far = Box_::with(&[("ses_a", json!({})), ("ses_b", json!({}))]).await;
        let lending = Lending::new(Says {
            holds: true,
            ..Says::default()
        });
        lending.put(1, "ses_a", far.at);
        lending.put(2, "ses_b", far.at);
        let mut there = far.socket().await;
        let most = u64::try_from(AT_ONCE + WAITING).unwrap();
        for id in 100..=100 + most {
            there.call(id, "ses_a", "a").await;
        }
        assert_eq!(there.told().await.1, TOO_MANY);
        lending.did(AT_ONCE).await;
        there.call(200, "ses_b", "b").await;
        lending.did(AT_ONCE + 1).await;
        assert_eq!(lending.done(), ["a", "a", "b"]);
        // Ended meanwhile: those that wait are not done any more, and those that run are.
        lending.lent.ended(&agent(1));
        lending.says.go.notify_waiters();
        let mut told = Vec::new();
        for _ in 0..=most {
            told.push(there.told().await.1);
        }
        told.sort_unstable();
        let done = [1, 1, 2].map(|n| format!("done for {}", agent(n)));
        let refused = std::iter::repeat_n(STRANGER.to_owned(), WAITING);
        let expected: Vec<String> = refused.chain(done).collect();
        assert_eq!(told, expected);
        assert_eq!(lending.done(), ["a", "a", "b"]);
    });
}

#[test]
fn ends_the_calls_under_way_and_takes_no_other_when_the_daemon_stops() {
    run(async {
        let mut far = Box_::with(&[("ses_a", json!({}))]).await;
        let mut lending = Lending::new(Says {
            holds: true,
            ..Says::default()
        });
        lending.put(1, "ses_a", far.at);
        let mut there = far.socket().await;
        there.call(1, "ses_a", "before").await;
        lending.did(1).await;
        lending.stop.cancel();
        tokio::time::sleep(Duration::from_millis(200)).await;
        there.call(2, "ses_a", "after").await;
        assert_eq!(there.told().await, (2, STOPPING.to_owned()));
        lending.says.go.notify_waiters();
        assert_eq!(there.told().await, (1, format!("done for {}", agent(1))));
        let ended = tokio::time::timeout(SOON, lending.following.join_next()).await;
        ended.unwrap().unwrap().unwrap();
        assert_eq!(*lending.says.done.lock().unwrap(), ["before"]);
    });
}

#[test]
fn tells_each_session_of_the_tools_once_they_can_be_called_and_takes_the_words_out_at_its_end() {
    run(async {
        let mut far = Box_::with(&[("ses_a", json!({})), ("ses_b", json!({}))]).await;
        let lending = Lending::new(Says::default());
        lending.put(1, "ses_a", far.at);
        let _there = far.socket().await;
        assert_eq!(far.asked(), Vec::<String>::new(), "it was told too soon");
        assert!(lending.lent.waits(&agent(1)).is_some());
        let entry =
            |id: &str| format!("/api/experimental/session/{id}/instructions/entries/bazhen");
        far.was_asked(&format!(
            r#"PUT {} {{"value":"there are tools"}}"#,
            entry("ses_a")
        ))
        .await;
        // One more, on the socket that is there.
        lending.put(2, "ses_b", far.at);
        far.was_asked(&format!("PUT {}", entry("ses_b"))).await;
        for n in [1, 2] {
            while lending.lent.waits(&agent(n)).is_some() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        lending.lent.ended(&agent(1));
        far.was_asked(&format!("DELETE {}", entry("ses_a"))).await;
        assert_eq!(far.asked().len(), 3, "{:?}", far.asked());
        // Started again, while the other has kept the socket open.
        lending.put(1, "ses_a", far.at);
        let again = async {
            while far.asked().len() < 4 || lending.lent.waits(&agent(1)).is_some() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let told = tokio::time::timeout(Duration::from_secs(5), again).await;
        assert!(told.is_ok(), "it wasn't told again: {:?}", far.asked());
    });
}

#[test]
fn does_a_call_on_any_socket_of_a_server_whatever_folder_its_agent_is_in() {
    run(async {
        let mut far = Box_::with(&[("ses_a", json!({})), ("ses_b", json!({}))]).await;
        let lending = Lending::new(Says::default());
        lending.put(1, "ses_a", far.at);
        let mut first = far.socket().await;
        lending.put_in("/other", 2, "ses_b", far.at);
        let mut second = far.socket().await;
        for there in [&mut first, &mut second] {
            for (session, by) in [("ses_a", 1), ("ses_b", 2)] {
                assert_eq!(there.asks(session).await, format!("done for {}", agent(by)));
            }
        }
    });
}

#[test]
fn opens_no_socket_for_a_folder_that_another_is_named_for_and_tells_no_agent_in_it() {
    run(async {
        let ways = Ways {
            fixed: Some("/work"),
            ..Ways::default()
        };
        let sessions = [("ses_a", json!({})), ("ses_b", json!({}))];
        let (mut far, _) = Box_::which(&sessions, ways).await;
        let lending = Lending::new(Says::default());
        lending.put(1, "ses_a", far.at);
        let mut there = far.socket().await;
        lending.put_in("/other", 2, "ses_b", far.at);
        let opened = tokio::time::timeout(Duration::from_secs(3), far.sockets.recv()).await;
        assert!(opened.is_err(), "a socket was opened in the other's place");
        assert_eq!(there.asks("ses_a").await, format!("done for {}", agent(1)));
        let asked = far.asked();
        assert!(asked.iter().all(|one| !one.contains("ses_b")), "{asked:?}");
    });
}

#[test]
fn never_does_a_call_whose_session_was_not_placed_in_its_time() {
    run(async {
        let child = json!({ "parentID": "ses_a", "after": 900 });
        let mut far = Box_::with(&[("ses_a", json!({})), ("ses_child", child)]).await;
        let call = Duration::from_millis(400);
        let lending = Lending::within(Says::default(), Times { call, ..TIMES });
        lending.put(1, "ses_a", far.at);
        let mut there = far.socket().await;
        assert_eq!(there.asks("ses_child").await, UNTOLD);
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(lending.done(), Vec::<String>::new());
    });
}

#[test]
fn says_of_a_call_that_takes_too_long_that_it_may_have_been_done() {
    run(async {
        let mut far = Box_::with(&[("ses_a", json!({}))]).await;
        let says = Says {
            holds: true,
            ..Says::default()
        };
        let call = Duration::from_millis(400);
        let lending = Lending::within(says, Times { call, ..TIMES });
        lending.put(1, "ses_a", far.at);
        let mut there = far.socket().await;
        assert_eq!(there.asks("ses_a").await, LATE);
        assert_eq!(lending.done(), ["x"]);
    });
}

#[test]
fn asks_a_server_only_so_much_at_once_however_often_it_cuts_the_socket() {
    run(async {
        let child = json!({ "parentID": "ses_a", "after": 60_000 });
        let sessions = [("ses_a", json!({})), ("ses_child", child)];
        let (mut far, ways) = Box_::which(&sessions, Ways::default()).await;
        let call = Duration::from_millis(2_500);
        let lending = Lending::within(Says::default(), Times { call, ..TIMES });
        lending.put(1, "ses_a", far.at);
        let mut there = far.socket().await;
        for id in 0..8 {
            there.call(id, "ses_child", "x").await;
        }
        while ways.held.load(Ordering::SeqCst) < ASKED_AT_ONCE {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        drop(there);
        // Opened again only once those are over, as they are asked still.
        let mut there = far.socket().await;
        for id in 0..8 {
            there.call(id, "ses_child", "x").await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(ways.most.load(Ordering::SeqCst), ASKED_AT_ONCE);
    });
}

#[test]
fn ends_a_socket_on_a_message_that_is_too_long_and_opens_another() {
    run(async {
        let mut far = Box_::with(&[("ses_a", json!({}))]).await;
        let lending = Lending::new(Says::default());
        lending.put(1, "ses_a", far.at);
        let mut there = far.socket().await;
        // It may be ended before all of it is written.
        let _ = there.0.send(Message::text("x".repeat(MESSAGE + 1))).await;
        let mut there = far.socket().await;
        assert_eq!(there.asks("ses_a").await, format!("done for {}", agent(1)));
        assert_eq!(lending.done(), ["x"]);
    });
}

#[test]
fn opens_another_socket_where_nothing_is_heard_on_one() {
    run(async {
        let mut far = Box_::with(&[("ses_a", json!({}))]).await;
        let times = Times {
            ping: Duration::from_millis(100),
            silence: Duration::from_millis(500),
            ..TIMES
        };
        let lending = Lending::within(Says::default(), times);
        lending.put(1, "ses_a", far.at);
        // Kept open and never read, so no ping is answered.
        let _silent = far.socket().await;
        let mut there = far.socket().await;
        // This one answers them, while it is read.
        for _ in 0..10 {
            let next = tokio::time::timeout(SOON, there.0.next()).await.unwrap();
            assert!(matches!(next, Some(Ok(Message::Ping(_)))), "it was ended");
        }
        assert_eq!(there.asks("ses_a").await, format!("done for {}", agent(1)));
    });
}

#[test]
fn tells_a_session_again_whose_server_refused_the_words_and_holds_no_message_for_that() {
    run(async {
        let ways = Ways {
            refuses: AtomicUsize::new(1),
            ..Ways::default()
        };
        let (mut far, _) = Box_::which(&[("ses_a", json!({}))], ways).await;
        let words_again = Duration::from_millis(1_500);
        let times = Times {
            words_again,
            ..TIMES
        };
        let lending = Lending::within(Says::default(), times);
        lending.put(1, "ses_a", far.at);
        let _there = far.socket().await;
        far.was_asked("PUT ").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(lending.lent.waits(&agent(1)), None);
        assert_eq!(far.asked().len(), 1);
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        assert_eq!(far.asked().len(), 2, "{:?}", far.asked());
    });
}

#[test]
fn remembers_which_session_began_another_of_only_so_many() {
    run(async {
        let child = json!({ "parentID": "ses_a" });
        let far = Box_::with(&[("ses_a", json!({})), ("ses_child", child)]).await;
        let (lent, lender) = (Lent::default(), Arc::new(Says::default()));
        let place = Place {
            session: "ses_a".to_owned(),
            at: far.at,
            folder: "/work".to_owned(),
        };
        lent.put(&agent(1), Some(place));
        let server = Server::new(far.at, lent, lender, TIMES);
        for n in 0..ABOVE {
            let one = (format!("ses_{n}"), "ses_a".to_owned());
            server.above.lock().unwrap().extend([one]);
        }
        let by = tokio::time::Instant::now() + SOON;
        let found = server.root("ses_child", by).await.unwrap();
        assert_eq!(found.as_deref(), Some("ses_a"));
        assert_eq!(server.above.lock().unwrap().len(), 1);
    });
}
