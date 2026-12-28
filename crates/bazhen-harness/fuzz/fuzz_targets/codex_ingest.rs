#![no_main]

use bazhen_harness::{
    AgentId, Gate, HarnessDeps, HarnessId, Held, IngestContext, Ingested, Key, Observed, Reply,
    Report, compiled, prepared_json,
};
use libfuzzer_sys::fuzz_target;
use serde::Deserialize;
use serde::de::IgnoredAny;

// One notification, request or terminal title from Codex's app-server, as a server could send
// it: no report may panic the adapter, text that isn't JSON says nothing, every fact is about a
// thread, the account or the agent a title is for, nothing is gated, and only a request is held,
// with no deadline, since the TUI asks the same request. The harness routes a notification or a
// request to the thread each of its facts is about, and nothing else anywhere.
fuzz_target!(|input: (u8, &str, &[u8], &str)| {
    let (kind, method, params, text) = input;
    let harnesses = compiled(HarnessDeps {
        new_session_id: Box::new(String::new),
        hook_command: String::new(),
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
    let codex = harnesses
        .get(HarnessId::Codex)
        .expect("Codex is compiled in");
    let agent = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").expect("an agent id");
    let context = IngestContext {
        agent: (kind & 4 == 0).then_some(&agent),
        offered: &[],
        session: None,
        elsewhere: false,
        launcher: None,
    };
    let report = match kind % 4 {
        0 => Report::Notification { method, params },
        1 => Report::ServerRequest {
            method,
            params,
            id: text,
        },
        2 => Report::TerminalTitle { title: text },
        _ => Report::Hook {
            event: method,
            payload: params,
        },
    };
    let routed = codex.route(&report);
    if kind % 4 >= 2 {
        assert_eq!(routed, None);
    }
    let read = codex.ingest(report, &context);
    // Params the adapter refuses, as lossy UTF-8 read as `prepared_json` makes it, say nothing:
    // text serde_json refuses of that isn't JSON. `IgnoredAny` accepts a number past a double's
    // range, which the adapter refuses, so this holds one way there: what it refuses, the adapter
    // does, not the converse.
    let text = String::from_utf8_lossy(params);
    let not_json = prepared_json(&text).is_none_or(|prepared| {
        let mut reader = serde_json::Deserializer::from_str(&prepared);
        reader.disable_recursion_limit();
        IgnoredAny::deserialize(&mut reader)
            .and_then(|_| reader.end())
            .is_err()
    });
    if matches!(report, Report::Hook { .. }) || (not_json && kind % 4 < 2) {
        assert_eq!(read, Ingested::nothing());
    }
    assert_eq!((read.origin.clone(), read.reply_gate), (None, Gate::None));
    for keyed in &read.observed {
        assert_eq!(keyed.gate, Gate::None);
        match (&keyed.key, &keyed.fact) {
            (Key::Agent(id), _) => assert!(kind % 4 == 2 && *id == agent),
            (Key::Account, Observed::AccountLimits(_) | Observed::SessionAnnounced { .. }) => {}
            (Key::Session(thread), _) => assert!(kind % 4 < 2 && routed.as_ref() == Some(thread)),
            other => panic!("{other:?}"),
        }
    }
    match &read.reply {
        Reply::Quiet => {}
        Reply::Hold(Held::Approval { key, wait_ms: None }) => {
            assert_eq!(kind % 4, 1);
            assert!(read.observed.iter().any(|k| matches!(
                &k.fact,
                Observed::ApprovalAsked { key: asked, .. }
                | Observed::QuestionAsked { key: asked, here: true, .. } if asked == key
            )));
        }
        other => panic!("{other:?}"),
    }
});
