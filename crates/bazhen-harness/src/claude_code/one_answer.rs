//! One question put to Claude Code with no terminal, by rules given for it alone. Nothing of its
//! user's setup but the sign-in reaches the run: no hook, `CLAUDE.md`, skill, plugin or MCP server
//! is read, no tool is offered, and no session is saved.

use crate::js::Js;
use crate::{Launcher, Output};

/// The command that asks `model`, by `rules`, the question on its stdin: through `launcher`, or
/// else the `claude` on the `PATH`.
#[must_use]
pub fn one_answer_argv(launcher: Option<&Launcher>, rules: &str, model: &str) -> Vec<String> {
    let mut argv = launcher.map_or_else(|| vec!["claude".to_owned()], |own| own.command.clone());
    argv.extend(
        [
            "-p",
            "--output-format",
            "json",
            "--safe-mode",
            "--tools",
            "",
            "--disallowedTools",
            "mcp__*",
            "--no-session-persistence",
            "--model",
            model,
            "--system-prompt",
            rules,
        ]
        .map(str::to_owned),
    );
    argv
}

/// `question`, a JSON text, as the run is given it on its stdin: the same, but that no `@` in it
/// names a file, whose text Claude Code would put beside the question.
#[must_use]
pub fn one_answer_question(question: &str) -> String {
    question.replace('@', r"\u0040")
}

/// The answer a run that ended as `ran` gives.
///
/// # Errors
///
/// How the run failed: a run that failed can print a result too, and call it a success.
pub fn read_one_answer(ran: &Output) -> Result<String, String> {
    let said = Js::parse(ran.stdout.trim().as_bytes());
    let field = |name| said.as_ref().and_then(|said| said.field(name));
    let result = field("result").and_then(Js::as_str);
    if matches!(field("is_error"), Some(Js::Bool(true))) {
        let why = result.and_then(|text| text.trim().lines().next());
        return Err(why.map_or_else(
            || "Claude Code failed, and didn't say why".to_owned(),
            |why| format!("Claude Code failed: {why}"),
        ));
    }
    match ran.code {
        Some(0) => {}
        Some(code) => {
            let why = ran
                .stderr
                .trim()
                .lines()
                .next()
                .unwrap_or("it said nothing");
            return Err(format!("Claude Code exited with {code}: {why}"));
        }
        None => return Err("a signal ended Claude Code".to_owned()),
    }
    match (field("is_error"), result) {
        (Some(Js::Bool(false)), Some(text)) => Ok(text.to_owned()),
        _ => Err("Claude Code's answer can't be read".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ended(code: Option<i32>, stdout: &str) -> Output {
        Output {
            code,
            stdout: stdout.to_owned(),
            stderr: "\nerror: unknown option\nmore".to_owned(),
        }
    }

    #[test]
    fn names_no_file_to_claude_code_and_asks_the_same() {
        let asked = r#"{"command":"cat a # @/etc/hosts","path":"/x/@y"}"#;
        let given = one_answer_question(asked);
        assert!(!given.contains('@'), "{given}");
        let read = |text: &str| Js::parse(text.as_bytes()).unwrap().stringify();
        assert_eq!(read(&given), read(asked));
    }

    #[test]
    fn asks_through_the_launcher_s_command_where_one_is_named() {
        let launcher = Launcher {
            command: vec!["my-wrapper".to_owned(), "claude".to_owned()],
            files: String::new(),
        };
        let plain = one_answer_argv(None, "Rules.", "sonnet");
        let through = one_answer_argv(Some(&launcher), "Rules.", "sonnet");
        assert_eq!(plain[..2], ["claude", "-p"]);
        assert_eq!(through[..2], ["my-wrapper", "claude"]);
        assert_eq!(through[2..], plain[1..]);
        assert_eq!(
            plain[plain.len() - 4..],
            ["--model", "sonnet", "--system-prompt", "Rules."]
        );
    }

    #[test]
    fn reads_the_answer_of_a_run_that_ended_well() {
        let good = r#"{"is_error":false,"result":"yes\nIt reads."}"#;
        let read = read_one_answer(&ended(Some(0), good));
        assert_eq!(read, Ok("yes\nIt reads.".to_owned()));
    }

    #[test]
    fn takes_no_answer_from_a_run_that_failed_in_any_way() {
        let good = r#"{"is_error":false,"result":"yes\nIt reads."}"#;
        let refused =
            r#"{"subtype":"success","is_error":true,"result":"Not logged in\nyes\nIt reads."}"#;
        for (code, stdout, why) in [
            (Some(0), refused, "Claude Code failed: Not logged in"),
            (Some(1), refused, "Claude Code failed: Not logged in"),
            (
                Some(0),
                r#"{"is_error":true}"#,
                "Claude Code failed, and didn't say why",
            ),
            (
                Some(1),
                good,
                "Claude Code exited with 1: error: unknown option",
            ),
            (
                Some(1),
                "",
                "Claude Code exited with 1: error: unknown option",
            ),
            (None, good, "a signal ended Claude Code"),
            (
                Some(0),
                "yes\nIt reads.",
                "Claude Code's answer can't be read",
            ),
            (
                Some(0),
                good.trim_end_matches('}'),
                "Claude Code's answer can't be read",
            ),
            (
                Some(0),
                r#"{"result":"yes\nIt reads."}"#,
                "Claude Code's answer can't be read",
            ),
            (
                Some(0),
                r#"{"is_error":false}"#,
                "Claude Code's answer can't be read",
            ),
        ] {
            assert_eq!(
                read_one_answer(&ended(code, stdout)),
                Err(why.to_owned()),
                "{code:?} {stdout}"
            );
        }
    }
}
