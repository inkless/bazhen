//! `bazhen docs`: the pages of `docs/` for whoever uses Bazhen, and the texts it gives its agents,
//! as this build has them. It asks no daemon.

use crate::Exit;
use crate::args::Parsed;
use crate::out::Out;
use crate::skills::QUESTION_PLAN;

pub(crate) const DOCS_USAGE: &str = "usage: bazhen docs [<name>]
docs lists what there is to read on Bazhen, of this program's own version: how to use it, every setting,
and the texts it gives agents. With a name it prints that one. It needs no running daemon.";

const NUMBER: &str = env!("CARGO_PKG_VERSION");

enum Text {
    Here(&'static str),
    /// Read on GitHub alone, with what the page is about.
    OnGitHub(&'static str),
}

use Text::{Here, OnGitHub};

struct Page {
    name: &'static str,
    /// What the list says beside the name; one with nothing to say shares its line with others.
    about: &'static str,
    text: Text,
}

const fn page(name: &'static str, about: &'static str, text: Text) -> Page {
    Page { name, about, text }
}

const GROUPS: [(&str, &[Page]); 5] = [
    (
        "Make it yours",
        &[
            page(
                "configuration",
                "every setting in config.toml, launchers, the environment agents get",
                Here(include_str!("../../../docs/configuration.md")),
            ),
            page(
                "service",
                "Bazhen starts with the computer, on Linux",
                OnGitHub("how Bazhen starts with the computer, on Linux"),
            ),
            page(
                "presets",
                "what agents are told, presets of your own, reminders",
                Here(include_str!("../../../docs/presets.md")),
            ),
            page(
                "skills",
                "texts of yours that agents read when a task calls for them",
                Here(include_str!("../../../docs/skills.md")),
            ),
            page(
                "keys",
                "keys, theme, font",
                Here(include_str!("../../../docs/keys.md")),
            ),
            page(
                "approver",
                "a model that answers permission requests for you",
                Here(include_str!("../../../docs/approver.md")),
            ),
            page(
                "plugins",
                "scripts of yours for alerts on your phone and labels on links, not finished yet",
                Here(include_str!("../../../docs/plugins.md")),
            ),
            page(
                "shell-integration",
                "a shell's last command, back after a restart",
                Here(include_str!("../../../docs/shell-integration.md")),
            ),
        ],
    ),
    (
        "Use it",
        &[
            page(
                "needs-you",
                "",
                Here(include_str!("../../../docs/needs-you.md")),
            ),
            page(
                "notebook",
                "",
                Here(include_str!("../../../docs/notebook.md")),
            ),
            page(
                "terminals",
                "",
                OnGitHub("copy and paste, pictures, sizes, and what ends an agent's terminal"),
            ),
            page(
                "harnesses",
                "",
                Here(include_str!("../../../docs/harnesses.md")),
            ),
            page(
                "desktop-app",
                "",
                Here(include_str!("../../../docs/desktop-app.md")),
            ),
            page(
                "opencode-elsewhere",
                "",
                Here(include_str!("../../../docs/opencode-elsewhere.md")),
            ),
        ],
    ),
    (
        "From other devices",
        &[
            page(
                "other-devices",
                "",
                Here(include_str!("../../../docs/other-devices.md")),
            ),
            page("remote", "", Here(include_str!("../../../docs/remote.md"))),
            page("caddy", "", Here(include_str!("../../../docs/caddy.md"))),
        ],
    ),
    (
        "From a shell",
        &[
            page("tasks", "", Here(include_str!("../../../docs/tasks.md"))),
            page(
                "messages",
                "",
                Here(include_str!("../../../docs/messages.md")),
            ),
            page(
                "command-line",
                "",
                Here(include_str!("../../../docs/command-line.md")),
            ),
        ],
    ),
    (
        "Your data",
        &[
            page("data", "", Here(include_str!("../../../docs/data.md"))),
            page(
                "upgrades",
                "",
                OnGitHub("updating Bazhen, backing it up and going back to an older one"),
            ),
            page(
                "who-is-calling",
                "",
                Here(include_str!("../../../docs/who-is-calling.md")),
            ),
        ],
    ),
];

/// What Bazhen tells agents, by the path that a file taking its place has in the config folder.
const TOLD: [(&str, &str); 10] = [
    (
        "presets/lead.md",
        include_str!("../../bazhen-work-config/config/presets/lead.md"),
    ),
    (
        "presets/worker.md",
        include_str!("../../bazhen-work-config/config/presets/worker.md"),
    ),
    (
        "presets/reviewer.md",
        include_str!("../../bazhen-work-config/config/presets/reviewer.md"),
    ),
    (
        "prompts/bazhen.md",
        include_str!("../../bazhen-work-config/config/prompts/bazhen.md"),
    ),
    (
        "prompts/preset.md",
        include_str!("../../bazhen-work-config/config/prompts/preset.md"),
    ),
    (
        "prompts/minimal.md",
        include_str!("../../bazhen-work-config/config/prompts/minimal.md"),
    ),
    (
        "prompts/agent-mail.md",
        include_str!("../../bazhen-work-config/config/prompts/agent-mail.md"),
    ),
    (
        "prompts/approver.md",
        include_str!("../../bazhen-agents/config/prompts/approver.md"),
    ),
    (
        "reminders/nearly-full.md",
        include_str!("../../bazhen-work-config/config/reminders/nearly-full.md"),
    ),
    (
        "reminders/shortened.md",
        include_str!("../../bazhen-work-config/config/reminders/shortened.md"),
    ),
];

/// Where `page` is on GitHub, as the version `number` has it. A build between releases has no tag.
fn address(number: &str, page: &str) -> String {
    let at = if number.ends_with("-dev") {
        "main".to_owned()
    } else {
        format!("v{number}")
    };
    format!("https://github.com/inkless/bazhen/blob/{at}/docs/{page}.md")
}

fn list() -> String {
    let mut lines = vec![format!(
        "The docs of Bazhen {NUMBER}. To read one: bazhen docs <name>"
    )];
    for (title, pages) in GROUPS {
        lines.push(format!("\n{title}"));
        let named = |page: &Page| match page.text {
            Here(_) => page.name.to_owned(),
            OnGitHub(_) => format!("{} (on GitHub)", page.name),
        };
        for page in pages.iter().filter(|page| !page.about.is_empty()) {
            lines.push(format!("  {:<19}  {}", named(page), page.about));
        }
        let rest: Vec<String> = pages
            .iter()
            .filter(|page| page.about.is_empty())
            .map(named)
            .collect();
        if !rest.is_empty() {
            lines.push(format!("  {}", rest.join("  ")));
        }
    }
    lines.push(
        "\nWhat Bazhen tells agents. A file of yours with the same name, in ~/.config/bazhen, takes its \
         place:"
            .to_owned(),
    );
    let folder = |name: &str| name.split('/').next().map(str::to_owned);
    for of_one in TOLD.chunk_by(|(a, _), (b, _)| folder(a) == folder(b)) {
        let names: Vec<&str> = of_one.iter().map(|(name, _)| *name).collect();
        lines.push(format!("  {}", names.join("  ")));
    }
    lines.push(
        "What you write in ~/.config/bazhen/AGENTS.md is told after them. How: bazhen docs presets"
            .to_owned(),
    );
    lines.join("\n")
}

/// Prints the list, or the page or text named.
pub(crate) fn run(p: &Parsed, out: &mut Out) -> Exit {
    let Some(wanted) = p.word(1) else {
        out.line(&list());
        return Exit::Done;
    };
    if let Some((_, text)) = TOLD.iter().find(|(name, _)| *name == wanted) {
        out.line(text.trim_end());
        return Exit::Done;
    }
    let name = wanted.strip_suffix(".md").unwrap_or(wanted);
    if name == "skills/question-plan" {
        out.line(QUESTION_PLAN.trim_end());
        return Exit::Done;
    }
    let found = GROUPS
        .iter()
        .flat_map(|(_, pages)| pages.iter())
        .find(|page| page.name == name);
    match found.map(|page| &page.text) {
        Some(Here(text)) => out.line(text.trim_end()),
        Some(OnGitHub(about)) => out.line(&format!(
            "{name}: {about}. This page isn't in the program. Read it at {}",
            address(NUMBER, name)
        )),
        None => {
            out.err(&format!(
                "there is no page {wanted}: bazhen docs lists those there are"
            ));
            return Exit::Usage;
        }
    }
    Exit::Done
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn sends_a_release_to_its_own_tag_and_a_build_between_releases_to_main() {
        assert_eq!(
            address("0.3.0-beta.2", "upgrades"),
            "https://github.com/inkless/bazhen/blob/v0.3.0-beta.2/docs/upgrades.md"
        );
        assert_eq!(
            address("0.1.0-dev", "upgrades"),
            "https://github.com/inkless/bazhen/blob/main/docs/upgrades.md"
        );
    }
}
