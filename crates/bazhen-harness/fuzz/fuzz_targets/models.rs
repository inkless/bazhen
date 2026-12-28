#![no_main]

use std::collections::BTreeSet;
use std::future::{Future, ready};
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use bazhen_harness::{
    BoxFuture, HarnessDeps, HarnessId, MODEL_DESCRIPTION_MAX, MODEL_NAME_MAX, MODELS_MAX, Output,
    RunError, RunPort, production,
};
use libfuzzer_sys::fuzz_target;

/// A CLI that prints this when asked for its models.
struct Prints<'t>(&'t str);

impl RunPort for Prints<'_> {
    fn run<'a>(
        &'a self,
        _argv: &'a [String],
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        panic!("Claude Code is asked over its stdin");
    }

    fn run_fed<'a>(
        &'a self,
        _argv: &'a [String],
        _input: &'a str,
        _keep: usize,
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        Box::pin(ready(Ok(Output {
            code: Some(0),
            stdout: self.0.to_owned(),
            stderr: String::new(),
        })))
    }
}

/// Whether `text` is one line a list shows: not blank, no control character, at most `max` long.
fn one_line(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && !text.contains(char::is_control) && text.chars().count() <= max
}

// What Claude Code prints when asked for its models, whose format it documents nowhere: no output
// may panic the listing, and what it lists is bounded, names each model once and never its default,
// and shows each on one line of a bounded length.
fuzz_target!(|printed: &str| {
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
    let cli = Prints(printed);
    let mut listing = pin!(claude.models(None, &cli));
    let Poll::Ready(listed) = listing
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("Claude Code lists its models once its CLI has ended");
    };
    let Ok(listed) = listed else { return };
    assert!(listed.len() <= MODELS_MAX, "{}", listed.len());
    let ids: BTreeSet<&str> = listed.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids.len(), listed.len(), "an id is listed twice");
    assert!(!ids.contains("default"));
    for model in &listed {
        assert!(one_line(&model.name, MODEL_NAME_MAX), "{model:?}");
        if let Some(description) = &model.description {
            assert!(one_line(description, MODEL_DESCRIPTION_MAX), "{model:?}");
        }
    }
});
