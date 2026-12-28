#![no_main]

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use bazhen_harness::{HarnessDeps, HarnessId, Listed, PAST_TITLE_MAX, production};
use libfuzzer_sys::fuzz_target;

const SESSION: &str = "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b";

// A transcript's lines, as any process of the user's could have written them: no line may panic
// the listing, it lists at most the one file, by its name, and a title it gives is trimmed and no
// longer than the listing allows.
fuzz_target!(|text: &str| {
    let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let harnesses = production(HarnessDeps {
        new_session_id: Box::new(|| "s".to_owned()),
        hook_command: "bazhen-hook".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: "/home/u".to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(move |_, line| lines.iter().any(|l| line(l))),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| {
            vec![Listed {
                name: format!("{SESSION}.jsonl"),
                modified_ms: 1_000,
            }]
        }),
        now_ms: Box::new(|| 0),
        daemon_socket: String::new(),
        real_path: std::sync::Arc::new(|_| None),
        agent_cli: None,
    });
    let claude = harnesses
        .get(HarnessId::ClaudeCode)
        .expect("Claude Code is served");
    let mut listing = pin!(claude.past_sessions("/w", None));
    let Poll::Ready(listed) = listing
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("Claude Code lists its past sessions without waiting");
    };
    let listed = listed.expect("Claude Code lists from its files");
    assert!(listed.len() <= 1, "{listed:?}");
    for past in listed {
        assert_eq!(past.id, SESSION);
        if let Some(title) = past.title {
            assert_eq!(title.trim(), title);
            assert!(!title.is_empty() && title.chars().count() <= PAST_TITLE_MAX);
        }
    }
});
