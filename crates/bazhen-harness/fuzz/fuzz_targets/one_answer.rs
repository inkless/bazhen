#![no_main]

use bazhen_harness::{HarnessId, Output, one_answer_argv, read_one_answer};
use libfuzzer_sys::fuzz_target;
use serde_json::Value;

fn printed(code: i32, stdout: &str) -> Output {
    Output {
        code: Some(code),
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }
}

/// Whether an event Codex printed is of an item that is neither its answer, nor its reasoning, nor a
/// warning.
fn acts(line: &str) -> bool {
    let event: Value = serde_json::from_str(line).unwrap_or_default();
    let started = ["item.started", "item.updated", "item.completed"];
    event["type"]
        .as_str()
        .is_some_and(|kind| started.contains(&kind))
        && !matches!(
            event["item"]["type"].as_str(),
            Some("agent_message" | "reasoning" | "error")
        )
}

// What a harness prints when it is asked for one answer, and what Codex prints as the list of its
// MCP servers: neither may panic its reader. A run that failed has no answer, nor has a Codex that
// did anything but answer, and a list that is read has each of its servers switched off.
fuzz_target!(|text: &str| {
    for harness in [HarnessId::ClaudeCode, HarnessId::Codex] {
        assert!(read_one_answer(harness, &printed(1, text)).is_err());
        let answer = read_one_answer(harness, &printed(0, text));
        if harness == HarnessId::Codex && answer.is_ok() {
            assert!(!text.lines().any(acts), "{answer:?}");
        }
    }
    let listed = printed(0, text);
    let Ok(argv) = one_answer_argv(HarnessId::Codex, None, "rules", "model", Some(&listed)) else {
        return;
    };
    // A lone surrogate and deep nesting are read there, and not here.
    let Ok(servers) = serde_json::from_str::<Vec<Value>>(text.trim()) else {
        return;
    };
    let off = argv
        .iter()
        .find(|arg| arg.starts_with("mcp_servers={"))
        .expect("the servers are named");
    assert!(
        off.matches("enabled=false").count() >= servers.len(),
        "{off}"
    );
});
