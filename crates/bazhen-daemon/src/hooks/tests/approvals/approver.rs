//! The approver asked before the human, played by a stand-in script: its yes or no answers the
//! request, once and only the one it was asked of, and whatever else it does leaves the request to
//! the human.

use std::path::PathBuf;

use bazhen_protocol::programs::APPROVER;
use bazhen_store::AttentionView;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::attention::Inbox;
use crate::config::NamedPrograms;
use crate::programs::{Programs, World};

const YES: &str = "#!/bin/sh\necho yes\necho it only reads\n";

impl Fixture {
    /// Has a phone confirm `text` as the approver, which a run may take `seconds` over, and switch
    /// it on.
    async fn approver(&mut self, text: &str, seconds: u32) {
        let programs = Programs::new(
            NamedPrograms::default(),
            World {
                home: self.dir.path().join("home"),
                config: None,
                folder: self.dir.path().join("programs"),
                uid: rustix::process::getuid().as_raw(),
                env: [("PATH".into(), "/usr/bin:/bin".into())].into(),
                origin: None,
                asked: None,
                tracker: TaskTracker::new(),
                stop: CancellationToken::new(),
            },
        );
        self.shared = self.shared.clone().with_programs(programs);
        self.confirmed(text, seconds).await;
        self.switched(true).await;
    }

    /// Has a phone confirm `text` as the approver.
    async fn confirmed(&self, text: &str, seconds: u32) {
        let confirmed = Confirmation {
            name: APPROVER.to_owned(),
            file: "~/bin/approver".to_owned(),
            time_limit_seconds: seconds,
            sha256: crate::devices::sha256_hex(text),
            text: text.to_owned(),
        };
        let phone = phone(&self.shared.store).await;
        self.shared
            .store
            .run(move |store| store.confirm_program(&confirmed, &phone))
            .await
            .unwrap()
            .unwrap();
    }

    async fn switched(&self, on: bool) {
        let phone = phone(&self.shared.store).await;
        self.shared
            .store
            .run(move |store| store.switch_approver(on.then_some(&phone)))
            .await
            .unwrap()
            .unwrap();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A script that says it was asked in the file `asked`, waits for the file `go`, then does
    /// `then`.
    fn waits(&self, then: &str) -> String {
        let (asked, go) = (self.file("asked"), self.file("go"));
        format!(
            "#!/bin/sh\ncat > '{0}.part'; mv '{0}.part' '{0}'\nwhile [ ! -e '{1}' ]; do sleep \
             0.02; done\n{then}\n",
            asked.display(),
            go.display()
        )
    }

    async fn until_asked(&self) {
        assert!(until(|| self.file("asked").exists()).await, "never asked");
    }

    fn go(&self) {
        std::fs::write(self.file("go"), "").unwrap();
    }

    fn failures(&self) -> Vec<String> {
        let reader = self.shared.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        events
            .iter()
            .filter(|event| event.kind == "notice.opened")
            .map(|event| serde_json::from_str::<Value>(&event.payload).unwrap())
            .filter(|notice| notice["kind"] == "program_failed")
            .map(|notice| notice["summary"].as_str().unwrap().to_owned())
            .collect()
    }
}

async fn phone(store: &Writer) -> bazhen_protocol::ids::DeviceId {
    let phone = NewDevice {
        name: "Phone".to_owned(),
        token_hash: bazhen_store::mint_attention().unwrap().to_string(),
        secure: true,
        origin: "https://h".to_owned(),
        address: None,
        forwarded: false,
    };
    let paired = store.run(move |store| store.pair_device(&phone)).await;
    paired.unwrap().unwrap().device_id
}

/// Asks the permission request `payload` on a task of its own.
fn asking(f: &Fixture, payload: &Value) -> JoinHandle<Response> {
    let shared = f.shared.clone();
    let hook = f.request(HOOK_PROTOCOL_VERSION, "PermissionRequest", payload);
    TaskTracker::new().spawn(async move {
        let (peer, at) = (Some(its_tui()), Instant::now());
        taken(&shared, hook, None, peer, Connection::default(), at).await
    })
}

fn to_run(command: &str) -> Value {
    event(call(command, None), "PermissionRequest", None)
}

/// The one item open by the deadline, held for the human.
async fn opens(f: &Fixture) -> AttentionId {
    let approvals = &f.shared.hooks.approvals;
    let opened = until(|| open_items(f).first().is_some_and(|id| approvals.held(id))).await;
    assert!(opened, "no item opened: {:?}", f.since_launch());
    open_items(f).remove(0)
}

#[test]
fn answers_a_request_as_the_script_says_and_records_why_as_the_approvers() {
    let no = "#!/bin/sh\necho no\necho it wipes the disk\n";
    let answers = [YES, no].map(|script| {
        let mut f = fixture();
        let said = runtime().block_on(async {
            f.approver(script, 10).await;
            reply(asking(&f, &to_run("ls"))).await
        });
        let reader = f.shared.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        let by: Vec<_> = events
            .iter()
            .filter(|event| event.kind == "attention.answered")
            .map(|event| event.actor.clone())
            .collect();
        let decision: Value = serde_json::from_str(&said.unwrap().1).unwrap();
        (
            decision["hookSpecificOutput"]["decision"].clone(),
            f.of("attention.answered"),
            by,
            f.of("attention.opened").len(),
        )
    });
    let by = || vec!["approver".to_owned()];
    assert_eq!(
        answers,
        [
            (
                json!({ "behavior": "allow" }),
                vec![json!({ "decision": "allow", "because": "it only reads" })],
                by(),
                1
            ),
            (
                json!({
                    "behavior": "deny",
                    "message": "The automatic approver refused this: it wipes the disk",
                }),
                vec![json!({
                    "decision": "deny", "reasonGiven": true, "because": "it wipes the disk",
                })],
                by(),
                1
            )
        ]
    );
}

#[test]
fn leaves_a_request_to_the_human_unless_the_script_says_yes_or_no_and_why() {
    let cases = [
        ("echo pass; echo not mine", None),
        ("echo pass", None),
        ("echo yes", Some("what it printed isn't an answer")),
        ("echo no; echo", Some("what it printed isn't an answer")),
        (
            "echo yes, it reads",
            Some("what it printed isn't an answer"),
        ),
        (
            "echo yes; echo it reads; echo no",
            Some("what it printed isn't an answer"),
        ),
        (
            "echo I would say; echo yes",
            Some("what it printed isn't an answer"),
        ),
        ("true", Some("what it printed isn't an answer")),
        ("echo yes; echo it reads; exit 3", Some("it exited with 3")),
        (
            "echo yes; echo it reads; exec sleep 60",
            Some("it didn't end within 1 seconds"),
        ),
    ];
    for (does, failed) in cases {
        let mut f = fixture();
        let answered = runtime().block_on(async {
            f.approver(&format!("#!/bin/sh\n{does}\n"), 1).await;
            let held = asking(&f, &to_run("ls"));
            let id = opens(&f).await;
            flushed(&f).await;
            answered(&f, id.as_str(), "k", "deny").await;
            behavior(reply(held).await)
        });
        let failures = f.failures();
        assert_eq!(answered.as_deref(), Some("deny"), "{does}");
        match failed {
            None => assert_eq!(failures, Vec::<String>::new(), "{does}"),
            Some(how) => assert!(
                matches!(&failures[..], [said] if said.contains(APPROVER) && said.contains(how)),
                "{does}: {failures:?}"
            ),
        }
    }
}

#[test]
fn asks_the_script_nothing_while_it_is_off() {
    let mut f = fixture();
    runtime().block_on(async {
        f.approver(&f.waits("echo yes; echo x"), 10).await;
        f.switched(false).await;
        let (held, _) = asked(&f, to_run("ls")).await;
        held.abort();
    });
    assert!(!f.file("asked").exists());
}

#[test]
fn drops_an_answer_once_the_switch_was_touched_or_another_script_confirmed() {
    let touched: [fn(&Fixture) -> std::pin::Pin<Box<dyn Future<Output = ()> + '_>>; 3] = [
        |f| Box::pin(f.switched(false)),
        |f| {
            Box::pin(async {
                f.switched(false).await;
                f.switched(true).await;
            })
        },
        |f| Box::pin(f.confirmed(YES, 10)),
    ];
    for touch in touched {
        let mut f = fixture();
        let told = runtime().block_on(async {
            f.approver(&f.waits("echo no; echo it wipes"), 10).await;
            let held = asking(&f, &to_run("ls"));
            f.until_asked().await;
            touch(&f).await;
            f.go();
            let id = opens(&f).await;
            answered(&f, id.as_str(), "k", "allow").await;
            behavior(reply(held).await)
        });
        assert_eq!(told.as_deref(), Some("allow"));
        assert_eq!(f.failures(), Vec::<String>::new());
    }
}

#[test]
fn opens_nothing_once_the_terminal_answered_while_the_script_hung_to_its_limit() {
    let mut f = fixture();
    runtime().block_on(async {
        f.approver(&f.waits(""), 1).await;
        let started = event(call("ls", None), "PreToolUse", Some("toolu_1"));
        posted(&f, "PreToolUse", &started).await;
        let held = asking(&f, &to_run("ls"));
        f.until_asked().await;
        let ran = event(call("ls", None), "PostToolUse", Some("toolu_1"));
        posted(&f, "PostToolUse", &ran).await;
        assert_eq!(behavior(reply(held).await), None);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        flushed(&f).await;
    });
    assert_eq!(f.of("attention.opened"), Vec::<Value>::new());
    assert_eq!(f.failures(), Vec::<String>::new());
}

#[test]
fn opens_nothing_once_the_hook_went_the_agent_closed_or_the_daemon_stops() {
    let ends: [fn(&Fixture, &JoinHandle<Response>); 2] = [
        |_, held| held.abort(),
        |f, _| f.shared.stop.token().cancel(),
    ];
    let opened = |f: &Fixture| f.of("attention.opened").len();
    for end in ends {
        let mut f = fixture();
        runtime().block_on(async {
            f.approver(&f.waits("echo yes; echo x"), 10).await;
            let held = asking(&f, &to_run("ls"));
            f.until_asked().await;
            end(&f, &held);
            tokio::task::yield_now().await;
            f.go();
            tokio::time::sleep(Duration::from_millis(300)).await;
            flushed(&f).await;
        });
        assert_eq!(opened(&f), 0);
    }
    let mut f = fixture();
    let told = runtime().block_on(async {
        f.approver(&f.waits("echo yes; echo x"), 10).await;
        let held = asking(&f, &to_run("ls"));
        f.until_asked().await;
        f.set_state_now("closed").await;
        f.go();
        behavior(reply(held).await)
    });
    assert_eq!((told, opened(&f)), (None, 0));
}

#[test]
fn answers_each_of_two_requests_with_its_own_answer_though_the_later_comes_first() {
    let mut f = fixture();
    let (second, first) = runtime().block_on(async {
        let (asked, go) = (f.file("asked"), f.file("go"));
        let script = format!(
            "#!/bin/sh\ncase \"$(cat)\" in\n*slow*) touch '{}'; while [ ! -e '{}' ]; do sleep \
             0.02; done; echo no; echo slow;;\n*) echo yes; echo quick;;\nesac\n",
            asked.display(),
            go.display()
        );
        f.approver(&script, 10).await;
        let first = asking(&f, &to_run("slow"));
        f.until_asked().await;
        let second = behavior(reply(asking(&f, &to_run("quick"))).await);
        assert!(!first.is_finished());
        f.go();
        (second, behavior(reply(first).await))
    });
    assert_eq!(
        (second.as_deref(), first.as_deref()),
        (Some("allow"), Some("deny"))
    );
    let summaries: Vec<_> = f
        .of("attention.opened")
        .iter()
        .map(|item| item["detail"]["command"].clone())
        .collect();
    let whys: Vec<_> = f
        .of("attention.answered")
        .iter()
        .map(|answer| answer["because"].clone())
        .collect();
    assert_eq!(
        (summaries, whys),
        (
            vec![json!("quick"), json!("slow")],
            vec![json!("quick"), json!("slow")]
        )
    );
}

#[test]
fn starts_the_humans_time_as_the_item_opens_and_not_as_the_script_is_asked() {
    let mut f = fixture();
    f.asks(r#"["me for 1m", "no"]"#);
    let (inbox, left) = runtime().block_on(async {
        f.approver(&f.waits("echo pass"), 10).await;
        let held = asking(&f, &to_run("ls"));
        f.until_asked().await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        f.go();
        let id = opens(&f).await;
        let inbox = Inbox(
            Arc::clone(&f.shared.hooks.approvals),
            f.shared.store.kinds(),
        );
        let at: jiff::Timestamp = inbox.refuses_at(&id).unwrap().parse().unwrap();
        held.abort();
        (inbox, at.duration_since(jiff::Timestamp::now()))
    });
    drop(inbox);
    assert!(left.as_secs() >= 58, "{left:?}");
}

#[test]
fn gives_the_script_what_the_request_asks_and_who_asks_it() {
    let mut f = fixture();
    let given = runtime().block_on(async {
        f.approver(&f.waits("echo yes; echo x"), 10).await;
        f.go();
        let mut fetch = event(call("", None), "PermissionRequest", None);
        fetch["tool_name"] = json!("WebFetch");
        fetch["tool_input"] = json!({ "url": "https://example.com", "prompt": "é".repeat(5000) });
        fetch["cwd"] = json!("/w");
        reply(asking(&f, &fetch)).await;
        let fetch = std::fs::read(f.file("asked")).unwrap();
        reply(asking(&f, &to_run("ls"))).await;
        [fetch, std::fs::read(f.file("asked")).unwrap()]
    });
    let [mut fetch, run] = given.map(|text| serde_json::from_slice::<Value>(&text).unwrap());
    let input = fetch["input"].take();
    let input = input.as_str().unwrap();
    assert!(input.starts_with(r#"{"prompt":"éé"#), "{input}");
    assert_eq!(input.encode_utf16().count(), 4096);
    assert_eq!(
        fetch,
        json!({
            "project": "repo", "lastNote": null, "tool": "WebFetch", "command": null,
            "path": null, "cwd": "/w", "files": null, "input": null, "cut": ["input"],
        })
    );
    assert_eq!(
        (&run["command"], &run["input"]),
        (&json!("ls"), &Value::Null)
    );
}
