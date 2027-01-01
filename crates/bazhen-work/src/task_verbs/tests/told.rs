//! The text each agent was given at its launch, as the core serves it to the human: held to what the
//! store keeps of real launches, and to what the files say now.

use bazhen_protocol::told::{AgentToldResponse, TodaysText, ToldOf, ToldPart};

use super::folders::{launched_as, notebook};
use super::routes::{router, send};
use super::start::assignee;
use super::texts::{texts, write};
use super::worktrees::{in_a_repository, start};
use super::*;

/// A preset of the person's own, whose agents keep notes in a folder of their own.
const SCRIBE: &str =
    "---\ntitle: Scribe\nnotesFolder: notes/{{name}}\n---\nWrite it as {{name}} in {{folder}}.\n";

fn told(f: &Fixture, agent: &str) -> AgentToldResponse {
    let path = format!("/v1/agents/{agent}/told");
    let (status, body) = send(f, &router(f, true), "GET", &path, None);
    assert_eq!(status, 200, "{body}");
    serde_json::from_value(body).unwrap()
}

/// The parts of a text `agent` was given, and how today's compares.
fn text(f: &Fixture, agent: &str) -> (Vec<ToldPart>, TodaysText) {
    match told(f, agent) {
        AgentToldResponse::Told { parts, today, .. } => (parts, today),
        other => panic!("{agent}: {other:?}"),
    }
}

fn today(f: &Fixture, agent: &str) -> TodaysText {
    text(f, agent).1
}

fn joined(parts: &[ToldPart]) -> String {
    parts.iter().map(|part| part.text.as_str()).collect()
}

fn kinds(parts: &[ToldPart]) -> Vec<ToldOf> {
    parts.iter().map(|part| part.of).collect()
}

fn kept(f: &Fixture, agent: &str) -> Option<String> {
    let agent = agent.to_owned();
    on_store(f, move |store| store.reads().given_prompt(&agent)).unwrap()
}

/// Runs `sql` on the row of what `agent` was given.
fn as_kept(f: &Fixture, agent: &str, set: &'static str) {
    let agent = agent.to_owned();
    let changed = sql(f, move |db| {
        db.execute(
            &format!("UPDATE agent_prompts SET {set} WHERE agent_id = ?"),
            [agent],
        )
    });
    assert_eq!(changed, 1);
}

/// An agent of no preset, launched with `extra`.
fn plain(f: &Fixture, key: &str, extra: &Value) -> String {
    let mut body = json!({ "idempotencyKey": key, "harness": "claude-code", "cwd": "~/repo" });
    let extra = extra.as_object().unwrap().clone();
    body.as_object_mut().unwrap().extend(extra);
    let (status, launched) = send(f, &router(f, true), "POST", "/v1/agents", Some(&body));
    assert_eq!(status, 200, "{launched}");
    launched["agentId"].as_str().unwrap().to_owned()
}

#[test]
fn serves_the_very_text_each_agent_was_launched_on_in_its_parts_and_says_when_today_s_is_another() {
    use ToldOf::{Folder, Preset, Shared};
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let mut agents = vec![(plain(&f, "none", &json!({})), vec![Shared])];
    for preset in texts(&f).presets {
        let key = preset.key.as_str();
        let parts = preset.parts.iter().map(|part| part.of.name());
        let parts = parts.map(|of| serde_json::from_value(of.into()).unwrap());
        let agent = launched_as(&f, &format!("a-{key}"), key, Some("repo"));
        agents.push((agent, parts.collect()));
    }
    assert_eq!(agents.last().unwrap().1, [Shared, Preset, Folder]);
    let before: Vec<_> = agents.iter().map(|(agent, _)| text(&f, agent)).collect();
    for ((agent, parts), (served, today)) in agents.iter().zip(&before) {
        assert_eq!(
            (Some(joined(served)), kinds(served), *today),
            (kept(&f, agent), parts.clone(), TodaysText::Same),
            "{agent}"
        );
    }
    write(&f.config().join("prompts/bazhen.md"), "Other words.");
    for ((agent, _), (served, _)) in agents.iter().zip(before) {
        assert_eq!(text(&f, agent), (served, TodaysText::Different));
    }
}

#[test]
fn an_agent_is_launched_on_the_user_s_own_words_as_written_and_shown_them_as_a_part() {
    use ToldOf::{Own, Preset, Shared};
    let f = fixture();
    let own = "Ask {{name}} in {{folder}}/x first.";
    write(&f.config().join("AGENTS.md"), own);
    let served = texts(&f);
    let words = |text: &str| bazhen_protocol::presets::TextPiece::Words {
        text: text.to_owned(),
    };
    assert_eq!(served.own, own);
    let last = served.presets[0].parts.last().unwrap();
    assert_eq!(last.pieces, [words(&format!("\n\n{own}"))]);
    let of_none = plain(&f, "none", &json!({}));
    let of_worker = launched_as(&f, "worker", "worker", Some("repo"));
    for (agent, parts) in [
        (of_none, vec![Shared, Own]),
        (of_worker, vec![Shared, Preset, Own]),
    ] {
        let (told, today) = text(&f, &agent);
        assert_eq!((kinds(&told), today), (parts, TodaysText::Same));
        assert_eq!(told.last().unwrap().text, format!("\n\n{own}"));
        assert_eq!(Some(joined(&told)), kept(&f, &agent));
    }
}

/// The text a Minimal agent was given, joined, whose each part is, and how today's compares.
fn text_of_minimal(f: &Fixture, agent: &str) -> (String, Vec<ToldOf>, TodaysText) {
    match told(f, agent) {
        AgentToldResponse::Told {
            parts,
            today,
            minimal: true,
        } => (joined(&parts), kinds(&parts), today),
        other => panic!("{agent}: {other:?}"),
    }
}

#[test]
fn a_minimal_agent_is_launched_on_its_short_text_and_the_user_s_own_words_and_shown_both() {
    use ToldOf::{Minimal, Own};
    let f = fixture();
    let own = "Ask {{name}} in {{folder}}/x first.";
    let none = json!({ "instructions": "none" });
    let short = texts(&f).minimal;
    assert!(short.starts_with("You run in Bazhen"), "{short}");
    let without = plain(&f, "without", &none);
    write(&f.config().join("AGENTS.md"), own);
    let with = plain(&f, "with", &none);
    let id = with.clone();
    let stored = on_store(&f, move |store| store.reads().kept_prompt(&id))
        .unwrap()
        .unwrap();
    assert_eq!(stored.parts().first(), Some(&("plain", short.as_str())));
    write(&f.config().join("prompts/minimal.md"), " \n");
    let own_alone = plain(&f, "own-alone", &none);
    assert_eq!(texts(&f).minimal, "");
    let both = format!("{short}\n\n{own}");
    for (agent, text, parts, today) in [
        (
            without,
            short.as_str(),
            vec![Minimal],
            TodaysText::Different,
        ),
        (with, &both, vec![Minimal, Own], TodaysText::Different),
        (own_alone, own, vec![Own], TodaysText::Same),
    ] {
        assert_eq!(kept(&f, &agent).as_deref(), Some(text));
        assert_eq!(text_of_minimal(&f, &agent), (text.to_owned(), parts, today));
    }
}

#[test]
fn serves_what_an_agent_was_told_of_its_worktree_as_a_part_that_makes_its_text_no_other() {
    let (f, _) = in_a_repository();
    let answer = start(&f, &super::made(&f, "c", "b"), "s", &json!({}));
    let agent = assignee(&f, &answer);
    let (parts, today) = text(&f, agent.as_str());
    let last = parts.last().unwrap();
    assert_eq!(
        (last.of, last.text.trim_start(), today),
        (
            ToldOf::Worktree,
            answer.1["notice"].as_str().unwrap(),
            TodaysText::Same
        )
    );
    assert_eq!(Some(joined(&parts)), kept(&f, agent.as_str()));
}

#[test]
fn serves_what_an_agent_told_nothing_else_was_told_of_its_worktree() {
    let (f, _) = in_a_repository();
    let prompts = f.config().join("prompts");
    for blank in ["bazhen.md", "preset.md"] {
        write(&prompts.join(blank), " \n");
    }
    let answer = start(&f, &super::made(&f, "c", "b"), "s", &json!({}));
    let worktree = answer.1["notice"].as_str().map(str::to_owned);
    assert!(worktree.is_some(), "{}", answer.1);
    let agent = assignee(&f, &answer);
    assert_eq!(
        told(&f, agent.as_str()),
        AgentToldResponse::Nothing { worktree }
    );
}

#[test]
fn tells_an_agent_told_nothing_from_one_whose_text_was_not_kept() {
    let f = fixture();
    write(&f.config().join("prompts/minimal.md"), "");
    let agent = plain(&f, "none", &json!({ "instructions": "none" }));
    assert_eq!(
        told(&f, &agent),
        AgentToldResponse::Nothing { worktree: None }
    );
    let gone = agent.clone();
    sql(&f, move |db| {
        db.execute("DELETE FROM agent_prompts WHERE agent_id = ?", [gone])
    });
    assert_eq!(told(&f, &agent), AgentToldResponse::Unkept);
    let nobody = send(
        &f,
        &router(&f, true),
        "GET",
        "/v1/agents/agent_none/told",
        None,
    );
    assert_eq!(nobody.0, 404, "{}", nobody.1);
}

#[test]
fn serves_a_text_whose_parts_are_not_known_whole_and_says_of_today_s_only_what_is_sure() {
    let f = fixture();
    let agent = launched_as(&f, "ada", "worker", Some("repo"));
    let whole = |parts: &[ToldPart]| {
        assert_eq!(kinds(parts), [ToldOf::Whole]);
        assert_eq!(Some(joined(parts)), kept(&f, &agent));
    };
    for unread in [
        "parts = NULL",
        "parts = 'shared'",
        r#"parts = '[{"of":"a later daemon''s","at":0}]'"#,
        r#"parts = '[{"of":"shared","at":0},{"of":"preset","at":9999999}]'"#,
    ] {
        as_kept(&f, &agent, unread);
        let (parts, today) = text(&f, &agent);
        whole(&parts);
        assert_eq!(today, TodaysText::Same, "{unread}");
    }
    as_kept(&f, &agent, "text = text || char(10, 10) || 'The folder.'");
    let (parts, more) = text(&f, &agent);
    whole(&parts);
    as_kept(&f, &agent, "text = 'Not ' || text");
    assert_eq!(
        (more, today(&f, &agent)),
        (TodaysText::Unknown, TodaysText::Different)
    );
}

#[test]
fn says_today_s_text_is_another_once_its_preset_s_own_words_are() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let agent = launched_as(&f, "ada", "scribe", Some("repo"));
    let before = text(&f, &agent);
    f.preset_file("scribe", &format!("{SCRIBE}\nAnd one thing more.\n"));
    assert_eq!(before.1, TodaysText::Same);
    assert_eq!(text(&f, &agent), (before.0, TodaysText::Different));
}

#[test]
fn says_today_s_text_is_gone_with_its_preset_but_follows_one_that_was_renamed() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let [scribe, lead] = [("ada", "scribe"), ("bob", "lead")]
        .map(|(name, preset)| launched_as(&f, name, preset, Some("repo")));
    std::fs::remove_file(f.config().join("presets/scribe.md")).unwrap();
    sql(&f, |db| {
        let renamed = "UPDATE agent_labels SET value = 'coordinator' WHERE value = 'lead'";
        db.execute(renamed, ())
    });
    let (parts, gone) = text(&f, &scribe);
    assert_eq!(
        (Some(joined(&parts)), gone, today(&f, &lead)),
        (kept(&f, &scribe), TodaysText::Gone, TodaysText::Same)
    );
}

#[test]
fn compares_the_text_of_a_renamed_agent_by_the_name_it_was_launched_with_and_makes_no_folder() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let agent = launched_as(&f, "ada", "scribe", Some("repo"));
    let rename = json!({ "idempotencyKey": "n", "name": "eve" });
    let path = format!("/v1/agents/{agent}/rename");
    assert_eq!(
        send(&f, &router(&f, true), "POST", &path, Some(&rename)).0,
        200
    );
    sql(&f, |db| db.execute("DELETE FROM projects", ()));
    let forgotten = today(&f, &agent);
    let folder = notebook(&f).join("projects/repo");
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(
        (forgotten, today(&f, &agent), folder.exists()),
        (TodaysText::Same, TodaysText::NoFolder, false)
    );
}
