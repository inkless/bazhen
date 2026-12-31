//! What the content tests share: a value that holds text a person or an agent wrote, or bytes a
//! terminal carried, shows how long it is, never the text.

/// Asserts that neither `{:?}` nor `{:#?}` of `value` shows `s3cret`, the secret each test puts in
/// what it hides, as text or as a derive would show its bytes, and that `{:?}` shows each of
/// `shows`, so a `Debug` that showed nothing fails too.
pub(crate) fn hides_the_secret(value: &impl std::fmt::Debug, shows: &[&str]) {
    let flat = format!("{value:?}");
    for text in [&flat, &format!("{value:#?}")] {
        let squashed: String = text.split_whitespace().collect();
        assert!(!squashed.contains("115,51,99,114,101,116"), "{text}");
        assert!(!text.contains("s3cret"), "{text}");
    }
    for part in shows {
        assert!(flat.contains(part), "{part} in {flat}");
    }
}

#[test]
fn the_types_the_daemon_gets_words_in_show_how_long_they_are_and_never_the_words() {
    use std::sync::Arc;

    use bazhen_harness::ToolKey;
    use bazhen_protocol::agents::{HarnessId, LaunchAgentResponse};
    use bazhen_protocol::ids::{AgentId, AttentionId};
    use bazhen_protocol::names::{LabelWord, LauncherName};

    use crate::agents::{Given, Launched};
    use crate::approver::own::{Answered, Who};
    use crate::attention::Inbox;
    use crate::hooks::approvals::{Approvals, Entry};
    use crate::idle::NotIdle;
    use crate::launchers::Launchers;
    use crate::promised::Worktree;

    let word = |text: &str| LabelWord::parse(text).unwrap();
    let agent = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789ab").unwrap();
    let given = Given {
        prompt: "the s3cret words".to_owned().into(),
        labels: [(word("team"), word("s3cret"))].into(),
        by_person: true,
        worktree: Worktree::Folder,
    };
    hides_the_secret(
        &given,
        &["text: 16", "team", "by_person: true", "worktree: Folder"],
    );
    let launched = Launched {
        answer: LaunchAgentResponse {
            agent_id: agent.clone(),
            terminal_id: None,
            event_ids: vec![7],
            model: None,
            effort: None,
            effort_unchecked: false,
        },
        settled: true,
        wrote: Some("s3cret"),
        said: Some("s3cret".to_owned()),
    };
    let shows = [
        "event_ids: [7]",
        "settled: true",
        "wrote: true",
        "said: Some(6)",
    ];
    hides_the_secret(&launched, &shows);
    let name = LauncherName::parse("mine").unwrap();
    let launchers = Launchers::one("mine", HarnessId::Codex, &["wrapper", "s3cret"]);
    let who = Who {
        harness: HarnessId::Codex,
        model: "opal".to_owned(),
        through: Some(launchers.find(&name, HarnessId::Codex).unwrap()),
    };
    hides_the_secret(&who, &["Codex", "opal", "command: 2"]);
    let answered = Answered {
        text: "no\nthe s3cret".to_owned(),
        rules: "bazhen".to_owned(),
    };
    hides_the_secret(&answered, &["text: 13", "rules: \"bazhen\""]);
    hides_the_secret(&NotIdle::Yet("s3cret".to_owned()), &["Yet(6)"]);
    hides_the_secret(&NotIdle::Stopped("s3cret".to_owned()), &["Stopped(6)"]);
    let approvals = Approvals::default();
    let item = AttentionId::parse("attn_0190a1b2c3d47abc8def0123456789ab").unwrap();
    let asked = Entry {
        agent,
        key: ToolKey {
            key: "s3cret".to_owned(),
            caller: None,
            prompt_id: None,
        },
        session: None,
        use_id: None,
        asks: None,
        responder: None,
        served: None,
        clock: None,
        asking: None,
    };
    approvals.opened(item, asked);
    hides_the_secret(&Inbox(Arc::new(approvals), Arc::default()), &["Inbox"]);
}
