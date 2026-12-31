//! `bazhen skills`, which asks the daemon, and `bazhen skills example`, which asks none and writes a
//! folder.

use std::fs;
use std::path::Path;

use bazhen_protocol::skills::{SkillResponse, SkillsResponse};
use serde_json::json;

use crate::support::{Res, Scene};

const EXAMPLE: [&str; 3] = ["skills", "example", "question-plan"];

#[test]
fn skills_lists_each_then_each_skipped_then_who_takes_none_and_what_to_know_of_codex() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<SkillsResponse>(
        "GET /v1/skills",
        json!({
            "skills": [{ "name": "release-note", "description": "Writes one.", "folder": "/s/release-note" }],
            "problems": [{ "file": "skills/ask/SKILL.md", "problem": "no such file" }],
            "refused": [
                { "harness": "claude-code", "launcher": null, "why": "it is off" },
                { "harness": "codex", "launcher": "gateway", "why": "it is old" },
            ],
            "folder": "/s",
        }),
    )?;
    let ran = s.bazhen(&["skills"])?;
    assert_eq!(
        ran.stdout,
        "release-note  Writes one.\n\
         skipped skills/ask/SKILL.md: no such file\n\
         not given to claude-code: it is off\n\
         not given to codex through gateway: it is old\n\
         Codex shows its model a skill's name alone, so the name says what it is for. A Codex \
         conversation from before your first skill gets none: start a new agent.\n"
    );
    assert_eq!(s.bazhen(&["skills", "list"])?, ran);
    Ok(())
}

#[test]
fn skills_says_where_they_would_be_when_there_are_none() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<SkillsResponse>(
        "GET /v1/skills",
        json!({ "skills": [], "problems": [], "refused": [], "folder": "/s" }),
    )?;
    assert_eq!(
        s.bazhen(&["skills"])?.stdout,
        "There are no skills in /s. bazhen docs skills says how to write one.\n"
    );
    Ok(())
}

#[test]
fn skills_with_a_name_prints_where_it_is_and_its_file_and_takes_no_more_words() -> Res<()> {
    let s = Scene::new()?;
    let text = "---\nname: release-note\n---\n\nAsk.\n";
    s.daemon.answer::<SkillResponse>(
        "GET /v1/skills/release-note",
        json!({
            "name": "release-note",
            "description": "Writes one.",
            "folder": "/s/release-note",
            "text": text,
        }),
    )?;
    let ran = s.bazhen(&["skills", "release-note"])?;
    assert_eq!(ran.stdout, format!("in /s/release-note\n\n{text}"));
    let more = s.bazhen(&["skills", "release-note", "x"])?;
    assert_eq!(more.code, 2);
    assert!(
        more.stderr.starts_with("skills with a name takes no x"),
        "{}",
        more.stderr
    );
    Ok(())
}

#[test]
fn skills_example_writes_the_one_the_docs_show_never_over_yours_and_says_who_gets_it() -> Res<()> {
    let s = Scene::new()?;
    let at = s.home.join("config/skills/question-plan");
    let ran = s.bazhen(&EXAMPLE)?;
    let said = format!("question-plan is in {}\nEvery agent gets it", at.display());
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert!(ran.stdout.starts_with(&said), "{}", ran.stdout);
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/skills");
    let shown = fs::read_to_string(docs.join("question-plan/SKILL.md"))?;
    assert_eq!(fs::read_to_string(at.join("SKILL.md"))?, shown);
    let printed = s.bazhen(&["docs", "skills/question-plan"])?;
    assert_eq!(printed.stdout, shown);
    fs::write(at.join("SKILL.md"), "mine")?;
    let again = s.bazhen(&EXAMPLE)?;
    let there = "is there already, and nothing was written. Move it away first.\n";
    assert_eq!(again.code, 1);
    assert!(again.stderr.ends_with(there), "{}", again.stderr);
    assert_eq!(fs::read_to_string(at.join("SKILL.md"))?, "mine");
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
