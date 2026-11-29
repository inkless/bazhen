use std::sync::Mutex as StdMutex;

use bazhen_harness::{ChannelError, HarnessDeps, compiled};
use serde_json::{Value, json};

use super::*;
use crate::agents::tests::{Setup, setup_with};
use crate::routes::Stop;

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

    fn notify<'a>(
        &'a self,
        _method: &'a str,
        _params: Value,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        Box::pin(std::future::ready(Ok(())))
    }
}

#[test]
fn says_in_its_codex_block_which_app_server_shook_hands_and_which_cli_the_agents_run() {
    let home = "/home/u";
    let served = compiled(HarnessDeps {
        new_session_id: Box::new(|| "session-1".to_owned()),
        hook_command: "exec '/state/hook/bazhen-hook'".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: home.to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        now_ms: Box::new(|| 0),
        daemon_socket: "/run/b.sock".to_owned(),
        real_path: Arc::new(|path| Some(path.to_owned())),
    });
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
            }),
            vec![version()]
        )
    );
}

#[test]
fn says_notifications_are_on_only_where_asked_for_and_a_notifier_was_found_naming_it_either_way() {
    let found = Some(Path::new("/usr/bin/notify-send"));
    let said = |asked, notifier| {
        let Notifications { desktop, notifier } = notifications(asked, notifier);
        (desktop, notifier)
    };
    assert_eq!(
        [said(true, found), said(false, found), said(true, None)],
        [
            (true, Some("/usr/bin/notify-send".to_owned())),
            (false, Some("/usr/bin/notify-send".to_owned())),
            (false, None),
        ]
    );
}
