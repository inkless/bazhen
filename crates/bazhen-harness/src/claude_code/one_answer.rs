//! One question put to Claude Code with no terminal, by rules given for it alone. Nothing of its
//! user's setup but the sign-in reaches the run: no hook, `CLAUDE.md`, skill, plugin or MCP server
//! is read, no tool is offered, and no session is saved.

use crate::js::Js;
use crate::one_answer::ended_well;
use crate::{HarnessId, Output};

/// What asks `model`, by `rules`, the question on its stdin, its command begun by `argv`.
pub(crate) fn argv(mut argv: Vec<String>, rules: &str, model: &str) -> Vec<String> {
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

/// The answer a run that ended as `ran` gives.
///
/// # Errors
///
/// How the run failed: a run that failed can print a result too, and call it a success.
pub(crate) fn read(ran: &Output) -> Result<String, String> {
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
    ended_well(HarnessId::ClaudeCode, ran)?;
    match (field("is_error"), result) {
        (Some(Js::Bool(false)), Some(text)) => Ok(text.to_owned()),
        _ => Err("Claude Code's answer can't be read".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Launcher, one_answer_argv};

    fn ended(code: Option<i32>, stdout: &str) -> Output {
        Output {
            code,
            stdout: stdout.to_owned(),
            stderr: "\nerror: unknown option\nmore".to_owned(),
        }
    }

    #[test]
    fn asks_through_the_launcher_s_command_where_one_is_named() {
        let launcher = Launcher {
            name: "gateway".to_owned(),
            command: vec!["my-wrapper".to_owned(), "claude".to_owned()],
            connect: None,
            files: String::new(),
        };
        let asks = |launcher| {
            let harness = HarnessId::ClaudeCode;
            one_answer_argv(harness, launcher, "Rules.", "sonnet", None).unwrap()
        };
        let plain = asks(None);
        let through = asks(Some(&launcher));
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
        let read = read(&ended(Some(0), good));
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
                read(&ended(code, stdout)),
                Err(why.to_owned()),
                "{code:?} {stdout}"
            );
        }
    }
}
