#![no_main]

use bazhen_harness::{
    AgentId, HarnessDeps, HarnessId, IngestContext, Observed, Report, ThroughLauncher, production,
};
use libfuzzer_sys::fuzz_target;

const STOP: &[u8] = br#"{"session_id":"s","transcript_path":"/c/s.jsonl"}"#;

// The end of a transcript, as any process of the user's could have written it, read for how full
// the context of an agent on a launcher is: no line may panic the adapter or overflow a sum, what
// it says it says twice alike, once for the list and once for the reminder, and no share is past
// the whole.
fuzz_target!(|input: (Option<u64>, &str)| {
    let (shortened_at, text) = input;
    let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let harnesses = production(HarnessDeps {
        new_session_id: Box::new(|| "s".to_owned()),
        hook_command: "bazhen-hook".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: "/home/u".to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(move |_, line| lines.iter().rev().any(|l| line(l))),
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
    let context = IngestContext {
        agent: Some(&agent),
        launcher: Some(ThroughLauncher { shortened_at }),
        ..IngestContext::default()
    };
    let report = Report::Hook {
        event: "Stop",
        payload: STOP,
    };
    let read = claude.ingest(report, &context);
    let listed = read.observed.iter().find_map(|k| match &k.fact {
        Observed::Usage { usage, spent } => {
            assert_eq!(*spent, None);
            Some(usage.clone())
        }
        _ => None,
    });
    let reminds = read.observed.iter().find_map(|k| match k.fact {
        Observed::Filled {
            tokens,
            window,
            share,
        } => Some((tokens, window, share)),
        _ => None,
    });
    assert_eq!(listed.is_some(), reminds.is_some());
    if let (Some(usage), Some((tokens, window, share))) = (listed, reminds) {
        assert_eq!(usage.context_used_tokens, Some(tokens));
        assert_eq!(usage.context_window_tokens, window);
        assert!(tokens > 0);
        assert!(share.is_none_or(|share| share <= 100));
        let percent = usage.context_used_percent;
        assert_eq!(percent.is_some(), share.is_some());
        assert!(percent.is_none_or(|percent| (0.0..=100.0).contains(&percent)));
    }
});
