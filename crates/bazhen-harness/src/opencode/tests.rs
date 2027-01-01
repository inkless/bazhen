mod remote;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bazhen_core::mail::{mail_label, quote_labels};
use bazhen_opencode::{Effect, Rule};
use bazhen_protocol::agents::{BackgroundItem, BackgroundKind, PermissionMode};
use bazhen_protocol::ids::{AgentId, EnvironmentId};
use bazhen_protocol::mail::{
    ApprovalDetail, ApprovalDetailField, ApprovalFiles, HOOK_REPLY_MAX_BYTES,
};
use bazhen_protocol::mail_events::ApprovalDecision;
use bazhen_protocol::names::{Effort, ModelName};
use serde_json::{Value, json};

use super::*;
use crate::{Given, Held, HookOutput, Mail, Output, RunError, ToolInput, ToolKey, Waiting};

const AGENT: &str = "agent_01900000000070008000000000000001";

fn deps(data: Option<&str>) -> HarnessDeps {
    let data = data.map(str::to_owned);
    HarnessDeps {
        new_session_id: Box::new(String::new),
        hook_command: "'/run/bazhen hook'".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(move |name| (name == "XDG_DATA_HOME").then(|| data.clone()).flatten()),
        home: "/home/u".to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: "/run/bazhen.sock".to_owned(),
        real_path: Arc::new(|path| Some(path.to_owned())),
        agent_cli: Some("/opt/bazhen".to_owned()),
    }
}

fn harness() -> Opencode {
    Opencode::new(&deps(None), Box::new(|| "new".to_owned()))
}

fn asked() -> LaunchRequest {
    LaunchRequest {
        cwd: "/work".to_owned(),
        theme: None,
        instructions: None,
        instructions_file: None,
        instructions_changed: false,
        name: None,
        compact_window_tokens: None,
        model: None,
        effort: None,
        permission_mode: None,
        agent: None,
        launcher: None,
        folder: None,
        remote: None,
        skills: None,
    }
}

fn ready<T>(mut future: BoxFuture<'_, T>) -> T {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => panic!("nothing here waits"),
    }
}

/// The plan in `spec`, which must be the starter's command, and the session it says it starts on.
fn plan_of(spec: LaunchSpec) -> (Plan, String) {
    let [program, command, plan] = spec.argv.as_slice() else {
        panic!("not the starter's command: {:?}", spec.argv);
    };
    assert_eq!([program, command], ["/opt/bazhen", "opencode"]);
    let session = spec.session.unwrap();
    assert_eq!(session.kind, ExternalRefKind::OpencodeSession);
    (serde_json::from_str(plan).unwrap(), session.id)
}

#[test]
fn starts_the_starter_on_a_new_session_with_what_the_launch_asked() {
    let request = LaunchRequest {
        instructions: Some("be kind".to_owned()),
        name: Some("lead".to_owned()),
        model: ModelName::parse("fake/two/large"),
        ..asked()
    };
    let (plan, session) = plan_of(ready(harness().launch(&request, None)).unwrap());
    assert_eq!(session, "ses_new");
    assert_eq!(
        plan,
        Plan {
            program: "opencode".to_owned(),
            lock: "/home/u/.local/share/opencode/bazhen-start.lock".to_owned(),
            session,
            resume: false,
            title: "lead".to_owned(),
            rules: Some(rules::of(None, None)),
            model: bazhen_opencode::Model::parse("fake/two/large"),
            effort: None,
            agent: None,
            instructions: Some(format!("be kind\n\n{ON_OPENCODE}")),
            hook: Some("'/run/bazhen hook'".to_owned()),
            skills: None,
        }
    );
}

#[test]
fn the_starter_is_told_of_the_folder_of_skills_only_where_there_are_some() {
    let words = |skills: Option<crate::SkillFolders>| {
        let request = LaunchRequest { skills, ..asked() };
        ready(harness().launch(&request, None)).unwrap().argv
    };
    let without: Value = serde_json::from_str(&words(None)[2]).unwrap();
    assert_eq!(without.get("skills"), None, "{without}");
    let folders = crate::SkillFolders {
        plugin: "/state/skills/plugin".to_owned(),
        named: "/state/skills/named".to_owned(),
    };
    let with: Value = serde_json::from_str(&words(Some(folders))[2]).unwrap();
    let mut expected = without;
    expected["skills"] = json!("/state/skills/named");
    assert_eq!(with, expected);
}

#[test]
fn gives_the_starter_an_effort_with_its_model_and_refuses_one_alone() {
    let at_high = |model: Option<&str>| LaunchRequest {
        model: model.and_then(ModelName::parse),
        effort: Effort::parse("high"),
        ..asked()
    };
    let harness = harness();
    let (plan, _) = plan_of(ready(harness.launch(&at_high(Some("fake/one")), None)).unwrap());
    assert_eq!(plan.effort.as_deref(), Some("high"));
    let why = "opencode takes an effort only with a model: name the model too".to_owned();
    assert_eq!(harness.lone_effort(), Err(why.clone()));
    assert_eq!(
        ready(harness.launch(&at_high(None), None)),
        Err(LaunchError::Refused(why))
    );
}

#[test]
fn goes_on_with_the_session_an_agent_is_bound_to() {
    let session = ExternalRef {
        environment_id: EnvironmentId::parse("env_01900000000070008000000000000001").unwrap(),
        kind: ExternalRefKind::OpencodeSession,
        id: "ses_old".to_owned(),
    };
    let harness = harness();
    let resumed = ready(harness.resume(&asked(), &session, None).unwrap()).unwrap();
    let (plan, bound) = plan_of(resumed);
    assert_eq!(
        (plan.session.as_str(), plan.resume, bound.as_str()),
        ("ses_old", true, "ses_old")
    );
    assert!(harness.can_resume(&Evidence { transcript: None }));
    assert!(harness.session_held_alone());
}

#[test]
fn takes_one_lock_for_each_folder_opencode_keeps_its_database_in() {
    let lock = |data| Opencode::new(&deps(data), Box::new(String::new)).lock;
    let own = "/home/u/.local/share/opencode/bazhen-start.lock";
    assert_eq!(
        [lock(None), lock(Some("/srv/data")), lock(Some(""))],
        [own, "/srv/data/opencode/bazhen-start.lock", own]
    );
}

#[test]
fn refuses_in_words_what_opencode_cannot_be_started_with() {
    let why = |request: &LaunchRequest| ready(harness().launch(request, None)).unwrap_err();
    let refused = |words: &str| LaunchError::Refused(words.to_owned());
    for mode in [PermissionMode::Auto, PermissionMode::ReadOnly] {
        let request = LaunchRequest {
            permission_mode: Some(mode),
            ..asked()
        };
        assert_eq!(
            why(&request),
            refused(&format!(
                "opencode has no permission mode {}",
                mode.as_str()
            ))
        );
    }
    let unsplit = LaunchRequest {
        model: ModelName::parse("large"),
        ..asked()
    };
    assert_eq!(
        why(&unsplit),
        refused("opencode has no model large: it names each as <provider>/<model>")
    );
    let alone = HarnessDeps {
        agent_cli: None,
        ..deps(None)
    };
    let alone = Opencode::new(&alone, Box::new(String::new));
    assert!(matches!(
        ready(alone.launch(&asked(), None)),
        Err(LaunchError::Unavailable(_))
    ));
    let past = refused("Bazhen can't start opencode from a past conversation yet");
    assert_eq!(
        ready(harness().fork(&asked(), "ses_old", None)),
        Err(past.clone())
    );
    assert_eq!(ready(harness().past_sessions("/work", None)), Err(past));
}

/// Whether opencode's wildcard `pattern` matches `text`: its `*` is any run of characters.
fn matches(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == text,
        Some((before, after)) => text.strip_prefix(before).is_some_and(|rest| {
            (0..=rest.len())
                .filter_map(|at| rest.get(at..))
                .any(|rest| matches(after, rest))
        }),
    }
}

/// What `rules` say of `action` on `resource`: the last that matches; none, and the person's own
/// settings decide.
fn decided(rules: &[Rule], action: &str, resource: &str) -> Option<Effect> {
    rules
        .iter()
        .rev()
        .find(|rule| matches(&rule.action, action) && matches(&rule.resource, resource))
        .map(|rule| rule.effect)
}

#[test]
fn lets_an_agent_do_unasked_what_its_mode_says_and_bazhens_own_commands_in_every_one() {
    use Effect::{Allow, Ask, Deny};
    let said = |mode| {
        let rules = rules::of(mode, Some("/notes"));
        [
            ("read", "src/main.rs"),
            ("read", "app/.env"),
            ("read", ".env.local"),
            ("edit", "src/main.rs"),
            ("shell", "rm -r build"),
            ("webfetch", "https://example.com"),
            ("external_directory", "/etc/*"),
            ("external_directory", "/notes/plans/*"),
            ("shell", "bazhen agents list --json"),
            ("shell", "bazhen agents list >agents.txt"),
        ]
        .map(|(action, resource)| decided(&rules, action, resource))
    };
    let mode = |edit| [Allow, Ask, Ask, edit, Ask, Ask, Ask, Allow, Allow, Ask].map(Some);
    assert_eq!(said(Some(PermissionMode::Ask)), mode(Ask));
    assert_eq!(said(Some(PermissionMode::AcceptEdits)), mode(Allow));
    assert_eq!(said(Some(PermissionMode::Plan)), mode(Deny));
    let own = [
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(Allow),
        Some(Allow),
        Some(Ask),
    ];
    assert_eq!(said(None), own, "the person's own settings decide the rest");
}

#[test]
fn gives_no_rule_for_a_folder_whose_path_would_name_others() {
    for folder in ["/notes*", "/note?"] {
        assert_eq!(rules::of(None, Some(folder)), rules::of(None, None));
    }
}

#[test]
fn plans_as_opencodes_own_plan_agent_and_leaves_the_others_to_the_person() {
    let agents = [
        None,
        Some(PermissionMode::Ask),
        Some(PermissionMode::AcceptEdits),
        Some(PermissionMode::Plan),
    ]
    .map(rules::agent);
    assert_eq!(agents, [None, None, None, Some("plan".to_owned())]);
}

/// What the adapter reads of a report of the agent's starter.
fn read(event: &str, payload: &Value) -> Ingested {
    let agent = AgentId::parse(AGENT).unwrap();
    let payload = payload.to_string();
    harness().ingest(
        Report::Hook {
            event,
            payload: payload.as_bytes(),
        },
        &IngestContext {
            agent: Some(&agent),
            ..IngestContext::default()
        },
    )
}

/// `facts`, each the agent's from its own session alone.
fn owned(facts: impl IntoIterator<Item = Observed>) -> Vec<Keyed> {
    let agent = AgentId::parse(AGENT).unwrap();
    facts
        .into_iter()
        .map(|fact| Keyed::agent(&agent, Gate::Owner, fact))
        .collect()
}

fn session_of(read: &Ingested) -> SessionRef {
    let origin = read.origin.clone().unwrap();
    origin.session.unwrap()
}

fn on_one() -> SessionRef {
    SessionRef {
        kind: ExternalRefKind::OpencodeSession,
        id: "ses_one".to_owned(),
    }
}

#[test]
fn takes_the_starters_report_for_the_sign_that_the_agent_is_up_and_no_other() {
    let opened = read("SessionStart", &json!({ "session_id": "ses_one" }));
    assert_eq!(session_of(&opened), on_one());
    let ready = Observed::Ready {
        sign: ReadySign::OpencodeStarter,
    };
    let started = Observed::SessionStarted { compacted: false };
    assert_eq!(opened.observed, owned([ready, started]));
    for (event, payload) in [
        ("Stop", json!({ "session_id": "ses_one" })),
        ("State", json!({ "active": ["ses_one"] })),
        ("SessionStart", json!({ "session_id": "" })),
        ("SessionStart", json!({})),
        ("wait", json!({})),
        ("State", json!({ "active": [], "messages": ["msg_1"] })),
    ] {
        let other = read(event, &payload);
        assert!(
            other.observed.is_empty() && other.origin.is_none() && other.reply == Reply::Quiet,
            "{event}"
        );
    }
}

#[test]
fn says_what_the_agent_does_and_that_it_went_over_to_another_session() {
    let agent = AgentId::parse(AGENT).unwrap();
    let harness = harness();
    let bound = SessionRef {
        kind: ExternalRefKind::OpencodeSession,
        id: "ses_one".to_owned(),
    };
    let read = |event: &str, payload: &Value| {
        let payload = payload.to_string();
        let report = Report::Hook {
            event,
            payload: payload.as_bytes(),
        };
        let context = IngestContext {
            agent: Some(&agent),
            session: Some(&bound),
            ..IngestContext::default()
        };
        harness.ingest(report, &context)
    };
    let does = |value| {
        let doing = Observed::Activity(HarnessActivity::of(value));
        Keyed::agent(&agent, Gate::Owner, doing)
    };
    for (active, permissions, forms, value) in [
        (json!([]), json!([]), json!([]), ActivityValue::Idle),
        (
            json!(["ses_sub"]),
            json!([]),
            json!([]),
            ActivityValue::Working,
        ),
        (
            json!(["ses_one"]),
            json!([]),
            json!(["frm_a"]),
            ActivityValue::WaitingInput,
        ),
        (
            json!(["ses_one"]),
            json!(["per_a"]),
            json!(["frm_a"]),
            ActivityValue::NeedsApproval,
        ),
    ] {
        let state = json!({
            "session_id": "ses_one", "active": active, "permissions": permissions, "forms": forms,
        });
        let said = read("State", &state);
        assert_eq!(said.observed, [does(value)]);
        // An empty answer is one the starter takes for a daemon that is gone.
        assert!(matches!(said.reply, Reply::Now(ref answer) if !answer.stdout.is_empty()));
        assert_eq!(said.reply_gate, Gate::Owner);
    }
    let state = json!({
        "session_id": "ses_one", "active": ["ses_one"], "permissions": [], "forms": [],
        "lacking": ["ses_one"],
    });
    let mut lacks = HarnessActivity::of(ActivityValue::WaitingInput);
    lacks.detail = Some(LACKING.to_owned());
    let lacks = Keyed::agent(&agent, Gate::Owner, Observed::Activity(lacks));
    assert_eq!(read("State", &state).observed, [lacks]);
    let moved = read(
        "State",
        &json!({ "session_id": "ses_two", "active": ["ses_two"] }),
    );
    let started = Observed::SessionStarted { compacted: false };
    assert_eq!(
        moved.observed,
        [
            Keyed::agent(&agent, Gate::Owner, started),
            does(ActivityValue::Working)
        ]
    );
    let waits = read("wait", &json!({ "session_id": "ses_one" }));
    assert_eq!(
        (waits.observed, waits.reply, waits.reply_gate),
        (Vec::new(), Reply::Hold(Held::Waiter), Gate::Owner)
    );
}

/// The daemon is given nothing to decide for one: what it asks is answered on its own screen, and
/// while that can't be reached, what it asked may wait still.
#[test]
fn says_what_an_agent_elsewhere_asks_on_its_screen_and_hands_over_no_request() {
    let agent = AgentId::parse(AGENT).unwrap();
    let read = |event: &str, payload: &Value| {
        let payload = payload.to_string();
        let report = Report::Hook {
            event,
            payload: payload.as_bytes(),
        };
        let context = IngestContext {
            agent: Some(&agent),
            elsewhere: true,
            ..IngestContext::default()
        };
        harness().ingest(report, &context)
    };
    let asks = |state: &Value| {
        let facts = read("State", state).observed.into_iter();
        let asks = facts.filter_map(|keyed| match keyed.fact {
            Observed::AskedOnScreen(asked) => Some(asked),
            _ => None,
        });
        let asks = asks.map(|asked| {
            let asked = asked.into_iter();
            asked
                .map(|(key, summary)| (key.key, summary))
                .collect::<Vec<_>>()
        });
        asks.collect::<Vec<_>>()
    };
    let state = |permissions: Value, forms: Value| json!({ "session_id": "ses_one", "active": ["ses_one"], "permissions": permissions, "forms": forms });
    let of = |id: &str, summary: &str| (id.to_owned(), summary.to_owned());
    assert_eq!(
        asks(&state(json!(["per_a"]), json!(["frm_a"]))),
        [[
            of("per_a", "It asks for permission"),
            of("frm_a", "It asks you a question")
        ]]
    );
    assert_eq!(asks(&state(json!([]), json!([]))), [[]]);
    let away = json!({ "session_id": "ses_one", "active": [], "permissions": [], "away": "gone" });
    assert_eq!(asks(&away), Vec::<Vec<_>>::new());
    let one = |kind: &str, custom: bool| field("Which?", kind, custom);
    let forms = [
        json!([one("string", true)]),
        json!([one("string", false)]),
        json!([one("multiselect", true)]),
        json!([one("string", true), one("multiselect", false)]),
    ];
    let forms = forms.iter().map(form);
    for request in forms.chain([permission("shell", &["ls"], None)]) {
        assert_eq!(read("PermissionRequest", &request), Ingested::nothing());
    }
}

#[test]
fn has_in_the_background_what_the_starter_names_as_so_now_and_says_nothing_where_it_names_none() {
    let left = |state: Value| {
        let said = read("State", &state).observed.into_iter();
        let left = said.filter_map(|keyed| match keyed.fact {
            Observed::Background { items, live: true } => Some(items),
            _ => None,
        });
        left.collect::<Vec<_>>()
    };
    let item = |id: &str, kind, title: Option<&str>, command: Option<&str>| BackgroundItem {
        id: id.to_owned(),
        kind,
        title: title.map(str::to_owned),
        command: command.map(str::to_owned),
        next_at: None,
        repeats: false,
    };
    let state = json!({ "session_id": "ses_one", "active": [], "background": [
        // Its title is its command again.
        { "id": "sh_1", "kind": "shell", "title": "ls -l", "command": "ls -l" },
        { "id": "ses_2", "kind": "subagent", "title": "Look around", "command": null },
        { "id": "vid_3", "kind": "video", "title": "A film" },
        { "kind": "shell", "command": "no id" },
    ] });
    let named = vec![
        item("sh_1", BackgroundKind::Shell, None, Some("ls -l")),
        item("ses_2", BackgroundKind::Subagent, Some("Look around"), None),
        item("vid_3", BackgroundKind::Other, Some("A film"), None),
    ];
    let none = json!({ "session_id": "ses_one", "active": [], "background": [] });
    // A starter from before it named them.
    let older = json!({ "session_id": "ses_one", "active": [] });
    assert_eq!(
        [left(state), left(none), left(older)],
        [vec![named], vec![Vec::new()], Vec::new()]
    );
}

#[test]
fn says_what_the_agent_does_before_which_messages_opencode_took() {
    let said = json!({
        "session_id": "ses_one", "active": ["ses_one"], "messages": ["msg_1", 2, "msg_3"],
    });
    let said = read("State", &said);
    assert_eq!(session_of(&said), on_one());
    let taken = |id: &str| Observed::MailTaken {
        message_id: id.to_owned(),
    };
    let works = Observed::Activity(HarnessActivity::of(ActivityValue::Working));
    let facts = [works, taken("msg_1"), taken("msg_3")];
    assert_eq!(said.observed, owned(facts));
}

/// A starter's report that opencode asks `action` on `resources`, for a call of `input`, none where
/// the starter found no call.
fn permission(action: &str, resources: &[&str], input: Option<Value>) -> Value {
    let mut payload = json!({
        "session_id": "ses_one",
        "cwd": "/work",
        "permission": {
            "id": "per_1", "sessionID": "ses_one", "action": action, "resources": resources,
            "save": ["*"], "source": { "type": "tool", "messageID": "msg_1", "id": "call_1" },
        },
    });
    if let Some(input) = input {
        payload["call"] = json!({ "input": input });
    }
    payload
}

/// The summary, detail and input of the approval `payload` asks, which must be held for the inbox
/// whichever of the agent's sessions it comes from.
fn approval_of(payload: &Value) -> (String, ApprovalDetail, Option<ToolInput>) {
    let asks = read("PermissionRequest", payload);
    assert_eq!(session_of(&asks), on_one());
    let [asked] = asks.observed.as_slice() else {
        panic!("not one fact: {:?}", asks.observed);
    };
    let Observed::ApprovalAsked {
        key,
        summary,
        detail: Some(detail),
        input,
    } = &asked.fact
    else {
        panic!("not an approval: {asked:?}");
    };
    let held = Held::Approval {
        key: key.clone(),
        wait_ms: Some(crate::claude_code::APPROVAL_WAIT_MS),
    };
    assert_eq!(
        (asked.gate, asks.reply_gate, asks.reply, key.key.as_str()),
        (Gate::None, Gate::None, Reply::Hold(held), "per_1")
    );
    (summary.clone(), detail.clone(), input.clone())
}

fn whole_input(input: &Value) -> ToolInput {
    ToolInput {
        text: input.to_string(),
        cut: false,
    }
}

#[test]
fn shows_a_request_to_run_a_command_by_the_whole_line_and_not_the_commands_opencode_reads_in_it() {
    let line = "cat a | tee b && rm c";
    let asked = permission(
        "shell",
        &["cat a", "tee b", "rm c"],
        Some(json!({ "command": line, "workdir": "/tmp", "timeout": 5 })),
    );
    let (summary, detail, input) = approval_of(&asked);
    assert_eq!(summary, line);
    assert_eq!(
        (detail.command.as_deref(), detail.cwd.as_deref()),
        (Some(line), Some("/tmp"))
    );
    let shown: Vec<_> = detail.input.iter().map(|given| &given.name).collect();
    assert_eq!(shown, ["timeout", "permission.resources"]);
    assert!(detail.titled);
    let beside = ToolInput {
        text: r#"{"timeout":5,"permission.resources":["cat a","tee b","rm c"]}"#.to_owned(),
        cut: false,
    };
    assert_eq!(input, Some(beside));
    let one = permission("shell", &["ls"], Some(json!({ "command": "ls" })));
    let one = approval_of(&one);
    assert_eq!((one.1.cwd.as_deref(), one.2), (Some("/work"), None));
}

#[test]
fn shows_which_files_and_folders_a_request_is_for() {
    let given = json!({ "filePath": "b", "content": "x" });
    let (summary, detail, input) =
        approval_of(&permission("edit", &["a", "b"], Some(given.clone())));
    assert_eq!(summary, "Edit 2 files");
    let changed = ApprovalFiles {
        names: vec!["a".to_owned(), "b".to_owned()],
        total: Some(2),
    };
    assert_eq!((detail.files, detail.cut), (Some(changed), vec![]));
    assert_eq!(input, Some(whole_input(&given)));

    let command = json!({ "command": "cat /etc/hosts" });
    let (summary, detail, input) = approval_of(&permission(
        "external_directory",
        &["/etc/*"],
        Some(command),
    ));
    assert_eq!(summary, "Reach outside its folder: /etc/*");
    assert_eq!(
        (detail.path.as_deref(), detail.command.as_deref(), input),
        (Some("/etc/*"), Some("cat /etc/hosts"), None)
    );
}

#[test]
fn shows_what_a_tool_with_no_resource_of_its_own_is_called_with() {
    let given = json!({ "title": "a bug" });
    let (summary, _, input) =
        approval_of(&permission("tracker_create", &["*"], Some(given.clone())));
    assert_eq!(summary, "tracker_create");
    assert_eq!(input, Some(whole_input(&given)));
}

#[test]
fn says_a_request_is_not_shown_whole_where_its_call_is_not_known() {
    let shown = |action: &str, resources: &[&str], input| {
        let (_, detail, input) = approval_of(&permission(action, resources, input));
        (detail.cut, input.is_some_and(|input| input.cut))
    };
    let cut = vec![ApprovalDetailField::Command, ApprovalDetailField::Input];
    assert_eq!(shown("shell", &["ls", "rm a"], None), (cut.clone(), true));
    assert_eq!(
        shown("external_directory", &["/etc/*"], None),
        (cut.clone(), true)
    );
    let input = vec![ApprovalDetailField::Input];
    assert_eq!(shown("edit", &["a"], None), (input, true));
    // A script's call, whose commands are named one by one.
    let script = json!({ "code": "await run()" });
    let line = vec![ApprovalDetailField::Command];
    assert_eq!(shown("shell", &["ls"], Some(script)), (line, false));
    let (summary, detail, _) = approval_of(&permission("shell", &["ls", "rm a"], None));
    assert_eq!(
        (summary.as_str(), detail.command.as_deref()),
        ("ls …", Some("ls\nrm a"))
    );
}

#[test]
fn tells_a_subagents_request_from_the_agents_own() {
    let caller = |session: &str| {
        let mut asked = permission("shell", &["ls"], None);
        asked["permission"]["sessionID"] = json!(session);
        match read("PermissionRequest", &asked).reply {
            Reply::Hold(Held::Approval { key, .. }) => key.caller,
            other => panic!("not held: {other:?}"),
        }
    };
    assert_eq!(
        [caller("ses_one"), caller("ses_sub")],
        [None, Some("ses_sub".to_owned())]
    );
}

#[test]
fn holds_nothing_for_a_request_it_cannot_read() {
    for (field, value) in [
        ("id", json!("")),
        ("action", json!(null)),
        ("resources", json!("ls")),
        ("resources", json!(["ls", 2])),
    ] {
        let mut asked = permission("shell", &["ls"], None);
        asked["permission"][field] = value;
        let asks = read("PermissionRequest", &asked);
        assert_eq!(
            (asks.observed, asks.reply),
            (vec![], Reply::Quiet),
            "{field}"
        );
    }
}

fn form(fields: &Value) -> Value {
    let form =
        json!({ "id": "frm_1", "sessionID": "ses_child", "title": "Questions", "fields": fields });
    json!({ "session_id": "ses_one", "form": form, "takes": "answers" })
}

/// A field that asks `question`, of the type `kind`, for `A` or `B`.
fn field(question: &str, kind: &str, custom: bool) -> Value {
    let options = json!([{ "value": "a", "label": "A" }, { "value": "b", "label": "B" }]);
    json!({ "key": "q0", "title": "Pick", "description": question, "type": kind, "options": options, "custom": custom })
}

#[test]
fn keeps_more_of_a_long_question_than_the_inbox_shows() {
    let long = [field(&"q".repeat(9000), "string", true)];
    let kept: Vec<_> = read("PermissionRequest", &form(&json!(long)))
        .observed
        .iter()
        .filter_map(|read| match &read.fact {
            Observed::QuestionAsked { summary, .. } => Some(summary.len()),
            _ => None,
        })
        .collect();
    assert_eq!(kept, [bazhen_protocol::views::NEED_QUESTION_MAX_BYTES + 1]);
}

/// What the form `payload` asks, as the inbox has it: its summary, how many questions with how many
/// answers each, and whether the inbox takes the answers. Its hook is held in any case.
fn shown(payload: &Value) -> (String, Vec<usize>, bool) {
    let key = ToolKey {
        key: "frm_1".to_owned(),
        caller: Some("ses_child".to_owned()),
        prompt_id: None,
    };
    let read = read("PermissionRequest", payload);
    let held = matches!(
        read.reply,
        Reply::Hold(Held::Approval { key: ref held, .. }) if *held == key
    );
    assert!(held, "not held: {:?}", read.reply);
    match read.observed.into_iter().next().map(|read| read.fact) {
        Some(Observed::QuestionAsked {
            key: of,
            summary,
            asks,
            here,
        }) if of == key => {
            let options = asks.iter().map(|ask| ask.options.len()).collect();
            (summary, options, here)
        }
        other => panic!("not a question: {other:?}"),
    }
}

#[test]
fn takes_the_answers_of_the_forms_opencodes_question_tool_makes_and_leaves_others_to_its_screen() {
    let bare = json!({ "key": "q0", "title": "Your name", "type": "string", "custom": true });
    let with = |name: &str, value: Value| {
        let mut field = field("Which?", "string", true);
        field[name] = value;
        json!([field])
    };
    let which = |options: &[usize], here| ("Which?".to_owned(), options.to_vec(), here);
    let answered = [
        json!([field("Which?", "string", true)]),
        json!([field("Which?", "string", false)]),
        json!([field("Which?", "multiselect", true)]),
    ];
    for fields in answered {
        assert_eq!(shown(&form(&fields)), which(&[2], true), "{fields}");
    }
    assert_eq!(
        shown(&form(&json!([bare]))),
        ("Your name".to_owned(), vec![0], true)
    );
    let both = json!([
        field("Which?", "string", true),
        field("Why?", "string", true)
    ]);
    assert_eq!(
        shown(&form(&both)),
        ("Which? / Why?".to_owned(), vec![2, 2], true)
    );
    for fields in [
        with("pattern", json!("^a$")),
        with("hidden", json!(true)),
        with("title", json!("This deletes the table in production")),
        with("type", json!("number")),
    ] {
        assert_eq!(shown(&form(&fields)), which(&[2], false), "{fields}");
    }
    assert_eq!(
        shown(&form(&with("options", json!("a or b")))),
        which(&[], false)
    );
    assert_eq!(
        shown(&form(&json!([]))),
        ("The agent asks you a question".to_owned(), vec![], false)
    );
}

#[test]
fn leaves_a_form_to_opencodes_screen_where_its_starter_is_from_before_it_gave_answers() {
    let mut asked = form(&json!([field("Which?", "string", true)]));
    asked["takes"] = Value::Null;
    assert_eq!(shown(&asked), ("Which?".to_owned(), vec![2], false));
}

#[test]
fn answers_a_form_by_the_places_of_what_was_picked_and_in_the_humans_own_words() {
    let given = [
        Given {
            picks: vec![0, 1],
            words: String::new(),
        },
        Given {
            picks: vec![],
            words: "neither \"A\"\nnor B".to_owned(),
        },
    ];
    let key = ToolKey {
        key: "frm_1".to_owned(),
        caller: None,
        prompt_id: None,
    };
    let pending = Pending::Question { key: &key };
    let Answer::Hook(output) = harness().answer(&pending, Resolution::Answers(&given)) else {
        panic!("not a hook's answer");
    };
    assert_eq!(
        serde_json::from_str::<Value>(&output.stdout).unwrap(),
        json!({ "answers": [
            { "picks": [0, 1], "words": null },
            { "picks": [], "words": "neither \"A\"\nnor B" },
        ] })
    );
}

#[test]
fn allows_a_request_once_and_refuses_it_in_the_humans_words() {
    let replied = |decision, why| {
        let with = Resolution::Decision(decision, why);
        let Answer::Hook(output) = harness().answer(&Pending::Approval, with) else {
            panic!("not a hook's answer");
        };
        serde_json::from_str::<Value>(&output.stdout).unwrap()
    };
    let label = mail_label("msg_1");
    assert_eq!(
        [
            replied(ApprovalDecision::Allow, None),
            replied(ApprovalDecision::Deny, None),
            replied(ApprovalDecision::Deny, Some(&label)),
        ],
        [
            json!({ "decision": "once" }),
            json!({ "decision": "reject", "message": "Denied from the Bazhen inbox." }),
            json!({ "decision": "reject", "message": quote_labels(&label) }),
        ]
    );
}

#[test]
fn listens_only_while_the_starters_wait_is_held() {
    let listening = |hooks| {
        harness().listening(&Listen {
            activity: None,
            hooks,
            bound: true,
            held: false,
        })
    };
    assert_eq!(
        [Waiting::Waiter, Waiting::Turn, Waiting::Nothing].map(listening),
        [true, false, false]
    );
}

fn mail<'a>(id: &'a str, body: &'a str) -> Mail<'a> {
    Mail {
        id,
        body,
        first_offered: None,
    }
}

fn handed(queued: &[Mail<'_>]) -> HookOutput {
    let answer = harness().answer(&Pending::Waiter, Resolution::Mail(queued));
    let Answer::Hook(output) = answer else {
        panic!("not a hook's answer: {answer:?}");
    };
    output
}

/// opencode keeps one message of an id, so one handed over again must be the same.
#[test]
fn hands_mail_over_as_prompts_that_steer_a_turn_labelled_and_the_same_again() {
    let quoting = format!("see {}\nthat", mail_label("msg_9"));
    let first = handed(&[mail("msg_1", "hello"), mail("msg_2", &quoting)]);
    let prompts: Value = serde_json::from_str(&first.stdout).unwrap();
    let text = |id: &str, body: &str| format!("{}\n{body}", mail_label(id));
    assert_eq!(
        prompts,
        json!([
            { "id": "msg_1", "text": text("msg_1", "hello"), "delivery": "steer" },
            { "id": "msg_2", "text": text("msg_2", &quote_labels(&quoting)), "delivery": "steer" },
        ])
    );
    assert_eq!(
        (first.exit_code, first.stderr.as_str(), &first.carried[..]),
        (0, "", &["msg_1".to_owned(), "msg_2".to_owned()][..])
    );
    let again = Mail {
        first_offered: Some("2026-12-01T00:00:00.000Z"),
        ..mail("msg_1", "hello")
    };
    assert_eq!(handed(&[again]), handed(&[mail("msg_1", "hello")]));
    assert_eq!(handed(&[]), HookOutput::quiet());
}

/// Quotes double once escaped, so what fits is told by what is written, not by the bodies.
#[test]
fn hands_over_the_oldest_mail_that_fits_one_reply_and_leaves_the_rest() {
    let body = "\"".repeat(20_000);
    let ids: Vec<String> = (0..60).map(|n| format!("msg_{n}")).collect();
    let queued: Vec<Mail<'_>> = ids.iter().map(|id| mail(id, &body)).collect();
    let output = handed(&queued);
    let fit = output.carried.len();
    assert_eq!(output.carried, ids[..fit]);
    assert!(output.stdout.len() <= HOOK_REPLY_MAX_BYTES);
    assert!(output.stdout.len() + body.len() * 2 + 200 > HOOK_REPLY_MAX_BYTES);
    let prompts: Vec<Value> = serde_json::from_str(&output.stdout).unwrap();
    assert_eq!(prompts.len(), fit);
}

/// A run port that answers each command with `answer`, and keeps what it was asked.
struct Answers {
    answer: Result<Output, RunError>,
    asked: Mutex<Vec<(Vec<String>, Duration)>>,
}

impl RunPort for Answers {
    fn run_fed<'a>(
        &'a self,
        argv: &'a [String],
        _input: &'a str,
        _keep: usize,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.run(argv, timeout)
    }

    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.asked.lock().unwrap().push((argv.to_vec(), timeout));
        Box::pin(std::future::ready(self.answer.clone()))
    }
}

#[test]
fn lists_with_each_model_the_efforts_the_starter_prints_after_it() {
    let prints = Answers {
        answer: Ok(Output {
            code: Some(0),
            stdout: "fake/one\tlow\thigh\nfake/two\n\tlow\n".to_owned(),
            stderr: String::new(),
        }),
        asked: Mutex::default(),
    };
    let listed = ready(harness().models(None, &prints)).unwrap();
    let efforts: Vec<(&str, Vec<&str>)> = listed
        .iter()
        .map(|m| {
            (
                m.id.as_str(),
                m.efforts.iter().map(Effort::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        efforts,
        [("fake/one", vec!["low", "high"]), ("fake/two", Vec::new())]
    );
}

#[test]
fn lists_the_models_the_starter_prints_and_tells_why_it_printed_none() {
    let of = |answer| Answers {
        answer,
        asked: Mutex::default(),
    };
    let port = |code, stdout: &str, stderr: &str| {
        of(Ok(Output {
            code,
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
        }))
    };
    let opencode = Opencode::new(&deps(Some("/data")), Box::new(String::new));
    let list = |port: &Answers| ready(opencode.models(None, port));

    let prints = port(
        Some(0),
        "fake/one\n\nnothing\nfake/two/large\nfake/one\n",
        "",
    );
    let ids: Vec<String> = list(&prints)
        .unwrap()
        .iter()
        .map(|model| model.id.as_str().to_owned())
        .collect();
    assert_eq!(ids, ["fake/one", "fake/two/large"]);
    let asked = prints.asked.lock().unwrap().pop().unwrap();
    let lock = "/data/opencode/bazhen-start.lock";
    assert_eq!(
        asked.0,
        ["/opt/bazhen", "opencode", "models", "opencode", lock]
    );
    assert!(asked.1 < opencode.models_within(), "{asked:?}");

    let failed = |port: &Answers| list(port).unwrap_err();
    let unlisted =
        |why: &str| LaunchError::Unavailable(format!("opencode didn't list its models: {why}"));
    assert_eq!(failed(&port(Some(3), "", "")), unlisted("it exited with 3"));
    assert_eq!(
        failed(&port(Some(1), "", "cannot run opencode\n")),
        unlisted("cannot run opencode")
    );
    assert_eq!(failed(&port(None, "", "")), unlisted("a signal ended it"));
    let late = of(Err(RunError {
        message: "it didn't end within 30s".to_owned(),
    }));
    assert_eq!(failed(&late), unlisted("it didn't end within 30s"));
}

#[test]
fn refuses_what_runs_the_starter_where_it_isnt_there_by_its_path_running_nothing() {
    let gone = HarnessDeps {
        agent_cli: Some("/gone/bazhen".to_owned()),
        real_path: Arc::new(|_| None),
        ..deps(None)
    };
    let opencode = Opencode::new(&gone, Box::new(String::new));
    let session = ExternalRef {
        environment_id: EnvironmentId::parse("env_01900000000070008000000000000001").unwrap(),
        kind: ExternalRefKind::OpencodeSession,
        id: "ses_old".to_owned(),
    };
    let runs = Answers {
        answer: Err(RunError {
            message: "it ran".to_owned(),
        }),
        asked: Mutex::default(),
    };
    let request = asked();
    let refusals = [
        ready(opencode.launch(&request, None)).unwrap_err(),
        ready(opencode.resume(&request, &session, None).unwrap()).unwrap_err(),
        ready(opencode.models(None, &runs)).unwrap_err(),
        ready(opencode.look(&remote::ask(), &runs)).unwrap_err(),
    ];
    for refusal in refusals {
        let LaunchError::Missing(why) = refusal else {
            panic!("not missing: {refusal:?}");
        };
        assert!(why.starts_with("/gone/bazhen isn't there"), "{why}");
    }
    assert!(runs.asked.lock().unwrap().is_empty());
}

#[test]
fn says_where_the_server_of_an_agent_elsewhere_is_and_takes_no_address_but_a_loopback_one() {
    let agent = AgentId::parse(AGENT).unwrap();
    let seen = |more: &Value, elsewhere: bool| {
        let mut state = json!({ "session_id": "ses_one", "active": [] });
        let fields = state.as_object_mut().unwrap();
        fields.extend(more.as_object().unwrap().clone());
        let payload = state.to_string();
        let report = Report::Hook {
            event: "State",
            payload: payload.as_bytes(),
        };
        let context = IngestContext {
            agent: Some(&agent),
            elsewhere,
            ..IngestContext::default()
        };
        let facts = harness().ingest(report, &context).observed.into_iter();
        let seen = facts.filter_map(|keyed| match keyed.fact {
            Observed::SeenAt(seen) => Some(seen),
            _ => None,
        });
        seen.collect::<Vec<_>>()
    };
    let there = json!({ "at": "127.0.0.1:4096", "folder": "/work" });
    let at = ([127, 0, 0, 1], 4096).into();
    assert_eq!(seen(&there, true), [Some((at, "/work".to_owned()))]);
    assert_eq!(seen(&there, false), []);
    for none in [
        json!({}),
        json!({ "away": "gone" }),
        json!({ "at": "127.0.0.1:4096", "folder": null }),
        json!({ "at": "127.0.0.1:4096", "folder": "work" }),
        json!({ "at": "192.0.2.1:4096", "folder": "/work" }),
        json!({ "at": "devbox:4096", "folder": "/work" }),
    ] {
        assert_eq!(seen(&none, true), [None], "{none}");
    }
}

#[test]
fn reports_the_last_measured_step_without_counting_it_as_spending() {
    let mut state = json!({"session_id":"ses_one", "active":[], "usage":{
        "model":"fake/one", "effort":"high", "summary":"msg_02", "used": 85_500, "window": 1_000_000
    }});
    let observations = read("State", &state).observed;
    let memory: Vec<_> = observations
        .iter()
        .filter_map(|k| match &k.fact {
            Observed::LastSummary { .. } | Observed::Usage { .. } | Observed::Filled { .. } => {
                Some(&k.fact)
            }
            _ => None,
        })
        .collect();
    assert!(matches!(memory.as_slice(), [
        Observed::LastSummary { id, .. }, Observed::Usage { .. }, Observed::Filled {
            tokens: 85_500,
            window: Some(1_000_000),
            share: None
        }
    ] if id == "msg_02"));
    state["usage"].as_object_mut().unwrap().remove("summary");
    assert!(
        !read("State", &state)
            .observed
            .iter()
            .any(|k| matches!(k.fact, Observed::Filled { .. }))
    );
    let found = observations
        .into_iter()
        .find_map(|keyed| match keyed.fact {
            Observed::Usage { usage, spent: None } => Some(usage),
            _ => None,
        })
        .unwrap();
    assert_eq!(found.model.as_deref(), Some("fake/one"));
    assert_eq!(found.effort.unwrap().as_str(), "high");
    assert_eq!(found.context_used_tokens, Some(85_500));
    assert_eq!(found.context_window_tokens, Some(1_000_000));
    assert_eq!(found.context_used_percent, Some(9.0));
}
