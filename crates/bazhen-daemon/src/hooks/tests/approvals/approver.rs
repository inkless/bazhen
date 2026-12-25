//! The approver asked before the human, played by a stand-in script: its yes or no answers the
//! request, once and only the one it was asked of, and whatever else it does leaves the request to
//! the human.

use std::path::PathBuf;

use bazhen_protocol::names::{LauncherName, ModelName};
use bazhen_protocol::programs::APPROVER;
use bazhen_store::AttentionView;

use super::*;
use crate::approver::Own;
use crate::approver::tests::{confirmed, programs, put_on, stopped, switched};
use crate::attention::Inbox;
use crate::commands::Commands;
use crate::config::{ApproverSettings, NamedProgram, NamedPrograms};
use crate::launchers::Launchers;

const YES: &str = "#!/bin/sh\necho yes\necho it only reads\n";

impl Fixture {
    /// Has a phone confirm `text` as the approver, which a run may take `seconds` over, and switch
    /// it on.
    async fn approver(&mut self, text: &str, seconds: u32) {
        self.shared = put_on(&self.shared, self.dir.path(), text, seconds).await;
    }

    async fn confirmed(&self, text: &str, seconds: u32) {
        confirmed(&self.shared.store, text, seconds).await;
    }

    async fn switched(&self, on: bool) {
        switched(&self.shared.store, on).await;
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
        (
            "echo yes; echo it reads; head -c 70000 /dev/zero | tr '\\0' '\\n'; echo no",
            Some("what it printed isn't an answer"),
        ),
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
        f.approver(&f.waits("echo pass"), 10).await;
        f.go();
        f.switched(false).await;
        let (held, _) = asked(&f, to_run("ls")).await;
        held.abort();
    });
    assert!(!f.file("asked").exists());
}

#[test]
fn drops_an_answer_once_the_switch_was_touched_or_another_script_confirmed() {
    for touch in ["off", "off and on", "another script", "the same anew"] {
        let mut f = fixture();
        let told = runtime().block_on(async {
            let script = f.waits("echo no; echo it wipes");
            f.approver(&script, 10).await;
            let held = asking(&f, &to_run("ls"));
            f.until_asked().await;
            match touch {
                "off" => f.switched(false).await,
                "off and on" => {
                    f.switched(false).await;
                    f.switched(true).await;
                }
                "another script" => f.confirmed(YES, 10).await,
                _ => {
                    stopped(&f.shared.store).await;
                    f.confirmed(&script, 10).await;
                }
            }
            f.go();
            until(|| held.is_finished() || !open_items(&f).is_empty()).await;
            assert!(!held.is_finished(), "{touch}: the script answered it");
            let id = opens(&f).await;
            answered(&f, id.as_str(), "k", "allow").await;
            behavior(reply(held).await)
        });
        assert_eq!(told.as_deref(), Some("allow"), "{touch}");
        assert_eq!(f.failures(), Vec::<String>::new(), "{touch}");
    }
}

#[test]
fn tells_of_no_failure_of_a_script_that_was_switched_off_since() {
    let mut f = fixture();
    runtime().block_on(async {
        f.approver(&f.waits("exit 3"), 10).await;
        let held = asking(&f, &to_run("ls"));
        f.until_asked().await;
        f.switched(false).await;
        f.go();
        opens(&f).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        flushed(&f).await;
        held.abort();
    });
    assert_eq!(f.failures(), Vec::<String>::new());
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
    let shown = r#"{"url":"https://example.com","prompt":"éé"#;
    assert!(input.starts_with(shown), "{input}");
    assert_eq!(input.encode_utf16().count(), 4096);
    assert_eq!(
        fetch,
        json!({
            "project": "", "lastNote": null, "tool": "WebFetch", "command": null,
            "path": null, "cwd": "/w", "files": null, "input": null, "cut": ["input"],
        })
    );
    assert_eq!(
        (&run["command"], &run["input"]),
        (&json!("ls"), &Value::Null)
    );
}

/// What Claude Code prints of a run that answers `result`.
fn prints(result: &str) -> String {
    let said = json!({ "is_error": false, "result": result });
    format!("cat > /dev/null; printf '%s' '{said}'")
}

/// How Bazhen's own is set up beside a stand-in `claude`.
struct Setup {
    settings: ApproverSettings,
    launchers: Launchers,
    named: NamedPrograms,
    seconds: u64,
    /// The file name of the stand-in.
    program: &'static str,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            settings: ApproverSettings::default(),
            launchers: Launchers::none(),
            named: NamedPrograms::default(),
            seconds: 10,
            program: "claude",
        }
    }
}

impl Fixture {
    /// Has Bazhen's own answer, no script being confirmed, with a `claude` that does `does`, or
    /// none at all.
    async fn own(&mut self, does: Option<&str>, setup: Setup) {
        let bin = self.file("bin");
        std::fs::create_dir_all(&bin).unwrap();
        if let Some(does) = does {
            let claude = bin.join(setup.program);
            std::fs::write(&claude, format!("#!/bin/sh\n{does}\n")).unwrap();
            let runs = std::os::unix::fs::PermissionsExt::from_mode(0o700);
            std::fs::set_permissions(&claude, runs).unwrap();
        }
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let env = [("PATH".into(), path.into())].into();
        let own = Own::new(
            self.dir.path(),
            setup.settings,
            Arc::new(setup.launchers),
            Arc::new(Commands::new(env)),
        );
        switched(&self.shared.store, true).await;
        self.shared = self
            .shared
            .clone()
            .with_programs(programs(self.dir.path(), setup.named))
            .with_own_approver(own.within(Duration::from_secs(setup.seconds)));
    }

    fn rules(&self, text: &str) {
        std::fs::create_dir_all(self.file("prompts")).unwrap();
        std::fs::write(self.file("prompts/approver.md"), text).unwrap();
    }
}

#[test]
fn asks_claude_code_by_the_rules_in_force_where_no_script_is_confirmed() {
    let answers = [None, Some("Say no to all.")].map(|rules| {
        let mut f = fixture();
        let seen = f.file("seen");
        let said = if rules.is_some() {
            "no\nit wipes"
        } else {
            "yes\nit reads"
        };
        let does = format!(
            "{{ pwd; for last; do :; done; echo \"$last\"; cat; }} > '{}'; {}",
            seen.display(),
            prints(said)
        );
        let told = runtime().block_on(async {
            f.own(Some(&does), Setup::default()).await;
            if let Some(rules) = rules {
                f.rules(rules);
            }
            behavior(reply(asking(&f, &to_run("ls -l"))).await)
        });
        let seen = std::fs::read_to_string(seen).unwrap();
        assert!(seen.starts_with("/\n"), "{seen}");
        assert!(seen.contains(rules.unwrap_or("yes, no or pass")), "{seen}");
        assert!(seen.contains(r#""command":"ls -l""#), "{seen}");
        (told, f.of("attention.answered").remove(0))
    });
    let digest = crate::devices::sha256_hex("Say no to all.");
    let theirs: String = digest.chars().take(12).collect();
    assert_eq!(
        answers,
        [
            (
                Some("allow".to_owned()),
                json!({ "decision": "allow", "because": "it reads", "rules": "bazhen" })
            ),
            (
                Some("deny".to_owned()),
                json!({
                    "decision": "deny", "reasonGiven": true, "because": "it wipes",
                    "rules": theirs,
                })
            ),
        ]
    );
}

#[test]
fn leaves_a_request_to_the_human_however_claude_code_fails_to_answer() {
    let named = |name: &str| ApproverSettings {
        launcher: LauncherName::parse(name),
        ..ApproverSettings::default()
    };
    let gateway = || Launchers::one("gateway", HarnessId::ClaudeCode, &["sh"]);
    let through = |name: &str| Setup {
        settings: named(name),
        launchers: gateway(),
        ..Setup::default()
    };
    let quick = || Setup {
        seconds: 1,
        ..Setup::default()
    };
    let refused = r#"echo '{"subtype":"success","is_error":true,"result":"Not logged in"}'"#;
    let (pass, good) = (prints("pass"), prints("yes"));
    let cases: Vec<(Option<&str>, Setup, Option<&str>)> = vec![
        (Some(&pass), quick(), None),
        (None, quick(), Some("set launcher under [approver]")),
        (
            Some("echo 'error: unknown option' >&2; exit 1"),
            quick(),
            Some("exited with 1: error: unknown option"),
        ),
        (Some(refused), quick(), Some("Not logged in")),
        (
            Some("echo '{\"is_error\":fal'"),
            quick(),
            Some("can't be read"),
        ),
        (
            Some(&good),
            quick(),
            Some("what it printed isn't an answer"),
        ),
        (
            Some("exec sleep 60"),
            quick(),
            Some("didn't answer within 1 seconds"),
        ),
        (
            Some(&good),
            through("nowhere"),
            Some("names no launcher nowhere"),
        ),
        (
            Some(&good),
            through("gateway"),
            Some("no person has started an agent through the launcher gateway"),
        ),
    ];
    for (does, setup, failed) in cases {
        let mut f = fixture();
        let told = runtime().block_on(async {
            f.own(does, setup).await;
            let held = asking(&f, &to_run("ls"));
            let id = opens(&f).await;
            flushed(&f).await;
            answered(&f, id.as_str(), "k", "deny").await;
            behavior(reply(held).await)
        });
        let failures = f.failures();
        assert_eq!(told.as_deref(), Some("deny"), "{does:?}");
        match failed {
            None => assert_eq!(failures, Vec::<String>::new(), "{does:?}"),
            Some(how) => assert!(
                matches!(&failures[..], [said] if said.contains(how)),
                "{does:?}: {failures:?}"
            ),
        }
    }
}

#[test]
fn asks_claude_code_nothing_when_the_user_s_rules_can_t_be_used() {
    let mut f = fixture();
    let does = f.waits("");
    runtime().block_on(async {
        let setup = Setup {
            seconds: 1,
            ..Setup::default()
        };
        f.own(Some(&does), setup).await;
        f.rules("");
        let held = asking(&f, &to_run("ls"));
        opens(&f).await;
        flushed(&f).await;
        held.abort();
    });
    let failures = f.failures();
    assert!(
        matches!(&failures[..], [said] if said.contains("prompts/approver.md can't be used: it is empty")),
        "{failures:?}"
    );
    assert!(!f.file("asked").exists());
}

#[test]
fn never_answers_in_place_of_a_script_that_waits_to_be_confirmed_or_was_stopped() {
    let program = NamedProgram {
        file: "~/bin/approver".to_owned(),
        time_limit_seconds: 10,
    };
    let waiting = NamedPrograms {
        named: [(APPROVER.to_owned(), Ok(program))].into(),
        problem: None,
    };
    let unread = NamedPrograms {
        named: std::collections::BTreeMap::new(),
        problem: Some("[programs] is a table".to_owned()),
    };
    for (stop, named) in [
        (false, waiting),
        (false, unread),
        (true, NamedPrograms::default()),
    ] {
        let mut f = fixture();
        let does = f.waits("");
        runtime().block_on(async {
            let setup = Setup {
                named,
                seconds: 1,
                ..Setup::default()
            };
            f.own(Some(&does), setup).await;
            if stop {
                f.confirmed(YES, 10).await;
                stopped(&f.shared.store).await;
            }
            let (held, _) = asked(&f, to_run("ls")).await;
            held.abort();
        });
        assert!(!f.file("asked").exists(), "stopped: {stop}");
        assert_eq!(f.failures(), Vec::<String>::new());
    }
}

#[test]
fn drops_claude_code_s_answer_once_a_script_is_confirmed_or_the_switch_was_touched() {
    for touch in ["script", "off"] {
        let mut f = fixture();
        let does = f.waits(&prints("yes\nit reads"));
        runtime().block_on(async {
            f.own(Some(&does), Setup::default()).await;
            let held = asking(&f, &to_run("ls"));
            f.until_asked().await;
            match touch {
                "script" => f.confirmed(YES, 10).await,
                _ => f.switched(false).await,
            }
            f.go();
            until(|| held.is_finished() || !open_items(&f).is_empty()).await;
            assert!(!held.is_finished(), "{touch}: it was answered");
            opens(&f).await;
            held.abort();
        });
        assert_eq!(f.of("attention.answered"), Vec::<Value>::new(), "{touch}");
    }
}

#[test]
fn asks_four_at_once_and_leaves_one_whose_time_runs_out_in_the_line_to_the_human_unremarked() {
    let mut f = fixture();
    let runs = f.file("runs");
    std::fs::create_dir(&runs).unwrap();
    let count = || std::fs::read_dir(&runs).unwrap().count();
    let does = format!(
        "touch '{}'/$$; while [ ! -e '{}' ]; do sleep 0.02; done; {}",
        runs.display(),
        f.file("go").display(),
        prints("pass")
    );
    runtime().block_on(async {
        f.own(
            Some(&does),
            Setup {
                seconds: 3,
                ..Setup::default()
            },
        )
        .await;
        let mut held: Vec<_> = (0..4)
            .map(|n| asking(&f, &to_run(&format!("ls {n}"))))
            .collect();
        assert!(until(|| count() == 4).await, "{} runs", count());
        tokio::time::sleep(Duration::from_millis(500)).await;
        held.push(asking(&f, &to_run("ls fifth")));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!((count(), open_items(&f).len()), (4, 0));
        f.go();
        assert!(until(|| open_items(&f).len() == 5).await);
        assert_eq!(count(), 5);
        std::fs::remove_file(f.file("go")).unwrap();
        let line = f.shared.own.clone().unwrap();
        let _turns = line.all_turns().await;
        held.push(asking(&f, &to_run("ls sixth")));
        assert!(until(|| open_items(&f).len() == 6).await);
        flushed(&f).await;
        assert_eq!(count(), 5);
        held.iter().for_each(JoinHandle::abort);
    });
    assert_eq!(f.failures(), Vec::<String>::new());
}

#[test]
fn leaves_a_request_to_the_human_when_the_rules_change_while_it_is_judged() {
    for (before, after) in [
        (None, Some("Say no to all.")),
        (Some("Say yes."), Some("Say no to all.")),
        (Some("Say yes."), Some("")),
        (Some("Say yes."), None),
    ] {
        let mut f = fixture();
        let does = f.waits(&prints("yes\nit reads"));
        runtime().block_on(async {
            f.own(Some(&does), Setup::default()).await;
            if let Some(rules) = before {
                f.rules(rules);
            }
            let held = asking(&f, &to_run("ls"));
            f.until_asked().await;
            match after {
                Some(rules) => f.rules(rules),
                None => std::fs::remove_file(f.file("prompts/approver.md")).unwrap(),
            }
            f.go();
            until(|| held.is_finished() || !open_items(&f).is_empty()).await;
            assert!(
                !held.is_finished(),
                "{before:?} to {after:?}: it was answered"
            );
            opens(&f).await;
            held.abort();
        });
        assert_eq!(f.of("attention.answered"), Vec::<Value>::new());
    }
}

#[test]
fn asks_through_the_launcher_and_the_model_the_config_names_once_a_person_started_it() {
    let command = ["wrapper", "claude"];
    let through = LaunchAgentRequest {
        launcher: LauncherName::parse("gateway"),
        launcher_digest: Some(crate::agents::tests::gateway_digest(&command)),
        ..launch()
    };
    let mut f = launched_as(Duration::from_millis(50), &through);
    let seen = f.file("seen");
    let does = format!(
        "echo \"$@\" > '{}'; {}",
        seen.display(),
        prints("yes\nit reads")
    );
    let setup = Setup {
        settings: ApproverSettings {
            model: ModelName::parse("haiku"),
            launcher: LauncherName::parse("gateway"),
        },
        launchers: crate::agents::tests::gateway(&command),
        program: "wrapper",
        ..Setup::default()
    };
    let told = runtime().block_on(async {
        f.own(Some(&does), setup).await;
        behavior(reply(asking(&f, &to_run("ls"))).await)
    });
    assert_eq!(told.as_deref(), Some("allow"));
    let seen = std::fs::read_to_string(seen).unwrap();
    assert!(seen.starts_with("claude "), "{seen}");
    assert!(seen.contains("--model haiku"), "{seen}");
}

#[test]
fn shows_who_answers_and_what_is_wrong_with_the_user_s_rules() {
    let mut f = fixture();
    let shown = |f: &Fixture| {
        let reader = f.shared.store.reader().unwrap();
        let inputs = crate::views::Inputs::of(&f.shared);
        let owner = bazhen_store::ViewerClass::Owner;
        let args = serde_json::Map::new();
        let view = crate::views::needs_you(reader.reads(), &inputs, &args, owner).unwrap();
        let view = serde_json::to_value(&view).unwrap();
        let fields = &view["fields"];
        (
            fields["approverBy"].clone(),
            fields["approverProblem"].clone(),
        )
    };
    let states = runtime().block_on(async {
        let bare = shown(&f);
        f.own(None, Setup::default()).await;
        let on = shown(&f);
        f.switched(false).await;
        let off = shown(&f);
        f.rules("Say pass.");
        let users = shown(&f);
        f.rules("");
        let broken = shown(&f);
        f.switched(true).await;
        f.confirmed(YES, 10).await;
        let script = shown(&f);
        stopped(&f.shared.store).await;
        [bare, on, off, users, broken, script, shown(&f)]
    });
    let by = |who: &str| (json!(who), Value::Null);
    let nobody = || (Value::Null, Value::Null);
    let empty = json!("prompts/approver.md can't be used: it is empty");
    assert_eq!(
        states,
        [
            nobody(),
            by("bazhen_rules"),
            by("bazhen_rules"),
            by("user_rules"),
            (json!("user_rules"), empty),
            by("script"),
            nobody(),
        ]
    );
}

#[test]
fn tries_claude_code_on_the_sample_where_it_is_who_answers() {
    let tries = [(None, true), (Some("Say pass."), false)].map(|(rules, on)| {
        let mut f = fixture();
        let seen = f.file("seen");
        let does = format!("cat > '{}'; {}", seen.display(), prints("pass\nnot mine"));
        let tried = runtime().block_on(async {
            f.own(Some(&does), Setup::default()).await;
            f.switched(on).await;
            if let Some(rules) = rules {
                f.rules(rules);
            }
            crate::approver::try_own(&f.shared).await.unwrap()
        });
        let seen = std::fs::read_to_string(seen).unwrap();
        assert_eq!(seen, crate::approver::sample());
        (tried.exit_code, tried.problem, tried.stdout)
    });
    let said = || (Some(0), None, "pass\nnot mine".to_owned());
    assert_eq!(tries, [said(), said()]);

    let mut f = fixture();
    let scripts = runtime().block_on(async {
        f.own(None, Setup::default()).await;
        let failed = crate::approver::try_own(&f.shared).await.unwrap();
        assert_eq!(failed.exit_code, None);
        assert!(
            failed
                .problem
                .unwrap()
                .contains("set launcher under [approver]")
        );
        f.confirmed(YES, 10).await;
        crate::approver::try_own(&f.shared).await
    });
    assert_eq!(scripts, None);
}

#[test]
fn asks_claude_code_only_of_a_request_it_can_be_shown_whole_but_for_the_text_of_an_edit() {
    let long = "x".repeat(5000);
    let tool = |name: &str, input: Value| {
        event(
            json!({ "tool_name": name, "tool_input": input }),
            "PermissionRequest",
            None,
        )
    };
    let cases = [
        (to_run(&long), false),
        (
            tool(
                "Bash",
                json!({ "command": "ls", "description": long, "dangerouslyDisableSandbox": true }),
            ),
            false,
        ),
        (
            tool("Write", json!({ "file_path": "/w/a", "content": long })),
            true,
        ),
    ];
    for (n, (request, is_asked)) in cases.into_iter().enumerate() {
        let mut f = fixture();
        let does = format!(
            "touch '{}'; {}",
            f.file("ran").display(),
            prints("yes\nit reads")
        );
        let answered = runtime().block_on(async {
            f.own(Some(&does), Setup::default()).await;
            let held = asking(&f, &request);
            until(|| held.is_finished() || !open_items(&f).is_empty()).await;
            flushed(&f).await;
            let answered = held.is_finished();
            held.abort();
            answered
        });
        let ran = f.file("ran").exists();
        assert_eq!((answered, ran), (is_asked, is_asked), "case {n}");
        assert_eq!(f.failures(), Vec::<String>::new(), "case {n}");
    }
}
