//! The Claude Code adapter against what the TypeScript one gave for the same input, which
//! printed each expected argv and reply.

use super::*;
use crate::js::Js;
use crate::{
    Gate, Given, HarnessActivity, Held, HookOutput, Key, Keyed, Launcher, LimitStop, Listed, Mail,
    Observed, Origin, PAST_SESSIONS_MAX, Reply, SentMessage, ThroughLauncher, ToolKey,
};
use bazhen_core::cost::{Spend, Spent};
use bazhen_protocol::agent_events::{CompactedSign, ReadySign};
use bazhen_protocol::agents::{
    BACKGROUND_MAX, BackgroundItem, BackgroundKind, PermissionMode, Usage, UsageLimit,
};
use bazhen_protocol::ids::{AgentId, EnvironmentId};
use bazhen_protocol::mail::{
    AnswerOption, ApprovalDetail, ApprovalDetailField, AskedQuestion, HOOK_REPLY_MAX_BYTES,
};
use bazhen_protocol::mail_events::ApprovalDecision;
use bazhen_protocol::names::{Effort, ModelName};
use bazhen_protocol::views::NEED_QUESTION_MAX_BYTES;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

/// The settings file of a user whose status line is a command, with padding.
const USER_LINE: (&str, &str) = (
    "/home/u/.claude/settings.json",
    r#"{"statusLine":{"type":"command","command":"echo 'hi' $X","padding":1}}"#,
);

/// The settings file of a user whose status line is of a kind Bazhen leaves alone.
const OTHER_LINE: (&str, &str) = (
    "/home/u/.claude/settings.json",
    r#"{"statusLine":{"type":"static"}}"#,
);

/// An adapter's world: these files, and the daemon's permission mode.
fn deps(files: &[(&str, &str)], mode: Option<&str>) -> HarnessDeps {
    let files: HashMap<String, String> = files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect();
    let mode = mode.map(str::to_owned);
    HarnessDeps {
        new_session_id: Box::new(|| "s-1".to_owned()),
        hook_command: "bazhen-hook".to_owned(),
        daemon_env: Box::new(move |name| {
            (name == "BAZHEN_CLAUDE_PERMISSION_MODE")
                .then(|| mode.clone())
                .flatten()
        }),
        user_env: Box::new(|_| None),
        home: "/home/u".to_owned(),
        read_file: Box::new(move |path| files.get(path).cloned()),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: "/run/bazhen.sock".to_owned(),
        real_path: std::sync::Arc::new(|_| None),
        agent_cli: None,
    }
}

fn ready<T>(future: BoxFuture<'_, T>) -> T {
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let mut future = future;
    match future.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => panic!("Claude Code's futures never wait"),
    }
}

fn argv_of(spec: Result<LaunchSpec, LaunchError>) -> Vec<String> {
    spec.unwrap().argv
}

fn golden(line: &str) -> Vec<String> {
    serde_json::from_str(line).unwrap()
}

const LAUNCH: &str = r#"["claude","--session-id","s-1","-n","ann","--autocompact","150000","--settings","{\"hooks\":{\"SessionStart\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook wait\",\"timeout\":2073600,\"asyncRewake\":true,\"rewakeSummary\":\"📨 A message through Bazhen\",\"rewakeMessage\":\"📨\"}]}],\"Stop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook wait\",\"timeout\":2073600,\"asyncRewake\":true,\"rewakeSummary\":\"📨 A message through Bazhen\",\"rewakeMessage\":\"📨\"},{\"type\":\"command\",\"command\":\"bazhen-hook Stop\",\"timeout\":10}]}],\"StopFailure\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook wait\",\"timeout\":2073600,\"asyncRewake\":true,\"rewakeSummary\":\"📨 A message through Bazhen\",\"rewakeMessage\":\"📨\"},{\"type\":\"command\",\"command\":\"bazhen-hook StopFailure\",\"timeout\":10}]}],\"UserPromptSubmit\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook UserPromptSubmit\",\"timeout\":10}]}],\"PreToolUse\":[{\"matcher\":\"*\",\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook PreToolUse\",\"timeout\":10}]}],\"PermissionRequest\":[{\"matcher\":\"*\",\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook PermissionRequest\",\"timeout\":1900800},{\"type\":\"command\",\"command\":\"bazhen-hook wait\",\"timeout\":2073600,\"asyncRewake\":true,\"rewakeSummary\":\"📨 A message through Bazhen\",\"rewakeMessage\":\"📨\"}]}],\"PostToolUse\":[{\"matcher\":\"*\",\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook PostToolUse\",\"timeout\":10}]}],\"PostToolUseFailure\":[{\"matcher\":\"*\",\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook PostToolUseFailure\",\"timeout\":10,\"async\":true}]}],\"SubagentStart\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook SubagentStart\",\"timeout\":10}]}],\"SubagentStop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook SubagentStop\",\"timeout\":10}]}]},\"permissions\":{\"allow\":[\"Bash(bazhen agents list:*)\",\"Bash(bazhen agents whoami:*)\",\"Bash(bazhen agents rename:*)\",\"Bash(bazhen agents notes:*)\",\"Bash(bazhen agents send:*)\",\"Bash(bazhen agents wait:*)\",\"Bash(bazhen agents close:*)\",\"Bash(bazhen tasks:*)\",\"Bash(bazhen inbox escalate:*)\",\"Bash(bazhen inbox withdraw:*)\",\"Bash(bazhen presets:*)\",\"Bash(bazhen skills:*)\",\"Bash(bazhen terminals screen:*)\"]},\"statusLine\":{\"type\":\"command\",\"command\":\"bazhen-hook statusline-wrap sh -c 'echo '\\\\''hi'\\\\'' $X'\",\"padding\":1},\"theme\":\"auto\"}","--permission-mode","plan","--append-system-prompt","be kind"]"#;
const RESUME: &str = r#"["claude","--resume","old","--settings","{\"hooks\":{\"SessionStart\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook wait\",\"timeout\":2073600,\"asyncRewake\":true,\"rewakeSummary\":\"📨 A message through Bazhen\",\"rewakeMessage\":\"📨\"}]}],\"Stop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook wait\",\"timeout\":2073600,\"asyncRewake\":true,\"rewakeSummary\":\"📨 A message through Bazhen\",\"rewakeMessage\":\"📨\"},{\"type\":\"command\",\"command\":\"bazhen-hook Stop\",\"timeout\":10}]}],\"StopFailure\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook wait\",\"timeout\":2073600,\"asyncRewake\":true,\"rewakeSummary\":\"📨 A message through Bazhen\",\"rewakeMessage\":\"📨\"},{\"type\":\"command\",\"command\":\"bazhen-hook StopFailure\",\"timeout\":10}]}],\"UserPromptSubmit\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook UserPromptSubmit\",\"timeout\":10}]}],\"PreToolUse\":[{\"matcher\":\"*\",\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook PreToolUse\",\"timeout\":10}]}],\"PermissionRequest\":[{\"matcher\":\"*\",\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook PermissionRequest\",\"timeout\":1900800},{\"type\":\"command\",\"command\":\"bazhen-hook wait\",\"timeout\":2073600,\"asyncRewake\":true,\"rewakeSummary\":\"📨 A message through Bazhen\",\"rewakeMessage\":\"📨\"}]}],\"PostToolUse\":[{\"matcher\":\"*\",\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook PostToolUse\",\"timeout\":10}]}],\"PostToolUseFailure\":[{\"matcher\":\"*\",\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook PostToolUseFailure\",\"timeout\":10,\"async\":true}]}],\"SubagentStart\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook SubagentStart\",\"timeout\":10}]}],\"SubagentStop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"bazhen-hook SubagentStop\",\"timeout\":10}]}]},\"permissions\":{\"allow\":[\"Bash(bazhen agents list:*)\",\"Bash(bazhen agents whoami:*)\",\"Bash(bazhen agents rename:*)\",\"Bash(bazhen agents notes:*)\",\"Bash(bazhen agents send:*)\",\"Bash(bazhen agents wait:*)\",\"Bash(bazhen agents close:*)\",\"Bash(bazhen tasks:*)\",\"Bash(bazhen inbox escalate:*)\",\"Bash(bazhen inbox withdraw:*)\",\"Bash(bazhen presets:*)\",\"Bash(bazhen skills:*)\",\"Bash(bazhen terminals screen:*)\"]},\"statusLine\":{\"type\":\"command\",\"command\":\"bazhen-hook statusline-wrap sh -c 'echo '\\\\''hi'\\\\'' $X'\",\"padding\":1}}","--permission-mode","plan","--append-system-prompt-file","/f"]"#;

#[test]
fn launches_on_a_session_it_chose_with_its_hooks_name_window_theme_mode_and_instructions() {
    let harness = ClaudeCode::new(deps(&[USER_LINE], Some("plan")));
    let request = LaunchRequest {
        cwd: "/work".to_owned(),
        theme: Some(TuiTheme::Dark),
        instructions: Some("be kind".to_owned()),
        name: Some("ann".to_owned()),
        compact_window_tokens: Some(150_000),
        ..LaunchRequest::default()
    };
    let spec = ready(harness.launch(&request, None));
    assert_eq!(
        spec.as_ref().ok().and_then(|s| s.session.clone()),
        Some(SessionRef {
            kind: ExternalRefKind::ClaudeSession,
            id: "s-1".to_owned()
        })
    );
    assert_eq!(
        spec.as_ref().ok().and_then(|s| s.theme),
        Some(TuiTheme::Dark)
    );
    assert_eq!(argv_of(spec), golden(LAUNCH));
}

#[test]
fn names_the_terminals_colours_to_a_tui_that_follows_them_and_none_where_it_sets_no_theme() {
    let told = |theme, launcher| {
        let request = LaunchRequest { theme, ..launcher };
        let spec = ready(ClaudeCode::new(deps(&[], None)).launch(&request, None));
        spec.unwrap().env
    };
    let colours = |text: &str| vec![("COLORFGBG".to_owned(), text.to_owned())];
    let own = LaunchRequest::default;
    assert_eq!(told(Some(TuiTheme::Light), own()), colours("0;15"));
    assert_eq!(told(Some(TuiTheme::Dark), own()), colours("15;0"));
    assert_eq!(told(None, own()), vec![]);
    assert_eq!(told(Some(TuiTheme::Light), through_a_launcher()), vec![]);
}

#[test]
fn a_launch_names_its_model_and_its_own_mode_over_the_daemons() {
    let harness = ClaudeCode::new(deps(&[USER_LINE], Some("plan")));
    let request = LaunchRequest {
        cwd: "/work".to_owned(),
        theme: Some(TuiTheme::Dark),
        instructions: Some("be kind".to_owned()),
        name: Some("ann".to_owned()),
        compact_window_tokens: Some(150_000),
        model: ModelName::parse("claude-opus-5-5[1m]"),
        permission_mode: Some(PermissionMode::AcceptEdits),
        ..LaunchRequest::default()
    };
    let mut expected = golden(LAUNCH);
    let at = expected
        .iter()
        .position(|a| a == "--permission-mode")
        .unwrap();
    expected[at + 1] = "acceptEdits".to_owned();
    expected.splice(
        at..at,
        ["--model".to_owned(), "claude-opus-5-5[1m]".to_owned()],
    );
    assert_eq!(argv_of(ready(harness.launch(&request, None))), expected);
}

#[test]
fn names_the_effort_it_is_given_on_a_new_a_resumed_and_a_forked_session_and_none_ungiven() {
    let harness = ClaudeCode::new(deps(&[], None));
    let session: ExternalRef = serde_json::from_value(serde_json::json!({
        "environmentId": "env_01900000000070008000000000000001",
        "kind": "claude-session",
        "id": "s-0",
    }))
    .unwrap();
    let named = |effort: Option<&str>| {
        let request = LaunchRequest {
            effort: effort.and_then(Effort::parse),
            ..LaunchRequest::default()
        };
        [
            ready(harness.launch(&request, None)),
            ready(harness.resume(&request, &session, None).unwrap()),
            ready(harness.fork(&request, "old", None)),
        ]
        .map(|spec| {
            let argv = argv_of(spec);
            let at = argv.iter().position(|a| a == "--effort")?;
            argv.get(at + 1).cloned()
        })
    };
    assert_eq!(
        named(Some("xhigh")),
        [(); 3].map(|()| Some("xhigh".to_owned()))
    );
    assert_eq!(named(None), [(); 3].map(|()| None));
}

#[test]
fn each_mode_claude_code_takes_is_its_own_permission_mode() {
    let modes = [
        (PermissionMode::Ask, "default"),
        (PermissionMode::AcceptEdits, "acceptEdits"),
        (PermissionMode::Plan, "plan"),
        (PermissionMode::Auto, "auto"),
    ];
    for (mode, flag) in modes {
        let harness = ClaudeCode::new(deps(&[], None));
        let request = LaunchRequest {
            cwd: "/work".to_owned(),
            permission_mode: Some(mode),
            ..LaunchRequest::default()
        };
        let argv = argv_of(ready(harness.launch(&request, None)));
        let given = argv
            .iter()
            .position(|a| a == "--permission-mode")
            .and_then(|at| argv.get(at + 1))
            .map(String::as_str);
        assert_eq!(given, Some(flag), "{mode:?}");
        assert!(!argv.iter().any(|a| a == "--model"), "{argv:?}");
    }
}

#[test]
fn resumes_the_agents_own_session_reading_instructions_from_their_file() {
    let harness = ClaudeCode::new(deps(&[USER_LINE], Some("plan")));
    let request = LaunchRequest {
        cwd: "/work".to_owned(),
        instructions: Some("x".to_owned()),
        instructions_file: Some("/f".to_owned()),
        ..LaunchRequest::default()
    };
    let session = ExternalRef {
        environment_id: EnvironmentId::parse("env_0190a1b2c3d47abc8def0123456789ab").unwrap(),
        kind: ExternalRefKind::ClaudeSession,
        id: "old".to_owned(),
    };
    let spec = harness.resume(&request, &session, None).map(ready);
    assert_eq!(spec.map(argv_of), Some(golden(RESUME)));
}

/// The status line a launch in `/work` sets, given these files and the user's environment.
fn status_line_with(files: &[(&str, &str)], user_env: &[(&str, &str)]) -> Option<String> {
    let mut d = deps(files, None);
    let env: HashMap<String, String> = user_env
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    d.user_env = Box::new(move |name| env.get(name).cloned());
    let request = LaunchRequest {
        cwd: "/work".to_owned(),
        ..LaunchRequest::default()
    };
    let argv = argv_of(ready(ClaudeCode::new(d).launch(&request, None)));
    let at = argv.iter().position(|a| a == "--settings").map(|i| i + 1);
    let settings = Js::parse(at.and_then(|i| argv.get(i)).unwrap().as_bytes()).unwrap();
    settings.field("statusLine").map(Js::stringify)
}

fn status_line(files: &[(&str, &str)]) -> Option<String> {
    status_line_with(files, &[])
}

const WRAPPED_USER: &str =
    r#"{"type":"command","command":"bazhen-hook statusline-wrap sh -c 'user'","padding":2}"#;
const WRAPPED_NONE: &str = r#"{"type":"command","command":"bazhen-hook statusline-wrap"}"#;

fn line(command: &str) -> String {
    format!(r#"{{"statusLine":{{"type":"command","command":"{command}"}}}}"#)
}

#[test]
fn wraps_the_users_own_status_line_with_its_padding_or_none_when_they_have_none() {
    let user = r#"{"statusLine":{"type":"command","command":"user","padding":2}}"#;
    assert_eq!(
        [
            status_line(&[("/home/u/.claude/settings.json", user)]),
            status_line(&[])
        ],
        [Some(WRAPPED_USER.to_owned()), Some(WRAPPED_NONE.to_owned())]
    );
    // CLAUDE_CONFIG_DIR, in the user's environment, moves their settings.
    assert_eq!(
        status_line_with(
            &[("/cfg/settings.json", user)],
            &[("CLAUDE_CONFIG_DIR", "/cfg")]
        ),
        Some(WRAPPED_USER.to_owned())
    );
}

#[test]
fn leaves_a_projects_status_line_to_claude_code_which_gates_it_on_the_folders_trust() {
    let user = line("user");
    for project in [
        "/work/.claude/settings.local.json",
        "/work/.claude/settings.json",
    ] {
        let theirs = line("project");
        let files = [
            (project, theirs.as_str()),
            ("/home/u/.claude/settings.json", user.as_str()),
        ];
        assert_eq!(status_line(&files), None, "{project}");
    }
}

#[test]
fn leaves_a_managed_status_line_and_a_users_of_another_kind_or_with_no_command() {
    let (managed, user) = (line("managed"), line("user"));
    assert_eq!(
        status_line(&[
            (managed_settings(), managed.as_str()),
            ("/home/u/.claude/settings.json", user.as_str())
        ]),
        None
    );
    for theirs in [
        r#"{"statusLine":{"type":"static"}}"#,
        r#"{"statusLine":{"type":"command","command":""}}"#,
        r#"{"statusLine":[]}"#,
    ] {
        assert_eq!(
            status_line(&[("/home/u/.claude/settings.json", theirs)]),
            None,
            "{theirs}"
        );
    }
}

#[test]
fn reads_past_a_settings_file_that_isnt_json_or_sets_no_status_line_and_sets_no_mode_unasked() {
    let user = line("user");
    assert_eq!(
        status_line(&[
            ("/work/.claude/settings.local.json", "{not json"),
            (
                "/work/.claude/settings.json",
                r#"{"theme":"dark","statusLine":null}"#
            ),
            ("/home/u/.claude/settings.json", user.as_str()),
        ]),
        Some(
            r#"{"type":"command","command":"bazhen-hook statusline-wrap sh -c 'user'"}"#.to_owned()
        )
    );
    for mode in [None, Some("")] {
        let argv = argv_of(ready(
            ClaudeCode::new(deps(&[], mode)).launch(&LaunchRequest::default(), None),
        ));
        assert!(!argv.iter().any(|a| a == "--permission-mode"), "{mode:?}");
    }
}

#[test]
fn takes_a_transcript_line_for_a_conversation_entry_only_by_its_own_type() {
    let lines = [
        r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"<command-name>"}}"#,
        r#"{"type":"assistant","message":{"role":"assistant","content":[]}}"#,
        r#"{"type":"attachment","attachment":{}}"#,
        r#"{"type":"system","subtype":"local_command","content":"Kept model"}"#,
        r#"{"type":"mode","mode":"normal"}"#,
        r#"{"type":"permission-mode","permissionMode":"default"}"#,
        r#"{"type":"atis-latch","atis":""}"#,
        r#"{"type":"file-history-snapshot","snapshot":{}}"#,
        r#"{"type":"cost-state","snapshot":{"type":"user"}}"#,
        r#""user""#,
        "null",
        "{not json",
    ];
    let read: Vec<bool> = lines.iter().map(|l| is_conversation_entry(l)).collect();
    let mut expected = vec![true; 4];
    expected.extend([false; 8]);
    assert_eq!(read, expected);
}

/// An adapter whose transcripts hold a conversation when `written`, counting each look.
fn resumable(
    written: Arc<AtomicUsize>,
    looked: Arc<AtomicUsize>,
    now: Arc<AtomicI64>,
) -> ClaudeCode {
    let mut d = deps(&[OTHER_LINE], None);
    d.scan_transcript = Box::new(move |path, line| {
        looked.fetch_add(1, Ordering::SeqCst);
        written.load(Ordering::SeqCst) == 1 && path.starts_with('/') && line(r#"{"type":"user"}"#)
    });
    d.now_ms = Box::new(move || now.load(Ordering::SeqCst));
    ClaudeCode::new(d)
}

#[test]
fn resumes_only_once_the_transcript_holds_a_conversation_never_keeping_a_no() {
    let (written, looked, now) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::default(),
        Arc::default(),
    );
    let harness = resumable(Arc::clone(&written), looked, now);
    let asks = |t| harness.can_resume(&Evidence { transcript: t });
    let before = asks(Some("/c/s.jsonl"));
    written.store(1, Ordering::SeqCst);
    assert_eq!(
        [before, asks(Some("/c/s.jsonl")), asks(None)],
        [false, true, false]
    );
}

#[test]
fn looks_at_a_transcript_once_per_check_window_and_again_once_it_has_passed() {
    let (looked, now) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicI64::new(0)));
    let harness = resumable(
        Arc::new(AtomicUsize::new(1)),
        Arc::clone(&looked),
        Arc::clone(&now),
    );
    let asks = || {
        harness.can_resume(&Evidence {
            transcript: Some("/c/s.jsonl"),
        })
    };
    asks();
    now.store(1_999, Ordering::SeqCst);
    asks();
    let within = looked.load(Ordering::SeqCst);
    now.store(2_000, Ordering::SeqCst);
    asks();
    assert_eq!([within, looked.load(Ordering::SeqCst)], [1, 2]);
}

fn agent() -> AgentId {
    AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").unwrap()
}

fn ingest(event: &str, payload: &str) -> Ingested {
    ingest_offered(event, payload, &[])
}

fn ingest_offered(event: &str, payload: &str, offered: &[String]) -> Ingested {
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let agent = agent();
    let context = IngestContext {
        agent: Some(&agent),
        offered,
        ..IngestContext::default()
    };
    harness.ingest(
        Report::Hook {
            event,
            payload: payload.as_bytes(),
        },
        &context,
    )
}

fn facts(ingested: &Ingested) -> Vec<Observed> {
    ingested.observed.iter().map(|k| k.fact.clone()).collect()
}

fn doing(value: ActivityValue) -> Observed {
    Observed::Activity(HarnessActivity::of(value))
}

const READY: Observed = Observed::Ready {
    sign: ReadySign::ClaudeHook,
};

#[test]
fn keys_every_fact_by_the_agent_the_hook_ran_for_and_reads_nothing_without_one() {
    let read = ingest("Stop", r#"{"prompt_id":"p"}"#);
    assert_ne!(read.observed, Vec::<Keyed>::new());
    assert!(read.observed.iter().all(|k| k.key == Key::Agent(agent())));
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let none = harness.ingest(
        Report::Hook {
            event: "Stop",
            payload: b"{}",
        },
        &IngestContext::default(),
    );
    assert_eq!(none, Ingested::nothing());
    assert_eq!(ingest("Stop", "{not json"), Ingested::nothing());
}

/// Each fact's gate, in order, and the reply's.
fn gates(ingested: &Ingested) -> (Vec<Gate>, Gate) {
    let gates = ingested.observed.iter().map(|k| k.gate).collect();
    (gates, ingested.reply_gate)
}

#[test]
fn takes_mail_and_turns_only_from_the_agents_own_session_and_activity_from_any_of_its() {
    use Gate::{InSession, None as Any, Owner};
    let prompt = r#"{"prompt_id":"p","tool_use_id":"t","tool_name":"Bash","tool_input":{}}"#;
    for (event, payload, expected) in [
        // The waiter's every fact, its activity and its hold need the agent's own session.
        (
            "wait",
            r#"{"hook_event_name":"SessionStart","source":"compact"}"#,
            (vec![Owner, Owner, Owner], Owner),
        ),
        (
            "wait",
            r#"{"hook_event_name":"Stop","prompt_id":"p"}"#,
            (vec![Owner, Owner, Owner], Owner),
        ),
        (
            "wait",
            r#"{"hook_event_name":"PermissionRequest","prompt_id":"p","tool_name":"Bash"}"#,
            (vec![Owner], Owner),
        ),
        (
            "Stop",
            r#"{"prompt_id":"p"}"#,
            (vec![Owner, Owner, InSession, InSession, Any], Any),
        ),
        (
            "UserPromptSubmit",
            r#"{"prompt":"hi","prompt_id":"p"}"#,
            (vec![InSession, Owner, Owner, Owner], Any),
        ),
        ("PostToolUse", prompt, (vec![InSession, Any, Owner], Owner)),
        ("PreToolUse", prompt, (vec![InSession, Any], Any)),
        ("PermissionRequest", prompt, (vec![InSession, Any], Any)),
        (
            "statusline",
            r#"{"model":{"display_name":"M"}}"#,
            (vec![InSession], Any),
        ),
        (
            "SubagentStart",
            r#"{"agent_id":"a"}"#,
            (vec![InSession], Any),
        ),
        (
            "SubagentStop",
            r#"{"agent_id":"a"}"#,
            (vec![InSession, Any], Any),
        ),
    ] {
        assert_eq!(gates(&ingest(event, payload)), expected, "{event}");
    }
}

#[test]
fn settles_a_turns_end_before_recording_the_idle_it_reports_and_holds_the_waiter() {
    let at = r#""session_id":"s","prompt_id":"p-1""#;
    let stop = ingest("wait", &format!(r#"{{{at},"hook_event_name":"Stop"}}"#));
    let failed = ingest(
        "wait",
        &format!(r#"{{{at},"hook_event_name":"StopFailure","error":"rate_limit"}}"#),
    );
    assert_eq!(
        facts(&stop),
        [
            READY,
            Observed::TurnEnded {
                prompt_id: Some("p-1".to_owned())
            },
            doing(ActivityValue::Idle)
        ]
    );
    assert_eq!(stop.reply, Reply::Hold(Held::Waiter));
    assert_eq!(
        facts(&failed),
        [
            READY,
            Observed::TurnFailed {
                prompt_id: Some("p-1".to_owned()),
                error: Some("rate_limit".to_owned())
            },
            Observed::Activity(HarnessActivity {
                value: ActivityValue::Failed,
                detail: Some("rate_limit".to_owned()),
                limit: Some(LimitStop::Rate),
            }),
        ]
    );
    assert_eq!(
        facts(&ingest("Stop", r#"{"prompt_id":"p-1"}"#)),
        [
            READY,
            Observed::TurnEnded {
                prompt_id: Some("p-1".to_owned())
            },
            Observed::SubagentsLeft {
                running: Vec::new(),
                others: true
            },
            doing(ActivityValue::Idle),
            Observed::TurnOver,
        ]
    );
    assert_eq!(
        facts(&ingest(
            "StopFailure",
            r#"{"prompt_id":"p","error":"server_error"}"#
        ))
        .get(3),
        Some(&Observed::Activity(HarnessActivity {
            value: ActivityValue::Failed,
            detail: Some("server_error".to_owned()),
            limit: None,
        }))
    );
}

#[test]
fn tells_the_waiter_a_session_start_ran_it_which_waits_idle_unless_it_only_compacted() {
    let start = ingest(
        "wait",
        r#"{"hook_event_name":"SessionStart","source":"startup"}"#,
    );
    let compact = ingest(
        "wait",
        r#"{"hook_event_name":"SessionStart","source":"compact"}"#,
    );
    assert_eq!(
        facts(&start),
        [
            READY,
            Observed::SessionStarted { compacted: false },
            doing(ActivityValue::Idle)
        ]
    );
    assert_eq!(
        facts(&compact),
        [
            READY,
            Observed::SessionStarted { compacted: true },
            Observed::Compacted {
                sign: CompactedSign::ClaudeHook
            },
        ]
    );
    assert_eq!(
        facts(&ingest("wait", r#"{"hook_event_name":"UserPromptSubmit"}"#)),
        [READY]
    );
}

/// How full a status line with this `context_window` says its context is.
fn filled_in(context: &str) -> Vec<Observed> {
    let line = format!(r#"{{"context_window":{{{context}}}}}"#);
    let mut said = facts(&ingest("statusline", &line));
    said.retain(|fact| !matches!(fact, Observed::Usage { .. }));
    said
}

#[test]
fn reads_the_tokens_the_context_holds_and_the_share_told_of_the_window_or_of_the_size_to_compact_at()
 {
    // 260,000 tokens of a window of a million, in a session that compacts at 400,000.
    let line = |share: u32| {
        filled_in(&format!(
            r#""total_input_tokens":260000,"total_output_tokens":12,"context_window_size":1000000,
            "used_percentage":{share},"remaining_percentage":{},"current_usage":{{"input_tokens":10000,
            "output_tokens":12,"cache_creation_input_tokens":50000,"cache_read_input_tokens":200000}}"#,
            100 - share
        ))
    };
    let filled = |share| {
        vec![Observed::Filled {
            tokens: 260_000,
            window: Some(1_000_000),
            share: Some(share),
        }]
    };
    let (before_2_1_336, since) = (line(26), line(65));
    assert_eq!((before_2_1_336, since), (filled(26), filled(65)));
}

#[test]
fn tells_nothing_of_how_full_the_context_is_from_a_status_line_with_no_count_or_none_yet() {
    let window = r#""context_window_size":1000000"#;
    assert_eq!(
        [
            filled_in(&format!(r#""total_input_tokens":0,{window}"#)),
            filled_in(&format!(
                r#""total_input_tokens":null,{window},"used_percentage":26"#
            )),
            filled_in(&format!(r#"{window},"used_percentage":26"#)),
            filled_in(r#""total_input_tokens":7"#),
        ],
        [
            vec![],
            vec![],
            vec![],
            vec![Observed::Filled {
                tokens: 7,
                window: None,
                share: None,
            }],
        ]
    );
}

/// What a hook of an agent on a launcher, which has Claude Code shorten it at `shortened_at`, says
/// of how full its context is by a transcript of `lines`.
fn filled_by_transcript(
    event: &str,
    payload: &str,
    lines: &[&str],
    launcher: impl Into<Option<ThroughLauncher>>,
) -> Vec<Observed> {
    let lines: Vec<String> = lines.iter().map(|&line| line.to_owned()).collect();
    let mut d = deps(&[], None);
    d.scan_transcript_back = Box::new(move |path, line| {
        assert_eq!(path, "/c/s.jsonl");
        lines.iter().rev().any(|each| line(each))
    });
    let agent = agent();
    let context = IngestContext {
        agent: Some(&agent),
        launcher: launcher.into(),
        ..IngestContext::default()
    };
    let payload = payload.as_bytes();
    let read = ClaudeCode::new(d).ingest(Report::Hook { event, payload }, &context);
    let how_full = |k: &Keyed| matches!(k.fact, Observed::Usage { .. } | Observed::Filled { .. });
    let said: Vec<Keyed> = read.observed.into_iter().filter(how_full).collect();
    assert!(said.iter().all(|k| k.gate == Gate::InSession), "{said:?}");
    said.into_iter().map(|k| k.fact).collect()
}

const ON_TRANSCRIPT: &str =
    r#"{"session_id":"s","transcript_path":"/c/s.jsonl","tool_use_id":"t"}"#;

fn shortened_at(shortened_at: Option<u64>) -> ThroughLauncher {
    ThroughLauncher { shortened_at }
}

/// A transcript's line of an answer by `model`, its request of 1,000 tokens beside `cached` ones.
fn answered(model: &str, cached: u64) -> String {
    format!(
        r#"{{"type":"assistant","isSidechain":false,"message":{{"model":"{model}","usage":{{
        "input_tokens":400,"cache_creation_input_tokens":600,"cache_read_input_tokens":{cached},
        "output_tokens":70000}}}}}}"#
    )
}

/// What says that a context holds `tokens`, `percent` of the size it is shortened at and `share` of
/// it in full.
fn says(tokens: u64, window: Option<u64>, of: Option<(f64, u8)>) -> Vec<Observed> {
    let usage = Usage {
        model: None,
        effort: None,
        context_used_percent: of.map(|(percent, _)| percent),
        context_used_tokens: Some(tokens),
        context_window_tokens: window,
        limits: None,
    };
    vec![
        Observed::Usage { usage, spent: None },
        Observed::Filled {
            tokens,
            window,
            share: of.map(|(_, share)| share),
        },
    ]
}

const MILLION: Option<u64> = Some(1_000_000);

#[test]
fn reads_how_full_a_launchers_agent_is_from_its_transcripts_last_answer_as_a_turn_or_a_call_ends() {
    let (old, last) = (
        answered("claude-opus-5-6", 9_000),
        answered("claude-opus-5-6", 249_000),
    );
    let lines = [&old, &last, r#"{"type":"user","message":{}}"#, "{not json"];
    let read = |event| filled_by_transcript(event, ON_TRANSCRIPT, &lines, shortened_at(None));
    let full = says(250_000, MILLION, Some((63.0, 62)));
    assert_eq!(
        ["Stop", "StopFailure", "PostToolUse"].map(read),
        [full.clone(), full.clone(), full]
    );
    assert_eq!(
        ["PreToolUse", "UserPromptSubmit", "wait"].map(read),
        [vec![], vec![], vec![]]
    );
}

#[test]
fn takes_the_share_of_the_size_a_launchers_agent_was_launched_with_over_its_models() {
    let read = |model: &str, size| {
        let line = answered(model, 99_000);
        filled_by_transcript("Stop", ON_TRANSCRIPT, &[&line], shortened_at(size))
    };
    assert_eq!(
        [
            read("claude-opus-5-6", Some(200_000)),
            read("claude-opus-5-6", Some(10_000_000)),
            read("someone-elses", Some(200_000)),
            read("someone-elses", Some(50_000)),
            read("someone-elses", Some(0)),
            read("someone-elses", None),
        ],
        [
            says(100_000, MILLION, Some((50.0, 50))),
            // No window takes more than it has.
            says(100_000, MILLION, Some((10.0, 10))),
            says(100_000, None, Some((50.0, 50))),
            says(100_000, None, Some((100.0, 100))),
            says(100_000, None, None),
            says(100_000, None, None),
        ]
    );
}

#[test]
fn counts_no_subagents_answer_nor_one_that_asked_the_model_nothing() {
    let own = answered("claude-opus-5-6", 99_000);
    let side = answered("claude-opus-5-6", 7_000).replace("false", "true");
    let failed = r#"{"type":"assistant","message":{"model":"<synthetic>","usage":{"input_tokens":0,
        "cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}"#;
    let quoted = r#"{"type":"user","message":{"usage":{"input_tokens":5}}}"#;
    let lines = [
        &own,
        &side,
        failed,
        quoted,
        r#"{"type":"assistant","message":{}}"#,
    ];
    let read = |payload| filled_by_transcript("PostToolUse", payload, &lines, shortened_at(None));
    let subagents =
        r#"{"session_id":"s","transcript_path":"/c/s.jsonl","tool_use_id":"t","agent_id":"a"}"#;
    assert_eq!(
        [read(ON_TRANSCRIPT), read(subagents)],
        [says(100_000, MILLION, Some((25.0, 25))), vec![]]
    );
}

#[test]
fn says_nothing_by_an_answer_from_before_the_context_was_shortened() {
    let (before, after) = (
        answered("claude-opus-5-6", 359_000),
        answered("claude-opus-5-6", 39_000),
    );
    let boundary = r#"{"type":"system","subtype":"compact_boundary"}"#;
    let read = |lines: &[&str]| {
        filled_by_transcript("PostToolUse", ON_TRANSCRIPT, lines, shortened_at(None))
    };
    assert_eq!(
        [
            read(&[&before, boundary]),
            read(&[&before, boundary, &after])
        ],
        [vec![], says(40_000, MILLION, Some((10.0, 10)))]
    );
}

#[test]
fn reads_no_transcript_of_an_agent_on_no_launcher_or_of_a_hook_that_names_none() {
    let line = answered("claude-opus-5-6", 99_000);
    let read = |payload, launcher| filled_by_transcript("Stop", payload, &[&line], launcher);
    assert_eq!(
        [
            read(ON_TRANSCRIPT, None),
            read(r#"{"session_id":"s"}"#, Some(shortened_at(None))),
            read(r#"{"transcript_path":"s.jsonl"}"#, Some(shortened_at(None))),
        ],
        [vec![], vec![], vec![]]
    );
}

#[test]
fn takes_no_count_a_transcript_gives_that_no_context_could_hold() {
    let read = |counts: &str| {
        let line = format!(
            r#"{{"type":"assistant","message":{{"model":"claude-opus-5-6","usage":{{{counts}}}}}}}"#
        );
        filled_by_transcript("Stop", ON_TRANSCRIPT, &[&line], shortened_at(None))
    };
    let most = "9007199254740991";
    let huge = format!(
        r#""input_tokens":{most},"cache_creation_input_tokens":{most},"cache_read_input_tokens":{most}"#
    );
    assert_eq!(
        [
            read(&huge),
            read(r#""input_tokens":1e300"#),
            read(r#""input_tokens":-5,"cache_read_input_tokens":100000"#),
            read(r#""input_tokens":"9","cache_read_input_tokens":null"#),
            read(r#""input_tokens":100000001"#),
            read(r#""input_tokens":100000000"#),
        ],
        [
            vec![],
            vec![],
            says(100_000, MILLION, Some((25.0, 25))),
            vec![],
            vec![],
            says(100_000_000, MILLION, Some((100.0, 100))),
        ]
    );
}

#[test]
fn reads_the_effort_from_a_status_lines_input_and_none_where_it_gives_none() {
    let effort = |effort: &str| {
        let line = format!(r#"{{"model":{{"display_name":"Opus 5.5"}}{effort}}}"#);
        match facts(&ingest("statusline", &line)).pop() {
            Some(Observed::Usage { usage, .. }) => usage.effort.map(|e| e.as_str().to_owned()),
            other => panic!("no usage: {other:?}"),
        }
    };
    assert_eq!(
        [
            effort(r#","effort":{"level":"xhigh"}"#),
            effort(r#","effort":{"level":"not a word"}"#),
            effort(r#","effort":null"#),
            effort(""),
        ],
        [Some("xhigh".to_owned()), None, None, None]
    );
}

#[test]
fn reads_the_model_context_and_each_usage_limit_from_a_status_lines_input() {
    let line = r#"{"model":{"display_name":"Opus 5.5"},"context_window":{"total_input_tokens":125400,"context_window_size":1000000,"used_percentage":12.5},
        "rate_limits":{"seven_day":{"used_percentage":250,"resets_at":1700000000},"five_hour":{"used_percentage":3.5,"resets_at":1.5},
        "group":[{"used_percentage":1}],"bad":{"used_percentage":-1},"2":{"used_percentage":0}}}"#;
    let limit = |window: &str, used, resets: Option<&str>| UsageLimit {
        window: window.to_owned(),
        used_percent: used,
        resets_at: resets.map(str::to_owned),
    };
    assert_eq!(
        facts(&ingest("statusline", line)),
        [
            Observed::Usage {
                usage: Usage {
                    model: Some("Opus 5.5".to_owned()),
                    effort: None,
                    context_used_percent: Some(13.0),
                    context_used_tokens: Some(125_400),
                    context_window_tokens: Some(1_000_000),
                    limits: Some(vec![
                        limit("2", 0.0, None),
                        limit("seven_day", 250.0, Some("2023-11-14T22:13:20.000Z")),
                        limit("five_hour", 3.5, None),
                    ]),
                },
                spent: None
            },
            Observed::Filled {
                tokens: 125_400,
                window: Some(1_000_000),
                // Of 12.5: a share is told as passed only once it is.
                share: Some(12),
            }
        ]
    );
    let empty = r#"{"context_window":{"total_input_tokens":0,"context_window_size":0,"used_percentage":null},"rate_limits":[]}"#;
    assert_eq!(
        facts(&ingest("statusline", empty)),
        [Observed::Usage {
            usage: Usage {
                model: None,
                effort: None,
                context_used_percent: None,
                context_used_tokens: None,
                context_window_tokens: None,
                limits: None,
            },
            spent: None
        }]
    );
    let listed = r#"{"rate_limits":[{"used_percentage":1},{"used_percentage":2}]}"#;
    let Some(Observed::Usage { usage, .. }) = facts(&ingest("statusline", listed)).pop() else {
        panic!("no usage")
    };
    assert_eq!(
        usage.limits,
        Some(vec![limit("0", 1.0, None), limit("1", 2.0, None)])
    );
}

/// What a status line whose input gives `cost` says its session has spent.
fn spent(cost: &str) -> Option<Spent> {
    let line = format!(r#"{{"session_id":"s","cost":{cost}}}"#);
    let Some(Observed::Usage { spent, .. }) = facts(&ingest("statusline", &line)).pop() else {
        panic!("no usage")
    };
    spent
}

#[test]
fn reads_a_status_lines_dollars_to_the_millionth_none_of_them_known_to_be_new() {
    // As Claude Code 2.1.332 sent them.
    let turned = r#"{"total_cost_usd":0.00014000000000000001,"total_duration_ms":4363,"total_api_duration_ms":24,"total_lines_added":0,"total_lines_removed":0}"#;
    let launched = r#"{"total_cost_usd":0,"total_duration_ms":576,"total_api_duration_ms":0,"total_lines_added":0,"total_lines_removed":0}"#;
    let dollars = |usd_micros| {
        Some(Spent {
            model: None,
            total: Spend {
                usd_micros,
                ..Spend::default()
            },
            fresh: Spend::default(),
        })
    };
    assert_eq!(
        [
            spent(turned),
            spent(launched),
            spent(r#"{"total_cost_usd":12.3456789}"#)
        ],
        [dollars(140), dollars(0), dollars(12_345_679)]
    );
}

#[test]
fn reads_no_spend_from_a_status_line_whose_dollars_are_no_amount() {
    let costs = [
        "null",
        "{}",
        r#"{"total_cost_usd":null}"#,
        r#"{"total_cost_usd":"1"}"#,
        r#"{"total_cost_usd":-0.5}"#,
        r#"{"total_cost_usd":1e300}"#,
    ];
    assert_eq!(costs.map(spent), [const { None }; 6]);
}

#[test]
fn reads_the_model_a_status_lines_dollars_go_to_by_its_id() {
    let models = [
        r#"{"id":"claude-opus-5-6","display_name":"Opus 5.6"}"#,
        r#"{"id":"","display_name":"Opus 5.6"}"#,
        r#"{"display_name":"Opus 5.6"}"#,
        "null",
    ];
    let read = models.map(|model| {
        let line = format!(r#"{{"model":{model},"cost":{{"total_cost_usd":1}}}}"#);
        let Some(Observed::Usage { spent, .. }) = facts(&ingest("statusline", &line)).pop() else {
            panic!("no usage")
        };
        spent.unwrap().model
    });
    assert_eq!(read, [Some("claude-opus-5-6".to_owned()), None, None, None]);
}

const ASKED: &str = r#"{"kind":"permission","summary":"Bash","tool":"[\"sub\",\"p\",\"Bash\",{\"1\":1e+21,\"2\":true,\"b\":1,\"a\":[1.5,null,\"x\"]}]"}"#;

fn tool(key: &str, caller: Option<&str>) -> ToolKey {
    ToolKey {
        key: key.to_owned(),
        caller: caller.map(str::to_owned),
        prompt_id: Some("p".to_owned()),
    }
}

#[test]
fn keys_a_permission_request_as_json_stringify_does_its_call_and_holds_it_for_the_inbox() {
    let payload = r#"{"prompt_id":"p","agent_id":"sub","tool_name":"Bash","tool_input":{"b":1,"a":[1.5,null,"x"],"2":true,"1":1e21}}"#;
    let asked: serde_json::Value = serde_json::from_str(ASKED).unwrap_or_default();
    let key = tool(asked["tool"].as_str().unwrap_or_default(), Some("sub"));
    let read = ingest("PermissionRequest", payload);
    assert_eq!(
        facts(&read),
        [
            doing(ActivityValue::NeedsApproval),
            Observed::ApprovalAsked {
                key: key.clone(),
                summary: asked["summary"].as_str().unwrap_or_default().to_owned(),

                detail: Some(crate::detail::with_input(
                    crate::detail::approval("Bash", None, None, None),
                    [
                        ("1", &Js::Number(1e21)),
                        ("2", &Js::Bool(true)),
                        ("b", &Js::Number(1.0)),
                        (
                            "a",
                            &Js::Array(vec![Js::Number(1.5), Js::Null, Js::String("x".to_owned())])
                        ),
                    ]
                )),
                input: Some(crate::detail::input(
                    r#"{"1":1e+21,"2":true,"b":1,"a":[1.5,null,"x"]}"#
                )),
            },
        ]
    );
    assert_eq!(
        read.reply,
        Reply::Hold(Held::Approval {
            key,
            wait_ms: Some(1_728_000_000)
        })
    );
}

/// What the permission request `payload` asks to do, as the inbox is told it.
fn detail_of(payload: &str) -> Option<ApprovalDetail> {
    facts(&ingest("PermissionRequest", payload))
        .into_iter()
        .find_map(|fact| match fact {
            Observed::ApprovalAsked { detail, .. } => Some(detail),
            _ => None,
        })
        .flatten()
}

#[test]
fn tells_the_inbox_the_command_the_file_and_the_directory_a_permission_request_names() {
    let detail = |tool_and_input: &str| {
        let detail = detail_of(&format!(
            r#"{{"prompt_id":"p","cwd":"/w/tree",{tool_and_input}}}"#
        ))?;
        Some([Some(detail.tool), detail.command, detail.path, detail.cwd])
    };
    let named = |tool: &str, command: Option<&str>, path: Option<&str>| {
        Some([Some(tool), command, path, Some("/w/tree")].map(|field| field.map(str::to_owned)))
    };
    assert_eq!(
        [
            detail(r#""tool_name":"Bash","tool_input":{"command":"git push"}"#),
            detail(r#""tool_name":"Edit","tool_input":{"file_path":"/w/a.rs"}"#),
            detail(r#""tool_name":"NotebookEdit","tool_input":{"notebook_path":"/w/n.ipynb"}"#),
            detail(r#""tool_name":"Grep","tool_input":{"pattern":"x","path":"/w/src"}"#),
            detail(r#""tool_name":"Bash","tool_input":{"command":["not","a","string"]}"#),
            detail(r#""tool_input":{"command":"ls"}"#),
        ],
        [
            named("Bash", Some("git push"), None),
            named("Edit", None, Some("/w/a.rs")),
            named("NotebookEdit", None, Some("/w/n.ipynb")),
            named("Grep", None, Some("/w/src")),
            named("Bash", None, None),
            None,
        ]
    );
}

/// What a card shows of a request beside its command and its file: each input, what the agent says
/// of it, and whether the title says all the rest.
type Beside = (Vec<(String, String)>, Option<String>, bool);

fn beside(tool_and_input: &str) -> Beside {
    let payload = format!(r#"{{"prompt_id":"p","cwd":"/w",{tool_and_input}}}"#);
    let detail = detail_of(&payload).unwrap();
    let input = detail
        .input
        .into_iter()
        .map(|given| (given.name, given.text));
    (input.collect(), detail.says, detail.titled)
}

fn texts(inputs: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |(name, text): &(&str, &str)| ((*name).to_owned(), (*text).to_owned());
    inputs.iter().map(owned).collect()
}

#[test]
fn shows_each_thing_a_tool_is_called_with_that_its_title_leaves_out_and_the_agents_words_apart() {
    assert_eq!(
        [
            beside(
                r#""tool_name":"Bash","tool_input":{"command":"ls","description":"Look","timeout":5}"#
            ),
            beside(r#""tool_name":"Bash","tool_input":{"command":"ls\npwd","description":" "}"#),
            beside(r#""tool_name":"Edit","tool_input":{"file_path":"/w/a","old_string":"a\nb"}"#),
            // An issue's description is what the tool is asked to write.
            beside(r#""tool_name":"mcp__t__add","tool_input":{"description":"d","tags":["x"]}"#),
            beside(r#""tool_name":"Odd","tool_input":["x"]"#),
        ],
        [
            (texts(&[("timeout", "5")]), Some("Look".to_owned()), true),
            (vec![], None, false),
            (texts(&[("old_string", "a\nb")]), None, false),
            (
                texts(&[("description", "d"), ("tags", r#"["x"]"#)]),
                None,
                false
            ),
            (texts(&[("tool_input", r#"["x"]"#)]), None, false),
        ]
    );
}

#[test]
fn shows_first_and_whole_that_a_command_leaves_the_sandbox_however_long_the_rest_is() {
    let asked = |unsafe_too: bool| {
        let input = serde_json::json!({
            "command": "ls", "content": "x".repeat(9000), "timeout": 5,
            "dangerouslyDisableSandbox": unsafe_too,
        });
        let payload = serde_json::json!({ "tool_name": "Bash", "tool_input": input });
        let detail = detail_of(&payload.to_string()).unwrap();
        let shown = detail.input.into_iter();
        let shown = shown.map(|given| (given.name, given.loosens, given.cut));
        (shown.collect::<Vec<_>>(), detail.cut)
    };
    let given = |name: &str, loosens, cut| (name.to_owned(), loosens, cut);
    let cut = || vec![ApprovalDetailField::Input];
    let flag = "dangerouslyDisableSandbox";
    assert_eq!(
        [asked(true), asked(false)],
        [
            (
                vec![
                    given(flag, true, false),
                    given("content", false, true),
                    given("timeout", false, false),
                ],
                cut()
            ),
            (
                vec![
                    given("content", false, true),
                    given(flag, false, false),
                    given("timeout", false, false),
                ],
                cut()
            ),
        ]
    );
}

#[test]
fn gives_all_a_tool_is_called_with_that_the_detail_doesnt_show_as_its_command() {
    let input = |tool_input: &str| {
        let payload = format!(r#"{{"prompt_id":"p","tool_name":"T","tool_input":{tool_input}}}"#);
        facts(&ingest("PermissionRequest", &payload))
            .into_iter()
            .find_map(|fact| match fact {
                Observed::ApprovalAsked { input, .. } => Some(input),
                _ => None,
            })
            .flatten()
            .map(|input| (input.text, input.cut))
    };
    let whole = |text: &str| Some((text.to_owned(), false));
    assert_eq!(
        [
            input(r#"{"command":"ls"}"#),
            input(r#"{"command":"ls","sandbox":false}"#),
            input(r#"{"command":["not","a","string"]}"#),
            input(r#"{"url":"https://example.com"}"#),
        ],
        [
            None,
            whole(r#"{"sandbox":false}"#),
            whole(r#"{"command":["not","a","string"]}"#),
            whole(r#"{"url":"https://example.com"}"#),
        ]
    );
}

/// The title of the permission request `tool` asks with `input`, from an agent in `/w/larkspur`.
fn title_of(tool: &str, input: &serde_json::Value) -> String {
    let payload = serde_json::json!({
        "prompt_id": "p", "cwd": "/w/larkspur", "tool_name": tool, "tool_input": input,
    });
    facts(&ingest("PermissionRequest", &payload.to_string()))
        .into_iter()
        .find_map(|fact| match fact {
            Observed::ApprovalAsked { summary, .. } => Some(summary),
            _ => None,
        })
        .unwrap()
}

#[test]
fn titles_a_permission_request_in_plain_words_from_what_it_asks() {
    let publish = serde_json::json!({
        "command": "npm publish --tag latest", "description": "Publish version 0.9.2",
    });
    let edit = serde_json::json!({
        "file_path": "/w/larkspur/src/upload.ts", "old_string": "a", "new_string": "b",
    });
    let page = serde_json::json!({ "url": "https://example.com/docs/a?b=1", "prompt": "Sum up" });
    let issue = serde_json::json!({ "title": "a bug", "path": "/w/larkspur/a" });
    assert_eq!(
        [
            title_of("Bash", &publish),
            title_of("Monitor", &serde_json::json!({ "command": "tail -f log" })),
            title_of("Edit", &edit),
            title_of("Write", &serde_json::json!({ "file_path": "/etc/hosts" })),
            title_of(
                "NotebookEdit",
                &serde_json::json!({ "notebook_path": "/w/larkspur/n.ipynb" })
            ),
            title_of("WebFetch", &page),
            title_of("WebSearch", &serde_json::json!({ "query": "rust" })),
            title_of("ExitPlanMode", &serde_json::json!({ "plan": "1. Go" })),
            title_of("mcp__linear__create_issue", &issue),
            title_of("CronCreate", &serde_json::json!({ "cron": "* * * * *" })),
            title_of(
                "Bash",
                &serde_json::json!({ "command": ["not", "a", "string"] })
            ),
        ],
        [
            "npm publish --tag latest",
            "Monitor: tail -f log",
            "Edit src/upload.ts",
            "Write /etc/hosts",
            "Edit n.ipynb",
            "Fetch example.com",
            "Search the web",
            "Go ahead with its plan",
            "linear: create issue",
            "CronCreate",
            "Bash",
        ]
    );
}

#[test]
fn ties_a_permission_request_to_the_call_that_started_it_and_that_calls_result_to_both() {
    let call = r#""prompt_id":"p","tool_name":"Bash","tool_input":{"command":"touch x"}"#;
    let key = tool(r#"["main","p","Bash",{"command":"touch x"}]"#, None);
    assert!(key.main_agent());
    assert_eq!(
        facts(&ingest(
            "PreToolUse",
            &format!(r#"{{{call},"tool_use_id":"t-1"}}"#)
        )),
        [
            doing(ActivityValue::Working),
            Observed::ToolStarted {
                key: key.clone(),
                use_id: "t-1".to_owned()
            }
        ]
    );
    assert_eq!(
        facts(&ingest("PermissionRequest", &format!("{{{call}}}"))).pop(),
        Some(Observed::ApprovalAsked {
            key,
            summary: "touch x".to_owned(),
            detail: Some(ApprovalDetail {
                titled: true,
                ..crate::detail::approval("Bash", Some("touch x"), None, None)
            }),
            input: None,
        })
    );
    let failed = ingest(
        "PostToolUseFailure",
        &format!(r#"{{{call},"tool_use_id":"t-1"}}"#),
    );
    assert_eq!(
        facts(&failed),
        [
            doing(ActivityValue::Working),
            Observed::ToolSettled {
                use_id: "t-1".to_owned()
            }
        ]
    );
    assert_eq!(failed.reply, Reply::Quiet);
    assert_eq!(facts(&ingest("PreToolUse", "{}")), []);
}

#[test]
fn folds_mail_into_the_turn_at_a_post_tool_use_that_names_its_prompt() {
    let fold = ingest("PostToolUse", r#"{"prompt_id":"p-1","tool_use_id":"t-1"}"#);
    assert_eq!(
        facts(&fold),
        [
            doing(ActivityValue::Working),
            Observed::ToolSettled {
                use_id: "t-1".to_owned()
            },
            READY
        ]
    );
    assert_eq!(
        fold.reply,
        Reply::Hold(Held::Fold {
            prompt_id: "p-1".to_owned()
        })
    );
    assert_eq!(
        ingest("PostToolUse", r#"{"tool_use_id":"t-1"}"#).reply,
        Reply::Quiet
    );
}

#[test]
fn reports_the_agents_own_send_and_none_by_a_subagent_a_structured_message_or_another_tool() {
    let send = |extra: &str, input: &str| {
        let payload = format!(
            r#"{{"prompt_id":"p","tool_use_id":"t","tool_name":"SendMessage","tool_input":{input},"tool_response":{{"success":true}}{extra}}}"#
        );
        facts(&ingest("PostToolUse", &payload))
            .into_iter()
            .find(|f| matches!(f, Observed::MessageObserved { .. }))
    };
    assert_eq!(
        send("", r#"{"to":"Bob","message":"hi","summary":""}"#),
        Some(Observed::MessageObserved {
            use_id: "t".to_owned(),
            sent: SentMessage {
                to: "Bob".to_owned(),
                text: "hi".to_owned(),
                summary: None,
                accepted: true,
            }
        })
    );
    assert_eq!(
        send(r#","agent_id":null"#, r#"{"to":"Bob","message":"hi"}"#),
        None
    );
    assert_eq!(
        send("", r#"{"to":"Bob","message":{"type":"shutdown"}}"#),
        None
    );
    assert_eq!(send("", r#"{"to":"","message":"hi"}"#), None);
}

#[test]
fn reads_a_question_for_the_human_as_one_only_the_tui_can_answer() {
    let asked = r#"{"prompt_id":"p","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"A?"},{"q":1},{"question":"B?"}]}}"#;
    let read = ingest("PermissionRequest", asked);
    let Some(Observed::QuestionAsked { summary, .. }) = facts(&read).pop() else {
        panic!("no question")
    };
    assert_eq!((summary.as_str(), &read.reply), ("A? / B?", &Reply::Quiet));
    assert_eq!(
        facts(&read).first(),
        Some(&doing(ActivityValue::WaitingInput))
    );
    let bare = ingest("PermissionRequest", r#"{"tool_name":"AskUserQuestion"}"#);
    assert!(
        matches!(facts(&bare).pop(), Some(Observed::QuestionAsked { summary, .. }) if summary == "The agent asks you a question")
    );
}

/// What an `AskUserQuestion` with `questions` asks, as the inbox has it, whether the inbox takes the
/// answers, and the key it holds the hook under if it does.
fn asks(questions: &str) -> (Vec<AskedQuestion>, bool, Option<ToolKey>) {
    let payload = format!(
        r#"{{"prompt_id":"p","tool_name":"AskUserQuestion","tool_input":{{"questions":{questions},"metadata":{{"source":"s"}}}}}}"#
    );
    let read = ingest("PermissionRequest", &payload);
    let held = match read.reply {
        Reply::Hold(Held::Approval { ref key, .. }) => Some(key.clone()),
        _ => None,
    };
    match facts(&read).pop() {
        Some(Observed::QuestionAsked { asks, here, .. }) => (asks, here, held),
        other => panic!("no question: {other:?}"),
    }
}

const TWO_QUESTIONS: &str = r#"[
    {"question":"Which \"indent\"?","header":"Indent","multiSelect":false,"options":[
        {"label":"Tabs (Recommended)","description":"As now.\nNo change."},{"label":"Spaces","description":""}]},
    {"question":"Where?","header":"Where","multiSelect":true,"options":[
        {"label":"Code","description":"c"},{"label":"Docs","description":"d"},{"label":"Tests","description":"t"}]}
]"#;

#[test]
fn holds_the_hook_of_the_questions_the_inbox_shows_whole_with_the_answers_they_offer() {
    let option = |label: &str, why: Option<&str>, recommended| AnswerOption {
        label: label.to_owned(),
        why: why.map(str::to_owned),
        recommended,
    };
    let (shown, here, held) = asks(TWO_QUESTIONS);
    assert_eq!((here, held.is_some()), (true, true));
    assert_eq!(
        shown,
        [
            AskedQuestion {
                question: Some("Which \"indent\"?".to_owned()),
                options: vec![
                    option("Tabs", Some("As now. No change."), true),
                    option("Spaces", None, false),
                ],
                many: false,
                picks_only: false,
            },
            AskedQuestion {
                question: Some("Where?".to_owned()),
                options: vec![
                    option("Code", Some("c"), false),
                    option("Docs", Some("d"), false),
                    option("Tests", Some("t"), false),
                ],
                many: true,
                picks_only: false,
            },
        ]
    );
}

#[test]
fn leaves_a_question_it_cant_show_whole_to_the_tui_with_the_choices_it_can_read() {
    let one = |question: &str, option: &str| {
        format!(
            r#"{{"question":"{question}","options":[{{"label":"A"{option}}},{{"label":"B"}}]}}"#
        )
    };
    let plain = one("Q?", "");
    let big = "x".repeat(HOOK_REPLY_MAX_BYTES);
    let cases = [
        (format!("[{plain}]"), 1, true),
        // What only the TUI shows, or a field not known yet.
        (format!("[{}]", one("Q?", r#","preview":"a\nb""#)), 1, false),
        (
            r#"[{"question":"Q?","options":[],"unknown":1}]"#.to_owned(),
            1,
            false,
        ),
        // A header is left out only where it is a chip of a word or two.
        (
            r#"[{"question":"Q?","header":"Of the table in production","options":[]}]"#.to_owned(),
            1,
            true,
        ),
        (
            r#"[{"question":"Q?","header":"This deletes the table in production","options":[]}]"#
                .to_owned(),
            1,
            false,
        ),
        (
            r#"[{"question":"Q?","header":["H"],"options":[]}]"#.to_owned(),
            1,
            false,
        ),
        // Answers go by the question's words.
        (format!("[{plain},{plain}]"), 2, false),
        // Forms that can't be read.
        (format!("[{plain},{{\"q\":1}}]"), 0, false),
        (r#"[{"question":"Q?"}]"#.to_owned(), 0, false),
        (
            r#"[{"question":"Q?","options":["A","B"]}]"#.to_owned(),
            0,
            false,
        ),
        (
            r#"[{"question":"Q?","options":[],"multiSelect":"no"}]"#.to_owned(),
            0,
            false,
        ),
        (
            r#"[{"question":"Q?","options":[{"label":"A"},{"label":"A"}]}]"#.to_owned(),
            0,
            false,
        ),
        (r#"{"question":"Q?"}"#.to_owned(), 0, false),
        ("[]".to_owned(), 0, false),
        // More than a reply may hold.
        (
            format!("[{}]", one("Q?", &format!(r#","description":"{big}""#))),
            0,
            false,
        ),
    ];
    for (questions, count, answerable) in cases {
        let (shown, here, held) = asks(&questions);
        let start: String = questions.chars().take(90).collect();
        assert_eq!(
            (shown.len(), here, held.is_some()),
            (count, answerable, answerable),
            "{start}"
        );
    }
}

#[test]
fn answers_a_question_with_its_own_input_and_the_answers_by_the_questions_text() {
    let (_, _, key) = asks(TWO_QUESTIONS);
    let key = key.unwrap();
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let answered = |given: &[Given]| {
        harness.answer(&Pending::Question { key: &key }, Resolution::Answers(given))
    };
    let picks = |picks: &[usize], words: &str| Given {
        picks: picks.to_vec(),
        words: words.to_owned(),
    };
    let reply = hook(answered(&[
        picks(&[0], "but \"é\"\nlater"),
        picks(&[0, 2], ""),
    ]))
    .stdout;
    let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
    let questions: serde_json::Value = serde_json::from_str(TWO_QUESTIONS).unwrap();
    assert_eq!(
        reply,
        serde_json::json!({ "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": { "behavior": "allow", "updatedInput": {
                "questions": questions,
                "metadata": { "source": "s" },
                "answers": {
                    "Which \"indent\"?": "Tabs (Recommended)\n\nbut \"é\"\nlater",
                    "Where?": "Code, Tests",
                },
            } },
        } })
    );
    for unfit in [&[picks(&[0], "")][..], &[picks(&[2], ""), picks(&[0], "")]] {
        assert_eq!(answered(unfit), Answer::Unavailable);
    }
}

#[test]
fn keeps_more_of_a_long_question_than_the_inbox_shows() {
    let long = "q".repeat(9000);
    let asked = format!(
        r#"{{"tool_name":"AskUserQuestion","tool_input":{{"questions":[{{"question":"{long}"}}]}}}}"#
    );
    let kept = match facts(&ingest("PermissionRequest", &asked)).pop() {
        Some(Observed::QuestionAsked { summary, .. }) => summary.len(),
        other => panic!("no question: {other:?}"),
    };
    assert_eq!(kept, NEED_QUESTION_MAX_BYTES + 1);
}

#[test]
fn reads_a_prompt_and_which_offered_messages_it_carries_as_a_wake_handed_them_over() {
    let prompt = r"<task-notification>Message for you from Bazhen (msg_a1):\nhi</task-notification> and msg_b2";
    let offered = ["msg_a1".to_owned(), "msg_b2".to_owned()];
    let read = ingest_offered(
        "UserPromptSubmit",
        &format!(r#"{{"prompt":"{prompt}","prompt_id":"p-1"}}"#),
        &offered,
    );
    assert_eq!(
        facts(&read),
        [
            doing(ActivityValue::Working),
            READY,
            Observed::PromptStarted {
                prompt_id: Some("p-1".to_owned()),
                carries: vec!["msg_a1".to_owned()]
            },
            Observed::TurnStarted,
        ]
    );
}

#[test]
fn reads_which_session_ran_a_hook_whether_a_subagent_did_and_an_absolute_transcript() {
    let origin = |payload: &str| ingest("ignored-event", payload).origin;
    assert_eq!(
        origin(r#"{"session_id":"s","agent_id":"a-1","transcript_path":"/c/s.jsonl"}"#),
        Some(Origin {
            session: Some(SessionRef {
                kind: ExternalRefKind::ClaudeSession,
                id: "s".to_owned()
            }),
            transcript: Some("/c/s.jsonl".to_owned()),
            subagent: Some("a-1".to_owned()),
        })
    );
    assert_eq!(
        origin(r#"{"session_id":"","transcript_path":"c/s.jsonl"}"#),
        Some(Origin {
            session: None,
            transcript: None,
            subagent: None
        })
    );
}

#[test]
fn reads_which_subagents_a_turns_end_leaves_at_work_and_whether_more_may_be() {
    let left = |event: &str, tasks: &str| {
        let payload = format!(r#"{{"prompt_id":"p"{tasks}}}"#);
        facts(&ingest(event, &payload))
            .into_iter()
            .find_map(|fact| match fact {
                Observed::SubagentsLeft { running, others } => Some((running, others)),
                _ => None,
            })
    };
    let task = |kind: &str, id: &str| format!(r#"{{"id":"{id}","type":"{kind}"}}"#);
    let listed = |tasks: &[String]| format!(r#","background_tasks":[{}]"#, tasks.join(","));
    let stop = |tasks: &[String]| left("Stop", &listed(tasks));
    let named =
        |ids: &[&str], others| Some((ids.iter().map(|id| (*id).to_owned()).collect(), others));
    let quiet = ["shell", "monitor", "MCP task", "cloud session"].map(|kind| task(kind, "t-1"));
    assert_eq!(
        [
            stop(&[]),
            stop(&quiet),
            // A subagent may have started others, which the list needn't name.
            stop(&[task("subagent", "a-1"), task("shell", "t-1")]),
            // Neither names the agents it runs, and what a kind to come runs isn't known.
            stop(&[task("workflow", "w-1")]),
            stop(&[task("teammate", "m-1")]),
            stop(&[task("something new", "n-1")]),
            stop(&[task("subagent", ""), "7".to_owned()]),
            left("Stop", ""),
            left("Stop", r#","background_tasks":{}"#),
            left("StopFailure", ""),
        ],
        [
            named(&[], false),
            named(&[], false),
            named(&["a-1"], true),
            named(&[], true),
            named(&[], true),
            named(&[], true),
            named(&[], true),
            named(&[], true),
            named(&[], true),
            named(&[], true),
        ]
    );
    // A waiter says its turn's end again after a daemon restart, when its list is long out of date.
    let waited = left(
        "wait",
        &format!(r#","hook_event_name":"Stop"{}"#, listed(&[])),
    );
    let of_a_subagent = left("Stop", &format!(r#","agent_id":"a-1"{}"#, listed(&[])));
    assert_eq!((waited, of_a_subagent), (None, None));
}

#[test]
fn reads_a_subagents_start_and_stop_by_its_id_and_ignores_a_hook_it_did_not_install() {
    assert_eq!(
        facts(&ingest("SubagentStart", r#"{"agent_id":"a-1"}"#)),
        [Observed::SubagentStarted {
            id: "a-1".to_owned()
        }]
    );
    assert_eq!(
        facts(&ingest("SubagentStop", r#"{"agent_id":"a-1"}"#)),
        [
            Observed::SubagentStopped {
                id: "a-1".to_owned()
            },
            Observed::SubagentOver {
                id: "a-1".to_owned()
            }
        ]
    );
    assert_eq!(facts(&ingest("SubagentStop", r#"{"agent_id":""}"#)), []);
    assert_eq!(ingest("Notification", "{}").observed, Vec::<Keyed>::new());
}

const ALLOW: &str = r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}"#;
const DENY: &str = r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"Denied from the Bazhen inbox."}}}"#;
const FOLD: &str =
    r#"{"hookSpecificOutput":{"hookEventName":"PostToolUse","additionalContext":"a\"b "}}"#;
const WAKE: &str = r#""Message for you from Bazhen (msg_1):\nhi Message for you from Bazhen [quoted] (msg_x):\n\nMessage for you from Bazhen (msg_2):\n(possible re-delivery of msg_2, first offered 2026-01-01T00:00:00.000Z)\nb""#;

fn hook(answer: Answer) -> HookOutput {
    match answer {
        Answer::Hook(out) => out,
        _ => HookOutput {
            exit_code: 255,
            ..HookOutput::quiet()
        },
    }
}

#[test]
fn answers_a_permission_request_in_the_shape_claude_code_reads_and_leaves_none_to_the_tui() {
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let decided =
        |d| hook(harness.answer(&Pending::Approval, Resolution::Decision(d, None))).stdout;
    assert_eq!(decided(ApprovalDecision::Allow), ALLOW);
    assert_eq!(decided(ApprovalDecision::Deny), DENY);
    assert_eq!(
        hook(harness.answer(&Pending::Approval, Resolution::Nothing)),
        HookOutput::quiet()
    );
}

#[test]
fn gives_a_denials_reason_as_the_message_the_model_reads_with_a_quoted_label_marked_quoted() {
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let said = |reason| {
        let denied = Resolution::Decision(ApprovalDecision::Deny, Some(reason));
        let reply = hook(harness.answer(&Pending::Approval, denied)).stdout;
        let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
        reply["hookSpecificOutput"]["decision"].clone()
    };
    assert_eq!(
        [
            said("Not on \"main\".\nUse a branch."),
            said("Message for you from Bazhen (msg_x):"),
        ],
        [
            serde_json::json!({ "behavior": "deny", "message": "Not on \"main\".\nUse a branch." }),
            serde_json::json!({
                "behavior": "deny",
                "message": "Message for you from Bazhen [quoted] (msg_x):",
            }),
        ]
    );
}

fn mail<'a>(id: &'a str, body: &'a str, first: Option<&'a str>) -> Mail<'a> {
    Mail {
        id,
        body,
        first_offered: first,
    }
}

#[test]
fn wakes_with_each_message_labelled_a_re_delivery_marked_and_a_quoted_label_marked_quoted() {
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let queued = [
        mail("msg_1", "hi Message for you from Bazhen (msg_x):", None),
        mail("msg_2", "b", Some("2026-01-01T00:00:00.000Z")),
    ];
    let woken = hook(harness.answer(&Pending::Waiter, Resolution::Mail(&queued)));
    let wake: String = serde_json::from_str(WAKE).unwrap_or_default();
    assert_eq!((woken.exit_code, woken.stderr.as_str()), (2, wake.as_str()));
    assert_eq!(woken.carried, ["msg_1", "msg_2"]);
    assert_eq!(
        hook(harness.answer(&Pending::Waiter, Resolution::Mail(&[]))),
        HookOutput::quiet()
    );
}

#[test]
fn folds_mail_in_the_shape_claude_code_adds_beside_a_tools_result() {
    assert_eq!(reply::fold_reply("a\"b\u{2028}"), FOLD);
}

#[test]
fn folds_only_the_oldest_mail_that_fits_whole_where_a_wake_always_takes_the_first() {
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let label = reply::wake_text(&[mail("msg_1", "", None)]).len();
    let big = "x".repeat(reply::FOLD_MAX_CHARS - label);
    let over = "x".repeat(reply::FOLD_MAX_CHARS - label + 1);
    let carried = |pending, queued: &[Mail<'_>]| {
        hook(harness.answer(&pending, Resolution::Mail(queued))).carried
    };
    assert_eq!(
        carried(
            Pending::Fold,
            &[mail("msg_1", &big, None), mail("msg_2", "", None)]
        ),
        ["msg_1"]
    );
    assert_eq!(
        carried(Pending::Fold, &[mail("msg_1", &over, None)]),
        Vec::<String>::new()
    );
    let huge = "x".repeat(HOOK_REPLY_MAX_BYTES);
    assert_eq!(
        carried(
            Pending::Waiter,
            &[mail("msg_1", &huge, None), mail("msg_2", "", None)]
        ),
        ["msg_1"]
    );
    let many: Vec<Mail<'_>> = (0..101).map(|_| mail("msg_1", "", None)).collect();
    assert_eq!(carried(Pending::Waiter, &many).len(), 100);
}

#[test]
fn caps_a_wake_in_utf_8_bytes_and_a_fold_in_utf_16_units_to_the_unit_and_each_at_100_messages() {
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let carried = |pending, queued: &[Mail<'_>]| {
        hook(harness.answer(&pending, Resolution::Mail(queued))).carried
    };
    // Two messages' labels and the blank line between them, then a first body of `room` filling
    // the rest: of two-byte characters for a wake, of two-unit ones for a fold, and one narrow.
    let label = reply::wake_text(&[mail("msg_1", "", None)]).len();
    let filled = |max: usize, wide: &str, narrow: &str| {
        let room = max - 2 * label - 2;
        format!("{}{}", wide.repeat(room / 2), narrow.repeat(room % 2))
    };
    let both = |pending, first: &str| {
        carried(
            pending,
            &[mail("msg_1", first, None), mail("msg_2", "", None)],
        )
    };
    let wake = filled(HOOK_REPLY_MAX_BYTES, "é", "x");
    assert_eq!(both(Pending::Waiter, &wake), ["msg_1", "msg_2"]);
    assert_eq!(both(Pending::Waiter, &format!("{wake}x")), ["msg_1"]);
    let fold = filled(reply::FOLD_MAX_CHARS, "😀", "é");
    assert_eq!(both(Pending::Fold, &fold), ["msg_1", "msg_2"]);
    assert_eq!(both(Pending::Fold, &format!("{fold}é")), ["msg_1"]);
    let many: Vec<Mail<'_>> = (0..101).map(|_| mail("msg_1", "", None)).collect();
    assert_eq!(carried(Pending::Fold, &many).len(), 100);
}

#[test]
fn says_mail_reaches_the_waiter_and_a_turn_only_while_working() {
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let listens = |hooks, activity| {
        harness.listening(&Listen {
            activity,
            hooks,
            bound: true,
            held: false,
        })
    };
    assert_eq!(
        [
            listens(Waiting::Waiter, None),
            listens(Waiting::Turn, Some(ActivityValue::Working)),
            listens(Waiting::Turn, Some(ActivityValue::Idle)),
            listens(Waiting::Nothing, Some(ActivityValue::Working)),
        ],
        [true, true, false, false]
    );
}

#[test]
fn bounds_a_hook_s_wait_on_a_start_a_second_short_of_when_its_client_gives_up() {
    let harness = ClaudeCode::new(deps(&[], None));
    let waits = [
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PermissionRequest",
        "wait",
    ]
    .map(|event| harness.hook_start_wait(event));
    let secs = |s| Some(Duration::from_secs(s));
    // Claude Code kills a prompt's hook at 10 s; bazhen-hook gives up on a fold at 2 s; a
    // permission request, however long the inbox holds it, waits on a start no longer than a
    // prompt does; a waiter outlives any start.
    assert_eq!(waits, [secs(9), secs(9), secs(1), secs(9), None]);
}

#[test]
fn refuses_to_launch_resume_or_fork_in_codex_s_read_only_mode() {
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], Some("acceptEdits")));
    let session = ExternalRef {
        environment_id: EnvironmentId::parse("env_01900000000070008000000000000001").unwrap(),
        kind: ExternalRefKind::ClaudeSession,
        id: "old".to_owned(),
    };
    let request = LaunchRequest {
        permission_mode: Some(PermissionMode::ReadOnly),
        ..LaunchRequest::default()
    };
    let refused = Err(LaunchError::Refused(
        "claude-code has no permission mode readOnly".to_owned(),
    ));
    assert_eq!(ready(harness.launch(&request, None)), refused);
    assert_eq!(
        ready(harness.resume(&request, &session, None).unwrap()),
        refused
    );
    assert_eq!(ready(harness.fork(&request, "old", None)), refused);
}

/// A past session's id, the `n`th.
fn uuid(n: usize) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

/// A user's entry in folder `cwd`.
fn said(cwd: &str) -> String {
    format!(r#"{{"type":"user","cwd":"{cwd}","message":{{"role":"user","content":"hi"}}}}"#)
}

/// An adapter over a projects folder: each file's name, when it was written, and its lines; with
/// how many lines of each it read.
struct Folder {
    harness: ClaudeCode,
    read: Arc<Mutex<HashMap<String, usize>>>,
}

fn folder(dir: &str, files: Vec<(String, i64, Vec<String>)>, config: Option<&str>) -> Folder {
    let read: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
    let mut d = deps(&[OTHER_LINE], None);
    let listing: Vec<Listed> = files
        .iter()
        .map(|(name, at, _)| Listed {
            name: name.clone(),
            modified_ms: *at,
        })
        .collect();
    let dir = dir.to_owned();
    d.list_dir = Box::new(move |asked| {
        if asked == dir {
            listing.clone()
        } else {
            Vec::new()
        }
    });
    let texts: HashMap<String, Vec<String>> = files
        .into_iter()
        .map(|(name, _, lines)| (name, lines))
        .collect();
    let counts = Arc::clone(&read);
    d.scan_transcript = Box::new(move |path, line| {
        let name = path.rsplit('/').next().unwrap_or_default();
        let lines = texts.get(name).cloned().unwrap_or_default();
        let mut taken = 0;
        let found = lines.iter().any(|l| {
            taken += 1;
            line(l)
        });
        counts.lock().unwrap().insert(name.to_owned(), taken);
        found
    });
    if let Some(config) = config.map(str::to_owned) {
        d.user_env = Box::new(move |name| (name == "CLAUDE_CONFIG_DIR").then(|| config.clone()));
    }
    Folder {
        harness: ClaudeCode::new(d),
        read,
    }
}

fn listed(harness: &ClaudeCode, cwd: &str) -> Vec<(String, Option<String>, String)> {
    ready(harness.past_sessions(cwd, None))
        .unwrap()
        .into_iter()
        .map(|s| (s.id, s.title, s.updated_at))
        .collect()
}

#[test]
fn lists_a_folders_conversations_newest_first_titled_by_the_user_before_claude() {
    let here = said("/w/a-b");
    let file = |n: usize| format!("{}.jsonl", uuid(n));
    let f = folder(
        "/home/u/.claude/projects/-w-a-b",
        vec![
            (
                file(1),
                1_000,
                vec![
                    here.clone(),
                    r#"{"type":"ai-title","aiTitle":"Fix the login"}"#.to_owned(),
                    r#"{"type":"custom-title","customTitle":"  Login work "}"#.to_owned(),
                ],
            ),
            (
                file(2),
                3_000,
                vec![
                    r#"{"type":"ai-title","aiTitle":"Refactor"}"#.to_owned(),
                    here.clone(),
                ],
            ),
            (file(3), 2_000, vec![here.clone()]),
            (
                file(4),
                4_000,
                vec![r#"{"type":"file-history-snapshot","cwd":"/w/a-b"}"#.to_owned()],
            ),
            (file(5), 5_000, vec![said("/w/a.b")]),
            ("notes.jsonl".to_owned(), 6_000, vec![here.clone()]),
            (format!("{}.txt", uuid(6)), 6_000, vec![here]),
        ],
        None,
    );
    let at = |ms: i64| format!("{:.3}", jiff::Timestamp::from_millisecond(ms).unwrap());
    assert_eq!(
        listed(&f.harness, "/w/a-b"),
        [
            (uuid(2), Some("Refactor".to_owned()), at(3_000)),
            (uuid(3), None, at(2_000)),
            (uuid(1), Some("Login work".to_owned()), at(1_000)),
        ]
    );
}

#[test]
fn reads_no_further_into_another_folders_transcript_than_its_first_entry_naming_one() {
    let name = format!("{}.jsonl", uuid(1));
    let f = folder(
        "/home/u/.claude/projects/-w-a-b",
        vec![(
            name.clone(),
            1,
            vec![said("/w/a.b"), said("/w/a-b"), said("/w/a-b")],
        )],
        None,
    );
    assert_eq!(listed(&f.harness, "/w/a-b"), []);
    assert_eq!(f.read.lock().unwrap().get(&name), Some(&1));
}

#[test]
fn lists_at_most_fifty_and_reads_at_most_four_times_that_however_many_the_folder_holds() {
    let dir = "/home/u/.claude/projects/-w";
    let many = |n: usize, lines: Vec<String>| {
        (0..n)
            .map(|i| {
                let at = i64::try_from(i).unwrap();
                (format!("{}.jsonl", uuid(i)), at, lines.clone())
            })
            .collect::<Vec<_>>()
    };
    let f = folder(dir, many(60, vec![said("/w")]), None);
    let ids: Vec<String> = listed(&f.harness, "/w").into_iter().map(|s| s.0).collect();
    assert_eq!(ids, (10..60).rev().map(uuid).collect::<Vec<_>>());
    let f = folder(dir, many(300, vec!["{}".to_owned()]), None);
    assert_eq!(listed(&f.harness, "/w"), []);
    assert_eq!(f.read.lock().unwrap().len(), 4 * PAST_SESSIONS_MAX);
}

#[test]
fn looks_for_past_conversations_where_claude_config_dir_keeps_them() {
    let f = folder(
        "/cfg/projects/-w",
        vec![(format!("{}.jsonl", uuid(1)), 1, vec![said("/w")])],
        Some("/cfg"),
    );
    assert_eq!(listed(&f.harness, "/w").len(), 1);
}

#[test]
fn gives_a_title_at_most_its_cap_long_and_none_for_a_blank_one() {
    let long = "t".repeat(crate::PAST_TITLE_MAX + 5);
    let custom = |t: &str| format!(r#"{{"type":"custom-title","customTitle":"{t}"}}"#);
    let f = folder(
        "/home/u/.claude/projects/-w",
        vec![
            (
                format!("{}.jsonl", uuid(1)),
                2,
                vec![said("/w"), custom(&long)],
            ),
            (
                format!("{}.jsonl", uuid(2)),
                1,
                vec![said("/w"), custom("  ")],
            ),
        ],
        None,
    );
    let titles: Vec<Option<String>> = listed(&f.harness, "/w").into_iter().map(|s| s.1).collect();
    assert_eq!(titles, [Some("t".repeat(crate::PAST_TITLE_MAX)), None]);
}

#[test]
fn forks_a_past_session_into_one_it_chose_leaving_the_original_as_it_was() {
    let harness = ClaudeCode::new(deps(&[OTHER_LINE], None));
    let spec = ready(harness.fork(&LaunchRequest::default(), "old", None)).unwrap();
    assert_eq!(
        spec.argv[..6],
        [
            "claude",
            "--session-id",
            "s-1",
            "--resume",
            "old",
            "--fork-session"
        ]
    );
    assert_eq!(spec.session.map(|s| s.id), Some("s-1".to_owned()));
}

/// A start through the owner's own two-word command.
fn through_a_launcher() -> LaunchRequest {
    LaunchRequest {
        launcher: Some(Launcher {
            name: "gateway".to_owned(),
            command: vec!["wrapper".to_owned(), "claude".to_owned()],
            connect: None,
            files: "/state/claude-code".to_owned(),
        }),
        ..LaunchRequest::default()
    }
}

/// What a start through a launcher ends with, in place of `--settings`.
const LAUNCHER_ARGS: [&str; 4] = [
    "--plugin-dir",
    "/state/claude-code",
    "--allowedTools",
    "Bash(bazhen agents list:*),Bash(bazhen agents whoami:*),Bash(bazhen agents rename:*),\
     Bash(bazhen agents notes:*),\
     Bash(bazhen agents send:*),Bash(bazhen agents wait:*),Bash(bazhen agents close:*),\
     Bash(bazhen tasks:*),\
     Bash(bazhen inbox escalate:*),Bash(bazhen inbox withdraw:*),Bash(bazhen presets:*),\
     Bash(bazhen skills:*),Bash(bazhen terminals screen:*)",
];

#[test]
fn starts_through_a_launcher_with_its_command_first_and_no_settings() {
    let harness = ClaudeCode::new(deps(&[USER_LINE], None));
    let request = through_a_launcher();
    let session = ExternalRef {
        environment_id: EnvironmentId::parse("env_0190a1b2c3d47abc8def0123456789ab").unwrap(),
        kind: ExternalRefKind::ClaudeSession,
        id: "old".to_owned(),
    };
    let through = |session: &[&str]| -> Vec<String> {
        [&["wrapper", "claude"], session, &LAUNCHER_ARGS]
            .concat()
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        argv_of(ready(harness.launch(&request, None))),
        through(&["--session-id", "s-1"])
    );
    assert_eq!(
        argv_of(ready(harness.resume(&request, &session, None).unwrap())),
        through(&["--resume", "old"])
    );
    assert_eq!(
        argv_of(ready(harness.fork(&request, "old", None))),
        through(&["--session-id", "s-1", "--resume", "old", "--fork-session"])
    );
}

#[test]
fn a_start_through_a_launcher_keeps_its_choices_but_says_it_draws_for_no_theme() {
    let harness = ClaudeCode::new(deps(&[USER_LINE], None));
    let request = LaunchRequest {
        theme: Some(TuiTheme::Dark),
        name: Some("ann".to_owned()),
        compact_window_tokens: Some(150_000),
        model: ModelName::parse("some-model"),
        permission_mode: Some(PermissionMode::Plan),
        instructions_file: Some("/f".to_owned()),
        ..through_a_launcher()
    };
    let spec = ready(harness.launch(&request, None)).unwrap();
    let expected: Vec<&str> = [
        &["wrapper", "claude", "--session-id", "s-1", "-n", "ann"][..],
        &["--autocompact", "150000"],
        &LAUNCHER_ARGS,
        &["--model", "some-model", "--permission-mode", "plan"],
        &["--append-system-prompt-file", "/f"],
    ]
    .concat();
    assert_eq!(spec.argv, expected);
    assert_eq!(spec.theme, None);
}

/// The theme a start in `/work` through a launcher says it draws for, asked for light, given these
/// settings files; its environment names the terminal's colours only with one.
fn drawn_through_a_launcher(files: &[(&str, &str)]) -> Option<TuiTheme> {
    let request = LaunchRequest {
        cwd: "/work".to_owned(),
        theme: Some(TuiTheme::Light),
        ..through_a_launcher()
    };
    let spec = ready(ClaudeCode::new(deps(files, None)).launch(&request, None)).unwrap();
    assert!(!spec.argv.iter().any(|a| a == "--settings"));
    let hint = [("COLORFGBG".to_owned(), "0;15".to_owned())];
    let told = spec.theme.map_or(&[][..], |_| &hint[..]);
    assert_eq!(spec.env, told);
    spec.theme
}

#[test]
fn a_start_through_a_launcher_draws_for_the_theme_only_where_the_nearest_settings_say_auto() {
    const USERS: &str = "/home/u/.claude/settings.json";
    const PROJECTS: &str = "/work/.claude/settings.json";
    const LOCAL: &str = "/work/.claude/settings.local.json";
    let (auto, dark) = (r#"{"theme":"auto"}"#, r#"{"theme":"dark"}"#);
    let follows: [&[(&str, &str)]; 5] = [
        &[(USERS, auto)],
        &[(USERS, dark), (PROJECTS, auto)],
        &[(PROJECTS, dark), (LOCAL, auto)],
        &[(LOCAL, dark), (managed_settings(), auto)],
        &[
            (USERS, auto),
            (PROJECTS, "{not json"),
            (LOCAL, r#"{"model":"opus"}"#),
        ],
    ];
    for files in follows {
        assert_eq!(
            drawn_through_a_launcher(files),
            Some(TuiTheme::Light),
            "{files:?}"
        );
    }
    let stays: [&[(&str, &str)]; 5] = [
        &[],
        &[(USERS, dark)],
        &[(USERS, auto), (PROJECTS, dark)],
        &[(PROJECTS, auto), (LOCAL, dark)],
        &[(LOCAL, auto), (managed_settings(), dark)],
    ];
    for files in stays {
        assert_eq!(drawn_through_a_launcher(files), None, "{files:?}");
    }
}

#[test]
fn a_launch_adds_its_folder_in_its_settings_and_never_by_the_flag_that_loads_from_it() {
    let harness = ClaudeCode::new(deps(&[], None));
    let request = LaunchRequest {
        folder: Some("/n/larkspur".to_owned()),
        ..LaunchRequest::default()
    };
    let argv = argv_of(ready(harness.launch(&request, None)));
    let at = argv.iter().position(|a| a == "--settings").unwrap();
    let settings: serde_json::Value = serde_json::from_str(&argv[at + 1]).unwrap();
    assert_eq!(
        settings["permissions"]["additionalDirectories"],
        serde_json::json!(["/n/larkspur"])
    );
    assert!(!argv.iter().any(|a| a.contains("--add-dir")), "{argv:?}");
}

/// The rules for the folder `folder` that a start through a launcher gives, after those every
/// start gives.
fn folder_rules_given(folder: &str) -> Option<String> {
    let request = LaunchRequest {
        folder: Some(folder.to_owned()),
        ..through_a_launcher()
    };
    let argv = argv_of(ready(
        ClaudeCode::new(deps(&[], None)).launch(&request, None),
    ));
    let at = argv.iter().position(|a| a == LAUNCHER_ARGS[2]).unwrap();
    argv[at + 1]
        .strip_prefix(LAUNCHER_ARGS[3])
        .map(str::to_owned)
}

#[test]
fn a_launch_through_a_launcher_lets_its_agent_read_and_write_in_its_folder_by_rules() {
    assert_eq!(
        folder_rules_given("/a, b/x").as_deref(),
        Some(",Read(//a, b/x/**),Edit(//a, b/x/**)")
    );
}

#[test]
fn through_a_launcher_a_folder_whose_path_a_rule_would_misread_gets_none() {
    for folder in [
        "/n*/x",
        "/n?/x",
        "/n[1]/x",
        "/n{a,b}/x",
        "/n (old) b/x",
        "/n\\/x",
    ] {
        assert_eq!(folder_rules_given(folder).as_deref(), Some(""), "{folder}");
    }
}

#[test]
fn a_launchers_files_are_a_plugin_with_the_settings_hooks() {
    let harness = ClaudeCode::new(deps(&[], None));
    let files = harness.launcher_files().unwrap_or_default();
    assert_eq!(
        files.iter().map(|f| f.path).collect::<Vec<_>>(),
        [".claude-plugin/plugin.json", "hooks/hooks.json"]
    );
    let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    assert_eq!(json(&files[0].text)["name"], "bazhen");

    let argv = argv_of(ready(harness.launch(&LaunchRequest::default(), None)));
    let at = argv.iter().position(|a| a == "--settings").unwrap();
    assert_eq!(json(&files[1].text)["hooks"], json(&argv[at + 1])["hooks"]);
}

#[test]
fn every_hook_that_wakes_the_session_says_a_message_came_and_none_other_does() {
    let hooks: serde_json::Value = serde_json::from_str(&hooks("bazhen-hook").stringify()).unwrap();
    let mut wakes = Vec::new();
    for (event, groups) in hooks.as_object().unwrap() {
        for hook in groups[0]["hooks"].as_array().unwrap() {
            let said = (&hook["rewakeSummary"], &hook["rewakeMessage"]);
            if hook["asyncRewake"] == true {
                wakes.push(event.as_str());
                let ours = (&"📨 A message through Bazhen".into(), &"📨".into());
                assert_eq!(said, ours, "{event}");
            } else {
                let nothing = serde_json::Value::Null;
                assert_eq!(said, (&nothing, &nothing), "{event}");
            }
        }
    }
    wakes.sort_unstable();
    assert_eq!(
        wakes,
        ["PermissionRequest", "SessionStart", "Stop", "StopFailure"]
    );
}

#[test]
fn the_verbs_it_says_run_unasked_are_the_ones_a_launch_allows() {
    let harness = ClaudeCode::new(deps(&[], None));
    let argv = argv_of(ready(harness.launch(&LaunchRequest::default(), None)));
    let at = argv.iter().position(|a| a == "--settings").unwrap();
    let settings: serde_json::Value = serde_json::from_str(&argv[at + 1]).unwrap();
    let said: Vec<String> = harness
        .verbs()
        .iter()
        .map(|one| format!("Bash(bazhen {}:*)", one.verb))
        .collect();
    assert_eq!(settings["permissions"]["allow"], serde_json::json!(said));
}

/// The verb no tool runs: Codex reads the person's skills itself, and each agent of Codex would carry
/// the tool, also where there is no skill.
const TOOLLESS: &str = "skills";

/// A Codex agent's tools are the verbs a Claude Code agent runs unasked, no more and no fewer but for
/// [`TOOLLESS`], so neither list grows alone.
#[test]
fn a_codex_agents_tools_are_the_verbs_a_claude_code_agent_runs_unasked() {
    use bazhen_protocol::tools::AGENT_TOOLS;
    let covers = |verb: &str, tool: &str| tool == verb || tool.starts_with(&format!("{verb} "));
    for tool in &AGENT_TOOLS {
        assert!(
            AGENT_VERBS.iter().any(|verb| covers(verb, tool.verb)),
            "{} runs {}, which a Claude Code agent asks before running",
            tool.name,
            tool.verb
        );
    }
    for verb in AGENT_VERBS.into_iter().filter(|&verb| verb != TOOLLESS) {
        assert!(
            AGENT_TOOLS.iter().any(|tool| covers(verb, tool.verb)),
            "no tool runs {verb}"
        );
    }
}

#[test]
fn a_start_names_the_folder_of_skills_only_where_there_are_some_beside_a_launchers_own() {
    let harness = ClaudeCode::new(deps(&[USER_LINE], None));
    let session = ExternalRef {
        environment_id: EnvironmentId::parse("env_0190a1b2c3d47abc8def0123456789ab").unwrap(),
        kind: ExternalRefKind::ClaudeSession,
        id: "old".to_owned(),
    };
    for without in [LaunchRequest::default(), through_a_launcher()] {
        let with = LaunchRequest {
            skills: Some(crate::SkillFolders {
                plugin: "/state/skills/plugin".to_owned(),
                named: "/state/skills/named".to_owned(),
            }),
            ..without.clone()
        };
        let starts = |request: &LaunchRequest| {
            [
                argv_of(ready(harness.launch(request, None))),
                argv_of(ready(harness.resume(request, &session, None).unwrap())),
                argv_of(ready(harness.fork(request, "old", None))),
            ]
        };
        for (without, with) in starts(&without).into_iter().zip(starts(&with)) {
            let (last, before) = with.split_last_chunk::<2>().map(|(b, l)| (l, b)).unwrap();
            assert_eq!(last, &["--plugin-dir", "/state/skills/plugin"]);
            assert_eq!(before, without);
        }
    }
}

/// A CLI that answers every fed run with `answer`, keeping what it was asked.
struct Fed {
    answer: Result<crate::Output, crate::RunError>,
    asked: Mutex<Vec<(Vec<String>, String)>>,
}

impl RunPort for Fed {
    fn run<'a>(
        &'a self,
        _argv: &'a [String],
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<crate::Output, crate::RunError>> {
        panic!("it is asked over its stdin")
    }

    fn run_fed<'a>(
        &'a self,
        argv: &'a [String],
        input: &'a str,
        _keep: usize,
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<crate::Output, crate::RunError>> {
        self.asked
            .lock()
            .unwrap()
            .push((argv.to_vec(), input.to_owned()));
        Box::pin(std::future::ready(self.answer.clone()))
    }
}

fn fed(answer: Result<&str, &str>) -> Fed {
    Fed {
        answer: answer
            .map(|stdout| crate::Output {
                code: Some(0),
                stdout: stdout.to_owned(),
                stderr: String::new(),
            })
            .map_err(|why| crate::RunError {
                message: why.to_owned(),
            }),
        asked: Mutex::default(),
    }
}

#[test]
fn lists_the_models_its_cli_answers_with_but_its_default_running_no_hook_and_no_turn() {
    let cli = fed(Ok(concat!(
        r#"{"type":"system","subtype":"init"}"#,
        "\nnot json\n",
        r#"{"type":"control_response","response":{"subtype":"success","request_id":"models","response":{"commands":[],"models":["#,
        r#"{"value":"default","displayName":"Default","description":"Recommended"},"#,
        r#"{"value":"opus[1m]","displayName":"Opus","description":"Long sessions"},"#,
        r#"{"displayName":"no value"},"#,
        r#"{"value":"haiku"}]}}}"#,
        "\n",
    )));
    let harness = ClaudeCode::new(deps(&[], None));
    let listed = ready(harness.models(None, &cli)).unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|m| (m.id.as_str(), m.name.as_str(), m.description.as_deref()))
            .collect::<Vec<_>>(),
        [
            ("opus[1m]", "Opus", Some("Long sessions")),
            ("haiku", "haiku", None)
        ]
    );
    let asked = cli.asked.lock().unwrap();
    let [(argv, input)] = asked.as_slice() else {
        panic!("{asked:?}")
    };
    assert!(
        argv.windows(2)
            .any(|w| w == ["--settings", r#"{"disableAllHooks":true}"#]),
        "{argv:?}"
    );
    let sent: Vec<serde_json::Value> = input
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        sent.iter().map(|s| &s["type"]).collect::<Vec<_>>(),
        ["control_request"],
        "a user message would start a turn"
    );
}

#[test]
fn lists_with_each_model_the_efforts_its_cli_says_it_takes() {
    let cli = fed(Ok(concat!(
        r#"{"type":"control_response","response":{"response":{"models":["#,
        r#"{"value":"opus","supportsEffort":true,"supportedEffortLevels":["low","high",7]},"#,
        r#"{"value":"haiku","supportsEffort":false}]}}}"#,
    )));
    let harness = ClaudeCode::new(deps(&[], None));
    let listed = ready(harness.models(None, &cli)).unwrap();
    let efforts: Vec<Vec<&str>> = listed
        .iter()
        .map(|m| m.efforts.iter().map(Effort::as_str).collect())
        .collect();
    assert_eq!(efforts, [vec!["low", "high"], Vec::new()]);
}

#[test]
fn lists_no_models_from_a_cli_that_answers_and_then_fails() {
    let harness = ClaudeCode::new(deps(&[], None));
    let why = |code| {
        let mut cli = fed(Ok(
            r#"{"type":"control_response","response":{"response":{"models":[{"value":"haiku"}]}}}"#,
        ));
        cli.answer.as_mut().unwrap().code = code;
        ready(harness.models(None, &cli)).map_err(|err| err.to_string())
    };
    assert_eq!(
        [why(Some(1)), why(None)],
        [
            Err("Claude Code didn't list its models: it exited with 1".to_owned()),
            Err("Claude Code didn't list its models: a signal ended it".to_owned()),
        ]
    );
    assert_eq!(why(Some(0)).unwrap().len(), 1);
}

#[test]
fn lists_no_models_from_a_cli_that_fails_or_answers_without_them() {
    let harness = ClaudeCode::new(deps(&[], None));
    let why = |answer| {
        ready(harness.models(None, &fed(answer)))
            .unwrap_err()
            .to_string()
    };
    let refused = r#"{"type":"control_response","response":{"subtype":"error","request_id":"models","error":"no"}}"#;
    assert_eq!(
        [
            why(Err("it didn't end within 9s")),
            why(Ok("")),
            why(Ok(refused))
        ],
        [
            "Claude Code didn't list its models: it didn't end within 9s",
            "Claude Code didn't list its models: its answer can't be read",
            "Claude Code didn't list its models: its answer can't be read",
        ]
    );
}

/// All the background work a report of `event` tells of, or none where it tells nothing of it.
fn in_background(event: &str, payload: &str) -> Option<Vec<BackgroundItem>> {
    facts(&ingest(event, payload))
        .into_iter()
        .find_map(|fact| match fact {
            Observed::Background { items, .. } => Some(items),
            _ => None,
        })
}

/// Claude Code 2.1.358's lists as a turn ended with a shell, a monitor and two jobs left.
const LEFT: &str = r#""background_tasks":[
    {"id":"bqt50pxs9","type":"shell","status":"running","description":"Wait for a container","command":"sleep 60; echo over"},
    {"id":"b0ajpd2sf","type":"monitor","status":"running","description":"errors in the log","command":"tail -F log"}
  ],"session_crons":[
    {"id":"35e69297","schedule":"*/10 * * * *","recurring":true,"prompt":"look at the build","next_fire_at":1798506663164.8528},
    {"id":"521bcfef","schedule":"19 17 * * *","recurring":false,"prompt":"/loop look","loop":true}
  ]"#;

fn item(id: &str, kind: BackgroundKind, title: Option<&str>) -> BackgroundItem {
    BackgroundItem {
        id: id.to_owned(),
        kind,
        title: title.map(str::to_owned),
        command: None,
        next_at: None,
        repeats: false,
    }
}

#[test]
fn reads_what_a_turns_end_leaves_in_the_background_with_its_command_and_a_jobs_next_time() {
    let left = [
        BackgroundItem {
            command: Some("sleep 60; echo over".to_owned()),
            ..item(
                "bqt50pxs9",
                BackgroundKind::Shell,
                Some("Wait for a container"),
            )
        },
        BackgroundItem {
            command: Some("tail -F log".to_owned()),
            ..item(
                "b0ajpd2sf",
                BackgroundKind::Monitor,
                Some("errors in the log"),
            )
        },
        BackgroundItem {
            next_at: Some("2026-12-29T01:11:03.000Z".to_owned()),
            repeats: true,
            ..item("35e69297", BackgroundKind::Job, Some("look at the build"))
        },
        // As from a Claude Code before 2.1.356, which doesn't say when a job is due.
        item("521bcfef", BackgroundKind::Job, Some("/loop look")),
    ];
    assert_eq!(
        [
            in_background("Stop", &format!("{{{LEFT}}}")),
            // A waiter's says it too, as after a daemon restart, when the Stop's own is past.
            in_background("wait", &format!(r#"{{"hook_event_name":"Stop",{LEFT}}}"#)),
        ],
        [Some(left.to_vec()), Some(left.to_vec())]
    );
}

#[test]
fn reads_each_kind_of_background_task_and_tells_nothing_of_it_where_a_report_has_no_list() {
    let kinds = ["subagent", "workflow", "teammate", "MCP task"];
    let tasks: Vec<String> = kinds
        .iter()
        .map(|kind| format!(r#"{{"id":"{kind}","type":"{kind}","description":""}}"#))
        .collect();
    let listed = format!(
        r#"{{"background_tasks":[{},{{"type":"shell"}},7]}}"#,
        tasks.join(",")
    );
    assert_eq!(
        in_background("Stop", &listed),
        Some(vec![
            item("subagent", BackgroundKind::Subagent, None),
            item("workflow", BackgroundKind::Workflow, None),
            item("teammate", BackgroundKind::Other, None),
            item("MCP task", BackgroundKind::Other, None),
        ])
    );
    assert_eq!(
        [
            in_background("Stop", r#"{"background_tasks":[],"session_crons":[]}"#),
            in_background("Stop", "{}"),
            in_background("StopFailure", r#"{"error":"server_error"}"#),
            in_background("wait", r#"{"hook_event_name":"SessionStart"}"#),
            // A subagent's own turn: its list is the session's too, but the turn isn't the agent's.
            in_background("Stop", &format!(r#"{{"agent_id":"a-1",{LEFT}}}"#)),
            in_background("SubagentStop", &format!(r#"{{"agent_id":"a-1",{LEFT}}}"#)),
        ],
        [Some(Vec::new()), None, None, None, None, None]
    );
}

#[test]
fn keeps_no_more_of_a_long_list_or_a_long_command_than_its_bounds() {
    let task = format!(
        r#"{{"id":"b","type":"shell","description":"{}","command":"{}"}}"#,
        "d".repeat(5_000),
        "c".repeat(5_000)
    );
    let listed = format!(
        r#"{{"background_tasks":[{}]}}"#,
        vec![task.as_str(); 60].join(",")
    );
    let items = in_background("Stop", &listed).unwrap();
    let longest = |text: fn(&BackgroundItem) -> &Option<String>| {
        items
            .iter()
            .filter_map(|item| text(item).as_ref().map(String::len))
            .max()
    };
    assert_eq!(
        (
            items.len(),
            longest(|item| &item.title),
            longest(|item| &item.command)
        ),
        (BACKGROUND_MAX, Some(1_000), Some(1_000))
    );
}

#[test]
fn reads_which_background_task_a_prompt_says_has_ended_and_not_one_that_only_told_of_an_event() {
    let over = |prompt: &str| {
        let payload = serde_json::json!({ "prompt": prompt }).to_string();
        facts(&ingest("UserPromptSubmit", &payload))
            .into_iter()
            .find_map(|fact| match fact {
                Observed::BackgroundOver(ids) => Some(ids),
                _ => None,
            })
    };
    let ended = |id: &str| {
        format!(
            "<task-notification>\n<task-id>{id}</task-id>\n<tool-use-id>t</tool-use-id>\n\
             <status>completed</status>\n<summary>Background command \"w\" completed</summary>\n\
             </task-notification>"
        )
    };
    let event = "<task-notification>\n<task-id>b0ajpd2sf</task-id>\n\
                 <summary>Monitor event: \"errors\"</summary>\n<event><status>bad</status></event>\n\
                 </task-notification>";
    assert_eq!(
        [
            over(&ended("bk0zfjxq7")),
            over(&format!("{}\n{event}\n{}", ended("b1"), ended("b2"))),
            over(event),
            over("look at the build"),
        ],
        [
            Some(vec!["bk0zfjxq7".to_owned()]),
            Some(vec!["b1".to_owned(), "b2".to_owned()]),
            None,
            None,
        ]
    );
}
