//! The approver asked before the human, played by a stand-in `claude`: its yes or no answers the
//! request, once and only the one it was asked of, and whatever else it does leaves the request to
//! the human.

use std::path::{Path, PathBuf};

use bazhen_protocol::approver::TryApproverResponse;
use bazhen_protocol::names::{LauncherName, ModelName};
use bazhen_store::AttentionView;

use super::*;
use crate::approver::tests::{Setup, prints, put_on, switched};
use crate::attention::Inbox;
use crate::config::ApproverSettings;
use crate::launchers::Launchers;

impl Fixture {
    /// Has the approver answer, switched on, with a `claude` that does `does`, or none at all.
    async fn own(&mut self, does: Option<&str>, setup: Setup) {
        self.shared = put_on(&self.shared, self.dir.path(), does, setup).await;
    }

    /// The same with a `claude` that does `does`, set up as it is by itself.
    async fn answers(&mut self, does: &str) {
        self.own(Some(does), Setup::default()).await;
    }

    fn rules(&self, text: &str) {
        std::fs::create_dir_all(self.file("prompts")).unwrap();
        std::fs::write(self.file("prompts/approver.md"), text).unwrap();
    }

    async fn switched(&self, on: bool) {
        switched(&self.shared.store, on).await;
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// What puts the request it is asked about in the file `asked`, waits for the file `go`, then
    /// does `then`.
    fn waits(&self, then: &str) -> String {
        let (asked, go) = (self.file("asked"), self.file("go"));
        format!(
            "cat > '{0}.part'; mv '{0}.part' '{0}'\nwhile [ ! -e '{1}' ]; do sleep 0.02; done\n\
             {then}",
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

/// Waits for it to tell of a failure, which it does only after the request's item opened. Whether
/// it did, and of what, is for the test to say.
async fn waits_for_a_failure(f: &Fixture) {
    until(|| !f.failures().is_empty()).await;
}

#[test]
fn answers_a_request_as_claude_code_says_and_records_why_as_the_approvers() {
    let answers = ["yes\nit only reads", "no\nit wipes the disk"].map(|says| {
        let mut f = fixture();
        let said = runtime().block_on(async {
            f.answers(&prints(says)).await;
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
                vec![json!({
                    "decision": "allow", "because": "it only reads", "rules": "bazhen",
                })],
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
                    "rules": "bazhen",
                })],
                by(),
                1
            )
        ]
    );
}

#[test]
fn leaves_a_request_to_the_human_unless_claude_code_says_yes_or_no_and_why() {
    let cases = [
        ("pass\nnot mine", false),
        ("pass", false),
        ("yes", true),
        ("no\n", true),
        ("yes, it reads", true),
        ("yes\nit reads\nno", true),
        ("no\nit writes\nyes", true),
        ("I would say\nyes", true),
        ("yes\n\u{200b}", true),
        ("", true),
    ];
    for (says, fails) in cases {
        let mut f = fixture();
        let answered = runtime().block_on(async {
            f.answers(&prints(says)).await;
            let held = asking(&f, &to_run("ls"));
            let id = opens(&f).await;
            if fails {
                waits_for_a_failure(&f).await;
            }
            flushed(&f).await;
            answered(&f, id.as_str(), "k", "deny").await;
            behavior(reply(held).await)
        });
        let why = "The automatic approver fails: what it said isn't an answer";
        let failures = if fails { vec![why] } else { vec![] };
        assert_eq!(answered.as_deref(), Some("deny"), "{says}");
        assert_eq!(f.failures(), failures, "{says}");
    }
}

#[test]
fn asks_claude_code_nothing_while_the_switch_is_off() {
    let mut f = fixture();
    runtime().block_on(async {
        f.answers(&f.waits(&prints("pass"))).await;
        f.go();
        f.switched(false).await;
        let (held, _) = asked(&f, to_run("ls")).await;
        held.abort();
    });
    assert!(!f.file("asked").exists());
}

#[test]
fn drops_an_answer_once_the_switch_was_touched() {
    for touch in ["off", "off and on"] {
        let mut f = fixture();
        let told = runtime().block_on(async {
            f.answers(&f.waits(&prints("no\nit wipes"))).await;
            let held = asking(&f, &to_run("ls"));
            f.until_asked().await;
            f.switched(false).await;
            if touch == "off and on" {
                f.switched(true).await;
            }
            f.go();
            until(|| held.is_finished() || !open_items(&f).is_empty()).await;
            assert!(!held.is_finished(), "{touch}: the approver answered it");
            let id = opens(&f).await;
            answered(&f, id.as_str(), "k", "allow").await;
            behavior(reply(held).await)
        });
        assert_eq!(told.as_deref(), Some("allow"), "{touch}");
        assert_eq!(f.failures(), Vec::<String>::new(), "{touch}");
    }
}

#[test]
fn tells_of_no_failure_of_an_approver_switched_off_since() {
    let mut f = fixture();
    runtime().block_on(async {
        f.answers(&f.waits("exit 3")).await;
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
fn opens_nothing_once_the_terminal_answered_while_claude_code_hung_to_its_limit() {
    let mut f = fixture();
    runtime().block_on(async {
        let quick = Setup {
            seconds: 1,
            ..Setup::default()
        };
        f.own(Some(&f.waits("")), quick).await;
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
            f.answers(&f.waits(&prints("yes\nx"))).await;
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
        f.answers(&f.waits(&prints("yes\nx"))).await;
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
        let does = format!(
            "case \"$(cat)\" in\n*slow*) touch '{}'; while [ ! -e '{}' ]; do sleep 0.02; done; \
             {};;\n*) {};;\nesac",
            asked.display(),
            go.display(),
            prints("no\nslow"),
            prints("yes\nquick")
        );
        f.answers(&does).await;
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
fn starts_the_humans_time_as_the_item_opens_and_not_as_the_approver_is_asked() {
    let mut f = fixture();
    f.deny_after(1);
    let (inbox, left) = runtime().block_on(async {
        f.answers(&f.waits(&prints("pass"))).await;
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
fn leaves_what_only_the_screen_can_answer_to_it_whatever_answers_other_requests() {
    let mut f = fixture();
    f.deny_after(1);
    let refused = runtime().block_on(async {
        f.answers(&f.waits(&prints("no\nx"))).await;
        f.go();
        f.asks_on_screen(&["a"]).await;
        let [id] = open_items(&f).try_into().expect("one is open");
        super::unanswered::passed(&f, Duration::from_mins(2)).await;
        let picked = json!({ "idempotencyKey": "p", "body": "A", "answers": [{ "picks": ["A"] }] });
        [
            told(&f, &id, "w", "in words").await.0,
            replied(&f, &id, &picked).await.0,
        ]
    });
    assert_eq!(refused, [409, 409]);
    assert_eq!((open_items(&f).len(), reasons(&f)), (1, Vec::new()));
    assert!(!f.file("asked").exists(), "the approver was asked");
}

#[test]
fn gives_claude_code_what_the_request_asks_and_who_asks_it() {
    let mut f = fixture();
    let given = runtime().block_on(async {
        f.answers(&f.waits(&prints("yes\nx"))).await;
        f.go();
        let mut write = event(call("", None), "PermissionRequest", None);
        write["tool_name"] = json!("Write");
        write["tool_input"] = json!({ "file_path": "/w/a", "content": "é".repeat(5000) });
        write["cwd"] = json!("/w");
        reply(asking(&f, &write)).await;
        let write = std::fs::read(f.file("asked")).unwrap();
        reply(asking(&f, &to_run("ls"))).await;
        [write, std::fs::read(f.file("asked")).unwrap()]
    });
    let [mut write, run] = given.map(|text| serde_json::from_slice::<Value>(&text).unwrap());
    let input = write["input"].take();
    let input = input.as_str().unwrap();
    let shown = r#"{"file_path":"/w/a","content":"éé"#;
    assert!(input.starts_with(shown), "{input}");
    assert_eq!(input.encode_utf16().count(), 4096);
    assert_eq!(
        write,
        json!({
            "project": "", "lastNote": null, "tool": "Write", "command": null,
            "path": "/w/a", "cwd": "/w", "files": null, "input": null, "cut": ["input"],
        })
    );
    assert_eq!(
        (&run["command"], &run["input"]),
        (&json!("ls"), &Value::Null)
    );
}

#[test]
fn asks_claude_code_by_the_rules_in_force() {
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
fn leaves_a_request_to_the_human_however_asking_claude_code_fails() {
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
    let good = prints("yes\nit reads");
    let cases: Vec<(Option<&str>, Setup, &str)> = vec![
        (None, quick(), "set launcher under [approver]"),
        (
            Some("echo 'error: unknown option' >&2; exit 1"),
            quick(),
            "exited with 1: error: unknown option",
        ),
        (Some(refused), quick(), "Not logged in"),
        (Some("echo '{\"is_error\":fal'"), quick(), "can't be read"),
        (
            Some("exec sleep 60"),
            quick(),
            "didn't answer within 1 seconds",
        ),
        (Some(&good), through("nowhere"), "names no launcher nowhere"),
        (
            Some(&good),
            through("gateway"),
            "no person has started an agent through the launcher gateway",
        ),
    ];
    for (does, setup, failed) in cases {
        let mut f = fixture();
        let told = runtime().block_on(async {
            f.own(does, setup).await;
            let held = asking(&f, &to_run("ls"));
            let id = opens(&f).await;
            waits_for_a_failure(&f).await;
            answered(&f, id.as_str(), "k", "deny").await;
            behavior(reply(held).await)
        });
        let failures = f.failures();
        assert_eq!(told.as_deref(), Some("deny"), "{does:?}");
        assert!(
            matches!(&failures[..], [said] if said.contains(failed)),
            "{does:?}: {failures:?}"
        );
    }
}

/// What Codex does when it names one MCP server, then does `then` of the question, and puts what it
/// was started with, and its home and proxy, each time on a line, in the file `seen`.
fn codex(seen: &Path, then: &str) -> String {
    let servers = r#"[{"name":"files","transport":{"type":"stdio"}}]"#;
    format!(
        "echo \"$@ home=$CODEX_HOME proxy=$HTTPS_PROXY\" | tr '\\n' ' ' >> '{0}'; echo >> '{0}'\n\
         if [ \"$1\" = mcp ]; then echo '{servers}'; exit; fi\ncat > /dev/null; {then}",
        seen.display()
    )
}

/// The setup of an approver that is Codex.
fn by_codex() -> Setup {
    Setup {
        settings: ApproverSettings {
            harness: Some(HarnessId::Codex),
            ..ApproverSettings::default()
        },
        program: "codex",
        ..Setup::default()
    }
}

#[test]
fn asks_codex_where_the_config_names_it_with_each_mcp_server_it_lists_off() {
    let mut f = fixture();
    let seen = f.file("seen");
    let events = concat!(
        r#"{"type":"turn.started"}\n"#,
        r#"{"type":"item.completed","item":{"type":"agent_message","text":"yes\\nit reads"}}\n"#,
        r#"{"type":"turn.completed"}\n"#
    );
    let does = codex(&seen, &format!("printf '%b' '{events}'"));
    let told = runtime().block_on(async {
        f.own(Some(&does), by_codex()).await;
        behavior(reply(asking(&f, &to_run("ls"))).await)
    });
    let seen = std::fs::read_to_string(seen).unwrap();
    let runs: Vec<_> = seen.lines().collect();
    assert_eq!(told.as_deref(), Some("allow"), "{:?}", f.failures());
    let home = format!(
        "home={} proxy=http://127.0.0.1:9",
        f.file("empty").display()
    );
    assert_eq!(runs.len(), 2, "{seen}");
    assert!(runs[0].starts_with("mcp list --json"), "{seen}");
    assert!(runs[0].trim().ends_with(&home), "{seen}");
    assert!(runs[1].trim().ends_with("home= proxy="), "{seen}");
    assert!(runs[1].contains("--model gpt-6-luna"), "{seen}");
    assert!(
        runs[1].contains(r#"mcp_servers={"files"={command="false",enabled=false}}"#),
        "{seen}"
    );
}

#[test]
fn leaves_a_request_to_the_human_when_codex_s_servers_can_t_be_listed_or_it_uses_a_tool() {
    let tool = r#"echo '{"type":"item.started","item":{"type":"mcp_tool_call"}}'"#;
    let quick = |does: &str| {
        let mut f = fixture();
        let (seen, setup) = (
            f.file("seen"),
            Setup {
                seconds: 1,
                ..by_codex()
            },
        );
        runtime().block_on(async {
            f.own(
                Some(&does.replace("SEEN", &seen.display().to_string())),
                setup,
            )
            .await;
            let held = asking(&f, &to_run("ls"));
            opens(&f).await;
            waits_for_a_failure(&f).await;
            held.abort();
        });
        f.failures()
    };
    let cases = [
        (
            codex(Path::new("SEEN"), tool),
            "Codex did more than answer: mcp_tool_call",
        ),
        (
            "echo 'Error: bad config' >&2; exit 1".to_owned(),
            "Codex exited with 1: Error: bad config",
        ),
        (
            "exec sleep 60".to_owned(),
            "Codex didn't answer within 1 seconds",
        ),
    ];
    for (does, why) in cases {
        let failures = quick(&does);
        assert!(
            matches!(&failures[..], [said] if said.contains(why)),
            "{does}: {failures:?}"
        );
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
        waits_for_a_failure(&f).await;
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
            ..ApproverSettings::default()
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
fn shows_the_rules_it_answers_by_and_what_is_wrong_with_the_user_s() {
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
            fields["approverHarness"].clone(),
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
        f.own(None, by_codex()).await;
        [bare, on, off, users, shown(&f)]
    });
    let by = |who: &str| (json!(who), Value::Null, json!("claude-code"));
    let empty = json!("prompts/approver.md can't be used: it is empty");
    assert_eq!(
        states,
        [
            (Value::Null, Value::Null, Value::Null),
            by("bazhen_rules"),
            by("bazhen_rules"),
            by("user_rules"),
            (json!("user_rules"), empty, json!("codex")),
        ]
    );
}

#[test]
fn says_where_the_user_s_rules_go_under_their_home() {
    let mut f = fixture();
    let file = |f: &Fixture| {
        let reader = f.shared.store.reader().unwrap();
        let inputs = crate::views::Inputs::of(&f.shared);
        let owner = bazhen_store::ViewerClass::Owner;
        let args = serde_json::Map::new();
        let view = crate::views::needs_you(reader.reads(), &inputs, &args, owner).unwrap();
        serde_json::to_value(&view).unwrap()["fields"]["approverFile"].clone()
    };
    let bare = file(&f);
    runtime().block_on(f.own(None, Setup::default()));
    assert_eq!(
        [bare, file(&f)],
        [Value::Null, json!("~/prompts/approver.md")]
    );
}

/// Tries it on a sample that changes nothing.
#[test]
fn tries_claude_code_whether_it_is_on_or_off_and_says_how_it_failed() {
    let tries = [(None, true), (Some("Say pass."), false)].map(|(rules, on)| {
        let mut f = fixture();
        let seen = f.file("seen");
        let does = format!("cat > '{}'; {}", seen.display(), prints("pass\nnot mine"));
        let tried = runtime().block_on(async {
            f.answers(&does).await;
            f.switched(on).await;
            if let Some(rules) = rules {
                f.rules(rules);
            }
            tried(&f).await
        });
        let seen = std::fs::read_to_string(seen).unwrap();
        let seen: Value = serde_json::from_str(&seen).unwrap();
        assert_eq!((&seen["command"], &seen["cut"]), (&json!("ls"), &json!([])));
        (tried.exit_code, tried.problem, tried.stdout)
    });
    let said = || (Some(0), None, "pass\nnot mine".to_owned());
    assert_eq!(tries, [said(), said()]);

    let mut f = fixture();
    let failed = runtime().block_on(async {
        f.own(None, Setup::default()).await;
        tried(&f).await
    });
    let why = failed.problem.unwrap();
    assert!(why.contains("set launcher under [approver]"), "{why}");
    assert_eq!(failed.exit_code, None);
}

async fn tried(f: &Fixture) -> TryApproverResponse {
    crate::approver::tried(f.shared.own.as_ref().unwrap(), &f.shared.store).await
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

#[test]
fn answers_an_opencode_request_whose_call_is_known_and_leaves_another_to_the_human() {
    let request = json!({
        "id": "per_1", "sessionID": "ses_session-1", "action": "shell", "resources": ["ls"],
    });
    let call = json!({ "input": { "command": "ls | head" } });
    let said = [call, Value::Null].map(|call| {
        let mut f = launched_as(
            Duration::from_millis(50),
            &LaunchAgentRequest {
                harness: HarnessId::Opencode,
                ..launch()
            },
        );
        let payload = json!({
            "session_id": "ses_session-1", "cwd": "/w", "permission": request, "call": call,
        });
        runtime().block_on(async {
            f.answers(&prints("no\nit reads")).await;
            let held = asking(&f, &payload);
            until(|| held.is_finished() || !open_items(&f).is_empty()).await;
            if !held.is_finished() {
                held.abort();
                return None;
            }
            serde_json::from_str::<Value>(&reply(held).await.unwrap().1).ok()
        })
    });
    let refused = "The automatic approver refused this: it reads";
    let refused = json!({ "decision": "reject", "message": refused });
    assert_eq!(said, [Some(refused), None]);
}
