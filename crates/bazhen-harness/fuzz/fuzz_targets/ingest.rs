#![no_main]

use bazhen_harness::{
    AgentId, Answer, Gate, Given, HarnessDeps, HarnessId, Held, IngestContext, Ingested, Key,
    Observed, Pending, Reply, Report, Resolution, prepared_json, production,
};
use libfuzzer_sys::fuzz_target;
use serde::Deserialize;
use serde::de::IgnoredAny;

// A hook's event and payload, as a hook client could post them: no report may panic the
// adapter, text that isn't JSON says nothing, every fact is about the agent the hook ran for, a
// report is held open only by the hook that waits for its answer, and each tool call's key is the
// JSON of who made it, in which prompt, and the call.
fuzz_target!(|input: (&str, &[u8])| {
    let (event, payload) = input;
    let harnesses = production(HarnessDeps {
        new_session_id: Box::new(|| "s".to_owned()),
        hook_command: "bazhen-hook".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: "/home/u".to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: String::new(),
        real_path: std::sync::Arc::new(|_| None),
        agent_cli: None,
    });
    let claude = harnesses
        .get(HarnessId::ClaudeCode)
        .expect("Claude Code is served");
    let agent = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").expect("an agent id");
    let offered = ["msg_1".to_owned()];
    let context = IngestContext {
        agent: Some(&agent),
        offered: &offered,
        session: None,
        elsewhere: false,
        launcher: None,
    };
    let read = claude.ingest(Report::Hook { event, payload }, &context);
    // The adapter reads the payload as lossy UTF-8, then as `prepared_json` makes it, which is none
    // for nesting past its limit; text serde_json refuses of that isn't JSON. `IgnoredAny` reads
    // what `Value` would, but not as JSON text when an object's first key is a raw value's private
    // name. It accepts a number past a double's range, which the adapter refuses, so this holds
    // one way there: what it refuses, the adapter does, not the converse.
    let text = String::from_utf8_lossy(payload);
    let refused = prepared_json(&text).is_none_or(|prepared| {
        let mut reader = serde_json::Deserializer::from_str(&prepared);
        reader.disable_recursion_limit();
        IgnoredAny::deserialize(&mut reader)
            .and_then(|_| reader.end())
            .is_err()
    });
    if refused {
        assert_eq!(read, Ingested::nothing());
        return;
    }
    assert!(
        read.observed
            .iter()
            .all(|k| k.key == Key::Agent(agent.clone()))
    );
    match &read.reply {
        Reply::Hold(Held::Waiter) => assert_eq!(event, "wait"),
        Reply::Hold(Held::Fold { .. }) => assert_eq!(event, "PostToolUse"),
        Reply::Hold(Held::Approval { wait_ms, .. }) => {
            assert_eq!(
                (event, *wait_ms),
                ("PermissionRequest", Some(1_728_000_000))
            );
        }
        Reply::Quiet => {}
        Reply::Now(_) => panic!("Claude Code answers no hook before the daemon resolves it"),
    }
    // Only a waiter or a fold is held for the agent's own session alone, and mail and turns are
    // taken only from it.
    let held_for_owner = matches!(read.reply, Reply::Hold(Held::Waiter | Held::Fold { .. }));
    assert_eq!(read.reply_gate == Gate::Owner, held_for_owner);
    for k in &read.observed {
        let owners = matches!(
            k.fact,
            Observed::Ready { .. }
                | Observed::PromptStarted { .. }
                | Observed::TurnStarted
                | Observed::TurnEnded { .. }
                | Observed::TurnFailed { .. }
                | Observed::MessageObserved { .. }
                | Observed::SessionStarted { .. }
        );
        assert!(!owners || k.gate == Gate::Owner, "{k:?}");
        let in_session = matches!(
            k.fact,
            Observed::Activity(_)
                | Observed::Usage { .. }
                | Observed::SubagentStarted { .. }
                | Observed::SubagentStopped { .. }
                | Observed::SubagentsLeft { .. }
                | Observed::Background { .. }
                | Observed::BackgroundOver(_)
        );
        assert!(!in_session || k.gate != Gate::None, "{k:?}");
        let anyones = matches!(k.fact, Observed::TurnOver | Observed::SubagentOver { .. });
        assert!(!anyones || k.gate == Gate::None, "{k:?}");
    }
    let activities = read
        .observed
        .iter()
        .filter(|k| matches!(k.fact, Observed::Activity(_)));
    assert!(activities.count() <= 1);
    for fact in read.observed.iter().map(|k| &k.fact) {
        // What the inbox may answer, it can: each question by the first it offers, or in words.
        if let Observed::QuestionAsked {
            key,
            asks,
            here: true,
            ..
        } = fact
        {
            let given: Vec<_> = asks
                .iter()
                .map(|ask| Given {
                    picks: ask.options.first().map(|_| 0).into_iter().collect(),
                    words: "w".to_owned(),
                })
                .collect();
            let answer = claude.answer(&Pending::Question { key }, Resolution::Answers(&given));
            assert!(matches!(answer, Answer::Hook(_)), "{answer:?}");
        }
        let key = match fact {
            Observed::ToolStarted { key, .. }
            | Observed::ApprovalAsked { key, .. }
            | Observed::QuestionAsked { key, .. } => key,
            _ => continue,
        };
        let mut text = serde_json::Deserializer::from_str(&key.key);
        text.disable_recursion_limit();
        // The call is passed over, not read as a `Value`, which would read a tool input whose
        // first key is serde_json's raw value's name as JSON text.
        let (caller, prompt_id, _, _): (String, Option<String>, IgnoredAny, IgnoredAny) =
            serde::Deserialize::deserialize(&mut text).expect("a tool key is a JSON array of four");
        assert_eq!(caller, key.caller.as_deref().unwrap_or("main"));
        assert_eq!(prompt_id.as_deref(), key.prompt_id.as_deref());
    }
});
