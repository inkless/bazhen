//! `bazhen skills`: the person's skills as the daemon reads them, and one to begin from, written into
//! the folder they are in. The example is the one `docs/` shows.

use bazhen_protocol::skills::{SkillResponse, SkillsResponse};

use crate::Exit;
use crate::args::Parsed;
use crate::out::Out;
use crate::plugins::{Example, example_of};

pub(crate) const SKILLS_USAGE: &str = "usage:
  bazhen skills [list]
  bazhen skills <name>
  bazhen skills example <name> [--home <dir>]
A skill is a text of yours that an agent reads when a task calls for it, given to each as a skill of its
own program. Each is a folder with a SKILL.md in it, as ~/.config/bazhen/skills/release-note/SKILL.md, or
in $BAZHEN_HOME/config with BAZHEN_HOME set. skills lists them with what each is for, and what is wrong
with one that can't be used. With a name it prints that one, and the folder it is in. example writes one
to begin from into your skills, never over one that is there, and needs no running daemon: question-plan,
which has an agent question you about a plan.
An agent runs example only when the person asks for it, as every agent gets the skill from then on.
bazhen docs skills says how to write one.";

const EXAMPLES: [Example; 1] = [Example {
    name: "question-plan",
    files: &[("SKILL.md", QUESTION_PLAN, 0o644)],
    next: "Every agent gets it as it next starts, but a Minimal one: change it as you like, or remove its \
           folder to have it no more.\n\
           A Codex conversation from before your first skill doesn't get it: start a new agent.",
}];

pub(crate) const QUESTION_PLAN: &str =
    include_str!("../../../docs/examples/skills/question-plan/SKILL.md");

/// Writes the skill named into the home the command is for.
pub(crate) fn example(p: &Parsed, out: &mut Out) -> Exit {
    example_of("skills", &EXAMPLES, SKILLS_USAGE, p, out)
}

/// Each skill with what it is for, then each that can't be used and why, then each harness that
/// takes none; and, where there is a skill, what to know of Codex.
pub(crate) fn listed(r: &SkillsResponse) -> String {
    let mut lines: Vec<String> = r
        .skills
        .iter()
        .map(|skill| format!("{}  {}", skill.name, skill.description))
        .collect();
    if lines.is_empty() {
        lines.push(format!(
            "There are no skills in {}. bazhen docs skills says how to write one.",
            r.folder
        ));
    }
    lines.extend(
        r.problems
            .iter()
            .map(|p| format!("skipped {}: {}", p.file, p.problem)),
    );
    lines.extend(r.refused.iter().map(|refused| {
        let through = refused.launcher.as_ref();
        let through = through.map_or_else(String::new, |name| format!(" through {name}"));
        let harness = refused.harness.as_str();
        format!("not given to {harness}{through}: {}", refused.why)
    }));
    if !r.skills.is_empty() {
        lines.push(
            "Codex shows its model a skill's name alone, so the name says what it is for. A Codex \
             conversation from before your first skill gets none: start a new agent."
                .to_owned(),
        );
    }
    lines.join("\n")
}

/// One skill: where it is, as its text may name files beside it, then that text.
pub(crate) fn shown(skill: &SkillResponse) -> String {
    format!("in {}\n\n{}", skill.folder, skill.text.trim_end())
}
