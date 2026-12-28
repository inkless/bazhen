#![no_main]

use bazhen_harness::{
    AgentId, Gate, HarnessDeps, HarnessId, IngestContext, Ingested, Key, Observed, Report,
    prepared_json, production,
};
use libfuzzer_sys::fuzz_target;
use serde::Deserialize;
use serde::de::IgnoredAny;
use std::collections::HashMap;

/// A field's value: its text, or anything else.
#[derive(Deserialize)]
#[serde(untagged)]
enum Said {
    Text(String),
    Other(IgnoredAny),
}

// A hook's event and payload, as a hook client could post them: no report may panic the adapter,
// text that isn't JSON says nothing, and what is said is of the agent the hook ran for, by its own
// session, whose id the payload holds. Only a request for the human may come from another of its
// sessions, as one that was switched to on the screen and isn't reported yet.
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
        agent_cli: Some("/b/bazhen".to_owned()),
    });
    let opencode = harnesses
        .get(HarnessId::Opencode)
        .expect("opencode is served");
    let agent = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").expect("an agent id");
    let context = IngestContext {
        agent: Some(&agent),
        offered: &[],
        session: None,
        elsewhere: false,
        launcher: None,
    };
    let read = opencode.ingest(Report::Hook { event, payload }, &context);
    if read == Ingested::nothing() {
        return;
    }
    assert!(
        read.observed
            .iter()
            .all(|k| k.key == Key::Agent(agent.clone())
                && (k.gate == Gate::Owner
                    || matches!(
                        k.fact,
                        Observed::ApprovalAsked { .. } | Observed::QuestionAsked { .. }
                    )))
    );
    let session = read
        .origin
        .and_then(|origin| origin.session)
        .expect("a report that says something names its session");
    assert!(!session.id.is_empty());
    // As the adapter reads it: lone surrogates' escapes made U+FFFD's.
    let text = String::from_utf8_lossy(payload);
    let prepared = prepared_json(&text).expect("what is read doesn't nest too deep");
    let mut reader = serde_json::Deserializer::from_str(&prepared);
    reader.disable_recursion_limit();
    let said = HashMap::<String, Said>::deserialize(&mut reader).expect("what is read is JSON");
    assert!(matches!(said.get("session_id"), Some(Said::Text(id)) if *id == session.id));
});
