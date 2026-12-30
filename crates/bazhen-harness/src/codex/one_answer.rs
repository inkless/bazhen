//! One question put to `codex exec`, by rules given for it alone. Codex can't be given no tools at
//! all, so each switch it has is off, each MCP server it knows is switched off by its name, and a
//! run that did anything but answer has no answer. Of its user's setup the sign-in reaches the run,
//! and the `AGENTS.md` of their Codex home, which no switch leaves out. No session is saved.

use std::ffi::OsString;
use std::path::Path;

use serde_json::Value;

use crate::js::Js;
use crate::one_answer::{Listing, ended_well};
use crate::{HarnessId, Output};

/// The features that act, or bring in what the user set up.
const OFF: [&str; 13] = [
    "shell_tool",
    "hooks",
    "multi_agent",
    "apps",
    "plugins",
    "image_generation",
    "view_image",
    "browser_use",
    "computer_use",
    "goals",
    "memories",
    "code_mode_host",
    "sleep_tool",
];

/// An address nothing answers on.
const NOWHERE: &str = "http://127.0.0.1:9";

/// The variables that name a proxy, in each spelling a program may read.
const PROXIES: [&str; 6] = [
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
];

/// What names the MCP servers that [`argv`]'s run would start though it leaves the user's config out:
/// those of the machine's own configs. Its command is begun by `argv`, and its home is `empty`, so
/// that it names none of the user's. The listing asks each HTTP server whether it wants a sign-in,
/// so its proxy is [`NOWHERE`], the machine's own proxy is left out, and no server hears of it.
pub(crate) fn listing(mut argv: Vec<String>, empty: &Path) -> Listing {
    argv.extend(["mcp", "list", "--json"].map(str::to_owned));
    for feature in ["respect_system_proxy", "system_proxy_fallback"] {
        argv.extend(["--disable", feature].map(str::to_owned));
    }
    let mut env = vec![("CODEX_HOME", empty.into())];
    env.extend(PROXIES.map(|name| (name, NOWHERE.into())));
    env.extend(["NO_PROXY", "no_proxy"].map(|name| (name, OsString::new())));
    Listing { argv, env }
}

/// What asks `model`, by `rules`, the question on its stdin, its command begun by `argv`, with the
/// MCP servers `listed` names off.
pub(crate) fn argv(
    mut argv: Vec<String>,
    rules: &str,
    model: &str,
    listed: Option<&Output>,
) -> Result<Vec<String>, String> {
    let servers = servers_off(listed)?;
    argv.extend(
        [
            "exec",
            "--json",
            "--ephemeral",
            "--ignore-user-config",
            "--ignore-rules",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--model",
            model,
        ]
        .map(str::to_owned),
    );
    for feature in OFF {
        argv.extend(["--disable", feature].map(str::to_owned));
    }
    for set in [
        r#"approval_policy="never""#.to_owned(),
        r#"web_search="disabled""#.to_owned(),
        r#"model_reasoning_effort="low""#.to_owned(),
        "agents.enabled=false".to_owned(),
        "project_doc_max_bytes=0".to_owned(),
        "skills.include_instructions=false".to_owned(),
        // Its own sandbox and folder, which the model takes for those of the request.
        "include_permissions_instructions=false".to_owned(),
        "include_environment_context=false".to_owned(),
        format!("mcp_servers={{{servers}}}"),
        format!("developer_instructions={}", quoted(rules)),
    ] {
        argv.extend(["-c".to_owned(), set]);
    }
    argv.push("-".to_owned());
    Ok(argv)
}

/// The entries of a TOML table that switch off each server `listed` names. Each has a command or a
/// URL, never used, because a name Codex finds in no config it reads is refused without one.
fn servers_off(listed: Option<&Output>) -> Result<String, String> {
    let unread = || "Codex's list of its MCP servers can't be read".to_owned();
    let listed = listed.ok_or_else(unread)?;
    ended_well(HarnessId::Codex, listed)?;
    let Some(Js::Array(servers)) = Js::parse(listed.stdout.trim().as_bytes()) else {
        return Err(unread());
    };
    let mut off = Vec::new();
    for server in &servers {
        let name = word(Some(server), "name").ok_or_else(unread)?;
        let unused = match word(server.field("transport"), "type") {
            Some("stdio") => r#"command="false""#.to_owned(),
            Some("streamable_http") => format!("url={}", quoted(NOWHERE)),
            _ => return Err(format!("Codex's MCP server {name} can't be switched off")),
        };
        off.push(format!("{}={{{unused},enabled=false}}", quoted(name)));
    }
    Ok(off.join(","))
}

/// The text under `name` in `of`, where it is there and is a text.
fn word<'a>(of: Option<&'a Js>, name: &str) -> Option<&'a str> {
    of?.field(name)?.as_str()
}

/// `text` as a TOML string: JSON's escapes are TOML's too, but that JSON leaves a DEL as it is.
fn quoted(text: &str) -> String {
    Value::from(text).to_string().replace('\u{7f}', r"\u007F")
}

/// The answer a run that ended as `ran` gives.
pub(crate) fn read(ran: &Output) -> Result<String, String> {
    let unread = || "Codex's answer can't be read".to_owned();
    let failed = |error: Option<&Js>| {
        let why = word(error, "message").and_then(|why| why.lines().next());
        format!("Codex failed: {}", why.unwrap_or("it didn't say why"))
    };
    let (mut started, mut completed, mut answer) = (false, false, None);
    for line in ran.stdout.lines().filter(|line| !line.trim().is_empty()) {
        let event = Js::parse(line.as_bytes()).ok_or_else(unread)?;
        match word(Some(&event), "type") {
            Some("thread.started") => {}
            Some("turn.started") => started = true,
            Some("turn.completed") => completed = true,
            Some("turn.failed") => return Err(failed(event.field("error"))),
            Some("error") => return Err(failed(Some(&event))),
            Some("item.started" | "item.updated" | "item.completed") => {
                let item = event.field("item");
                match word(item, "type") {
                    Some("reasoning") => {}
                    Some("agent_message") => answer = word(item, "text").map(str::to_owned),
                    // A warning. Once the turn runs, one can stand for events that were dropped.
                    Some("error") if !started => {}
                    Some("error") => return Err(failed(item)),
                    Some(other) => {
                        return Err(format!("Codex did more than answer: {other}"));
                    }
                    None => return Err(unread()),
                }
            }
            _ => return Err(unread()),
        }
    }
    ended_well(HarnessId::Codex, ran)?;
    answer.filter(|_| completed).ok_or_else(unread)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Launcher, one_answer_argv, one_answer_listing};

    fn ended(code: Option<i32>, stdout: &str) -> Output {
        Output {
            code,
            stdout: stdout.to_owned(),
            stderr: "\nWarning: that flag is old\nError: no such model\nmore".to_owned(),
        }
    }

    fn asks(launcher: Option<&Launcher>, listed: &str) -> Result<Vec<String>, String> {
        let listed = ended(Some(0), listed);
        one_answer_argv(
            HarnessId::Codex,
            launcher,
            "Say \"yes\".\n\u{7f}",
            "gpt-6-luna",
            Some(&listed),
        )
    }

    #[test]
    fn lists_the_servers_and_asks_through_the_launcher_s_command_where_one_is_named() {
        let launcher = Launcher {
            name: "gateway".to_owned(),
            command: vec!["my-wrapper".to_owned(), "codex".to_owned()],
            connect: None,
            files: String::new(),
        };
        let listing = |launcher| {
            let listing = one_answer_listing(HarnessId::Codex, launcher, Path::new("/empty"));
            listing.unwrap().argv
        };
        let (plain, through) = (
            asks(None, "[]").unwrap(),
            asks(Some(&launcher), "[]").unwrap(),
        );
        assert_eq!(listing(None)[..4], ["codex", "mcp", "list", "--json"]);
        assert_eq!(
            listing(Some(&launcher))[..3],
            ["my-wrapper", "codex", "mcp"]
        );
        assert_eq!(plain[..2], ["codex", "exec"]);
        assert_eq!(through[..2], ["my-wrapper", "codex"]);
        assert_eq!(through[2..], plain[1..]);
        assert!(plain.windows(2).any(|two| two == ["--model", "gpt-6-luna"]));
        assert_eq!(
            plain[plain.len() - 2..],
            [r#"developer_instructions="Say \"yes\".\n\u007F""#, "-"]
        );
    }

    #[test]
    fn lists_the_servers_from_an_empty_home_with_no_way_to_reach_one() {
        let listing = listing(Vec::new(), Path::new("/empty"));
        let set = |name: &str| {
            let mut found = listing.env.iter().filter(|(is, _)| *is == name);
            found.next().and_then(|(_, value)| value.to_str())
        };
        assert_eq!(set("CODEX_HOME"), Some("/empty"));
        assert_eq!(PROXIES.map(set), [Some("http://127.0.0.1:9"); 6]);
        assert_eq!(["NO_PROXY", "no_proxy"].map(set), [Some(""); 2]);
        assert_eq!(
            listing.argv[3..],
            [
                "--disable",
                "respect_system_proxy",
                "--disable",
                "system_proxy_fallback"
            ]
        );
    }

    #[test]
    fn switches_off_each_mcp_server_by_its_name_or_asks_nothing() {
        let listed = r#"[
            {"name":"files","enabled":true,"transport":{"type":"stdio","command":"x"}},
            {"name":"a.b \"c\"","enabled":false,"transport":{"type":"streamable_http","url":"x"}}
        ]"#;
        let off = concat!(
            r#"mcp_servers={"files"={command="false",enabled=false},"#,
            r#""a.b \"c\""={url="http://127.0.0.1:9",enabled=false}}"#
        );
        assert!(asks(None, listed).unwrap().contains(&off.to_owned()));
        let unread = "Codex's list of its MCP servers can't be read";
        for (listed, why) in [
            ("", unread),
            (r#"[{"transport":{"type":"stdio"}}]"#, unread),
            (
                r#"[{"name":"new","transport":{"type":"pigeon"}}]"#,
                "Codex's MCP server new can't be switched off",
            ),
        ] {
            assert_eq!(asks(None, listed), Err(why.to_owned()), "{listed}");
        }
        let failed = argv(Vec::new(), "", "", Some(&ended(Some(1), "[]")));
        assert_eq!(
            failed,
            Err("Codex exited with 1: Error: no such model".to_owned())
        );
        assert_eq!(argv(Vec::new(), "", "", None), Err(unread.to_owned()));
    }

    const THREAD: &str = r#"{"type":"thread.started","thread_id":"t"}"#;
    const WARNING: &str =
        r#"{"type":"item.completed","item":{"id":"i","type":"error","message":"slow"}}"#;
    const TURN: &str = r#"{"type":"turn.started"}"#;
    const THOUGHT: &str =
        r#"{"type":"item.completed","item":{"id":"r","type":"reasoning","text":"Hm."}}"#;
    const ANSWER: &str = r#"{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"yes\nIt reads."}}"#;
    const DONE: &str = r#"{"type":"turn.completed","usage":{}}"#;

    #[test]
    fn reads_the_answer_of_a_run_that_only_answered() {
        let events = [THREAD, WARNING, TURN, THOUGHT, ANSWER, DONE].join("\n");
        let answer = Ok("yes\nIt reads.".to_owned());
        assert_eq!(read(&ended(Some(0), &events)), answer);
    }

    #[test]
    fn takes_no_answer_from_a_run_that_did_anything_else_or_failed() {
        let good = [THREAD, TURN, ANSWER, DONE];
        let with = |event: &str| [THREAD, TURN, event, ANSWER, DONE].join("\n");
        let tool = |event: &str, kind: &str| {
            with(&format!(
                r#"{{"type":"item.{event}","item":{{"id":"c","type":"{kind}"}}}}"#
            ))
        };
        let unread = "Codex's answer can't be read";
        for (code, events, why) in [
            (
                Some(0),
                tool("started", "mcp_tool_call"),
                "Codex did more than answer: mcp_tool_call",
            ),
            (
                Some(0),
                tool("completed", "tool_call"),
                "Codex did more than answer: tool_call",
            ),
            (Some(0), with(WARNING), "Codex failed: slow"),
            (
                Some(0),
                with(r#"{"type":"error","message":"gone\nmore"}"#),
                "Codex failed: gone",
            ),
            (
                Some(1),
                with(r#"{"type":"turn.failed","error":{"message":"not signed in"}}"#),
                "Codex failed: not signed in",
            ),
            (Some(0), with(r#"{"type":"turn.paused"}"#), unread),
            (Some(0), with("yes"), unread),
            (Some(0), good[..3].join("\n"), unread),
            (Some(0), [THREAD, TURN, DONE].join("\n"), unread),
            (
                Some(1),
                good.join("\n"),
                "Codex exited with 1: Error: no such model",
            ),
            (None, good.join("\n"), "a signal ended Codex"),
        ] {
            assert_eq!(read(&ended(code, &events)), Err(why.to_owned()), "{events}");
        }
    }
}
