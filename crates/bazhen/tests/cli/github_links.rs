//! The example plugin github-links, run by itself as `bazhen plugins example` writes it: a `gh` that
//! stands in for the real one writes down which address it was asked for and answers from a file, so
//! nothing reaches GitHub.

use std::fs::{self, File, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};

use crate::support::{Ran, Res, Scene};

const PULLS: &str = "https://github.com/lark/nest/pull";

/// Called as `gh pr view <address> …`: answers with the file named as the address ends, or fails.
const GH: &str = "#!/bin/sh\nPATH=/usr/bin:/bin\nhere=${0%/*}\nprintf '%s\\n' \"$3\" >>\"$here/asked\"\n\
                  cat \"$here/${3##*/}\"\n";

struct GitHub {
    scene: Scene,
    bin: PathBuf,
}

impl GitHub {
    /// One with no pull request.
    fn new() -> Res<Self> {
        let scene = Scene::new()?;
        let wrote = scene.bazhen(&["plugins", "example", "github-links"])?;
        assert_eq!(wrote.code, 0, "{}", wrote.stderr);
        let bin = scene.root.join("bin");
        fs::create_dir(&bin)?;
        fs::write(bin.join("asked"), "")?;
        fs::write(bin.join("gh"), GH)?;
        fs::set_permissions(bin.join("gh"), Permissions::from_mode(0o755))?;
        Ok(Self { scene, bin })
    }

    /// Has the pull request `number`, open and ready but for what `with` says.
    fn has(&self, number: u32, with: &Value) -> Res<()> {
        let ready = json!({
            "number": number, "state": "OPEN", "isDraft": false, "mergeStateStatus": "CLEAN",
            "reviewDecision": "", "statusCheckRollup": [],
        });
        let fields = [&ready, with].into_iter().filter_map(Value::as_object);
        let pull: Value = fields
            .flatten()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Ok(fs::write(
            self.bin.join(number.to_string()),
            pull.to_string(),
        )?)
    }

    fn run(&self, links: &[Value]) -> Res<Ran> {
        let given: String = links.iter().map(|link| link.to_string() + "\n").collect();
        let file = self.scene.dir.join("given");
        fs::write(&file, given)?;
        let path = std::env::var("PATH")?;
        let script = self.scene.home.join("config/plugins/github-links/links.sh");
        let output = Command::new(script)
            .env_clear()
            .env("PATH", format!("{}:{path}", self.bin.display()))
            .stdin(File::open(file)?)
            .output()?;
        Ok(Ran {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8(output.stdout)?,
            stderr: String::from_utf8(output.stderr)?,
        })
    }

    /// The addresses `gh` was asked for.
    fn asked(&self) -> Res<Vec<String>> {
        let asked = fs::read_to_string(self.bin.join("asked"))?;
        Ok(asked.lines().map(str::to_owned).collect())
    }
}

fn pull(number: u32) -> Value {
    json!({
        "id": number.to_string(), "address": format!("{PULLS}/{number}"), "name": null, "labels": [],
    })
}

/// Each line `ran` printed.
fn lines(ran: &Ran) -> Res<Vec<Value>> {
    let lines = ran.stdout.lines().map(serde_json::from_str);
    Ok(lines.collect::<Result<_, _>>()?)
}

#[test]
fn labels_each_pull_request_with_how_it_stands() -> Res<()> {
    let github = GitHub::new()?;
    let failed = json!([{"name": "test", "status": "COMPLETED", "conclusion": "FAILURE"}]);
    let runs = json!([{"name": "test", "status": "IN_PROGRESS"}]);
    let stand = [
        (json!({"state": "MERGED"}), "merged", "positive"),
        (json!({"state": "CLOSED"}), "closed", "neutral"),
        (json!({"statusCheckRollup": failed}), "CI failing", "danger"),
        (
            json!({"mergeStateStatus": "DIRTY"}),
            "needs a rebase",
            "caution",
        ),
        (
            json!({"reviewDecision": "CHANGES_REQUESTED"}),
            "changes requested",
            "caution",
        ),
        (json!({"statusCheckRollup": runs}), "CI running", "accent"),
        (json!({"isDraft": true}), "draft", "neutral"),
        (
            json!({"reviewDecision": "REVIEW_REQUIRED"}),
            "waits for review",
            "accent",
        ),
        (
            json!({"mergeStateStatus": "BLOCKED"}),
            "can't merge yet",
            "accent",
        ),
        (json!({}), "ready to merge", "attention"),
    ];
    let mut expected = Vec::new();
    let mut links = Vec::new();
    for (number, (with, text, tone)) in (1..).zip(&stand) {
        github.has(number, with)?;
        links.push(pull(number));
        expected.push(json!({
            "id": number.to_string(), "name": format!("#{number}"),
            "labels": [{"text": text, "tone": tone}],
        }));
    }
    let ran = github.run(&links)?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(lines(&ran)?, expected);
    Ok(())
}

#[test]
fn a_pull_request_keeps_its_name_and_each_label_that_isnt_the_scripts() -> Res<()> {
    let github = GitHub::new()?;
    github.has(7, &json!({"state": "MERGED"}))?;
    let mut link = pull(7);
    link["name"] = json!("the fix");
    link["labels"] = json!([
        {"text": "CI running", "tone": "accent"}, {"text": "p1", "tone": "neutral"},
    ]);
    let ran = github.run(&[link])?;
    let labels = json!([
        {"text": "merged", "tone": "positive"}, {"text": "p1", "tone": "neutral"},
    ]);
    assert_eq!(
        lines(&ran)?,
        [json!({"id": "7", "name": "the fix", "labels": labels})]
    );
    Ok(())
}

#[test]
fn one_with_as_many_labels_as_a_link_can_have_loses_the_last_for_how_it_stands() -> Res<()> {
    let github = GitHub::new()?;
    github.has(7, &json!({"state": "MERGED"}))?;
    let mut link = pull(7);
    link["labels"] = (1..=10)
        .map(|n| json!({"text": format!("p{n}"), "tone": "neutral"}))
        .collect();
    let read = lines(&github.run(&[link])?)?;
    let labels = read.first().and_then(|line| line["labels"].as_array());
    let texts: Vec<_> = labels.into_iter().flatten().map(|l| &l["text"]).collect();
    assert_eq!(
        texts,
        [
            "merged", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8", "p9"
        ]
    );
    Ok(())
}

#[test]
fn asks_of_pull_requests_alone_and_one_it_cant_read_fails_the_run_but_not_the_others() -> Res<()> {
    let github = GitHub::new()?;
    github.has(8, &json!({}))?;
    let mut issue = pull(6);
    issue["address"] = json!("https://github.com/lark/nest/issues/6");
    let ran = github.run(&[issue, pull(7), pull(8)])?;
    let read: Vec<_> = lines(&ran)?;
    let ids: Vec<_> = read.iter().map(|line| line["id"].clone()).collect();
    assert_eq!((ran.code, ids), (1, vec![json!("8")]));
    let asked = [7, 8].map(|number| format!("{PULLS}/{number}"));
    assert_eq!(github.asked()?, asked);
    Ok(())
}

#[test]
fn a_merged_one_is_answered_as_it_was_given_and_isnt_asked_about() -> Res<()> {
    let github = GitHub::new()?;
    github.has(7, &json!({}))?;
    let mut link = pull(7);
    link["name"] = json!("the fix");
    link["labels"] = json!([
        {"text": "p1", "tone": "neutral"}, {"text": "merged", "tone": "positive"},
    ]);
    let ran = github.run(std::slice::from_ref(&link))?;
    assert_eq!((ran.code, ran.stdout), (0, format!("{link}\n")));
    assert_eq!(github.asked()?, [""; 0]);
    Ok(())
}

#[test]
fn a_closed_one_is_asked_about_and_labelled_anew_once_it_is_open_again() -> Res<()> {
    let github = GitHub::new()?;
    github.has(7, &json!({}))?;
    let mut link = pull(7);
    link["labels"] = json!([{"text": "closed", "tone": "neutral"}]);
    let ran = github.run(&[link])?;
    let labels = json!([{"text": "ready to merge", "tone": "attention"}]);
    assert_eq!(
        lines(&ran)?,
        [json!({"id": "7", "name": "#7", "labels": labels})]
    );
    Ok(())
}

#[test]
fn one_merged_since_it_was_labelled_is_asked_about_once() -> Res<()> {
    let github = GitHub::new()?;
    github.has(7, &json!({"state": "MERGED"}))?;
    let mut link = pull(7);
    link["labels"] = json!([{"text": "ready to merge", "tone": "attention"}]);
    let merged = json!([{"text": "merged", "tone": "positive"}]);
    for _ in 0..2 {
        let ran = github.run(std::slice::from_ref(&link))?;
        let said = lines(&ran)?;
        let labels: Vec<_> = said.iter().map(|line| &line["labels"]).collect();
        assert_eq!(labels, [&merged]);
        link["labels"] = merged.clone();
    }
    assert_eq!(github.asked()?, [format!("{PULLS}/7")]);
    Ok(())
}
