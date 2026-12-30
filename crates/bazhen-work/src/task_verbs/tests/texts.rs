//! What agents start with, as the human reads it: held to what the store keeps of real launches.

use std::path::Path;

use bazhen_protocol::presets::{FilledIn, ReminderText, StartTextsResponse, TextPiece};

use super::folders::notebook;
use super::routes::{router, send};
use super::*;

pub(super) fn texts(f: &Fixture) -> StartTextsResponse {
    let (status, body) = send(f, &router(f, true), "GET", "/v1/presets/texts", None);
    assert_eq!(status, 200, "{body}");
    serde_json::from_value(body).unwrap()
}

/// `pieces` as one text, `value` giving what goes in each place.
pub(super) fn filled<'a>(
    pieces: impl IntoIterator<Item = &'a TextPiece>,
    value: impl Fn(FilledIn) -> String,
) -> String {
    let said = pieces.into_iter().map(|piece| match piece {
        TextPiece::Words { text } => text.clone(),
        TextPiece::Filled { with } => value(*with),
    });
    said.collect()
}

/// The text the store keeps for `agent`, and its name.
fn kept(f: &Fixture, agent: &str) -> (String, String) {
    let agent = agent.to_owned();
    sql(f, move |db| {
        db.query_row(
            "SELECT p.text, a.name FROM agent_prompts p JOIN agent_sessions a ON a.id = p.agent_id
             WHERE a.id = ?",
            [agent],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    })
}

pub(super) fn write(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

/// Launches an agent of each preset there is, and holds the text each was given to the one shown,
/// and what the daemon tells an agent of none to the shared one.
fn shows_what_each_launch_gives(f: &Fixture, called: &str) {
    let shown = texts(f);
    let folder = notebook(f).join("projects/repo").display().to_string();
    let told = crate::presets::told(&f.config())
        .now(&std::collections::BTreeMap::new())
        .prompt;
    let shared = filled(&shown.shared, |with| with.placeholder().to_owned());
    assert_eq!(shared, told.text(), "{called}");
    assert!(shown.presets.len() > 3, "{called}: {:?}", shown.presets);
    for preset in &shown.presets {
        let ask = json!({
            "idempotencyKey": format!("{called}-{}", preset.key),
            "harness": "claude-code",
            "cwd": "~/repo",
        });
        let path = format!("/v1/presets/{}/agents", preset.key);
        let (status, launched) = send(f, &router(f, true), "POST", &path, Some(&ask));
        assert_eq!(status, 200, "{path}: {launched}");
        let (told, name) = kept(f, launched["agentId"].as_str().unwrap());
        let pieces = preset.parts.iter().flat_map(|part| &part.pieces);
        let shown = filled(pieces, |with| match with {
            FilledIn::Folder => folder.clone(),
            FilledIn::Name => name.clone(),
            other => panic!("{path}: a launch fills in no {other:?}"),
        });
        assert_eq!(shown, told, "{called}: {path}");
    }
}

#[test]
fn shows_the_text_a_launch_from_each_preset_gives_its_agent_whatever_the_human_s_files_say() {
    let f = fixture();
    f.preset_file(
        "tester",
        "---\ntitle: Tester\nnotesFolder: tests/by-{{name}}\n---\nTest it as {{name}}, in \
         {{folder}}/{{name}}, never in {{worktree}}.\n",
    );
    shows_what_each_launch_gives(&f, "shipped");
    let prompts = f.config().join("prompts");
    for (called, template) in [
        ("reordered", "{{prompt}}\n\n{{bazhen}}\n\n{{title}}"),
        (
            "repeated",
            "{{bazhen}}\n{{bazhen}}\n{{title}}{{prompt}}{{title}}",
        ),
        ("left-out", "Only {{title}}."),
        ("blank", ""),
    ] {
        write(&prompts.join("preset.md"), template);
        shows_what_each_launch_gives(&f, called);
    }
}

#[test]
fn shows_whose_words_each_part_is_in_the_order_the_human_s_template_gives_them() {
    use bazhen_protocol::presets::PartOf::{Folder, Preset, Shared};
    let f = fixture();
    f.preset_file(
        "tester",
        "---\ntitle: Tester\nnotesFolder: tests\n---\nTest it.\n",
    );
    let order = || {
        let shown = texts(&f);
        let tester = shown.presets.iter().find(|p| p.key.as_str() == "tester");
        let parts = &tester.unwrap().parts;
        parts.iter().map(|part| part.of).collect::<Vec<_>>()
    };
    let shipped = order();
    write(
        &f.config().join("prompts/preset.md"),
        "{{title}}: {{prompt}}\n\n{{bazhen}}",
    );
    assert_eq!(
        (shipped, order()),
        (vec![Shared, Preset, Folder], vec![Preset, Shared, Folder])
    );
}

#[test]
fn shows_the_reminders_as_they_would_be_sent_now() {
    let f = fixture();
    let shipped = texts(&f).reminders;
    write(&f.config().join("reminders/nearly-full.md"), " \n");
    std::fs::write(f.config().join("reminders/shortened.md"), b"\xff").unwrap();
    let now = texts(&f).reminders;
    let sent = |text: &str| ReminderText::Sent {
        text: text.to_owned(),
    };
    assert_eq!(
        [
            shipped.nearly_full,
            shipped.shortened,
            now.nearly_full,
            now.shortened
        ],
        [
            sent(bazhen_work_config::reminders::NEARLY_FULL),
            sent(bazhen_work_config::reminders::SHORTENED),
            ReminderText::Off,
            ReminderText::Unusable {
                why: "it is not UTF-8 text".to_owned()
            }
        ]
    );
}

#[test]
fn shows_what_each_harness_s_adapter_says_its_agents_run_unasked() {
    use bazhen_protocol::agents::HarnessId;
    use bazhen_protocol::tools::{HarnessVerbs, UnaskedVerb};
    assert_eq!(
        texts(&fixture()).tools,
        [HarnessVerbs {
            harness: HarnessId::ClaudeCode,
            opening: Some("The stub says so.".to_owned()),
            verbs: vec![UnaskedVerb {
                verb: "stub go".to_owned(),
                read_only: false,
            }],
        }]
    );
}
