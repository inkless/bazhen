//! What the real Claude Code does with the flags of a run that is asked for one answer: it reaches
//! nothing of its user's setup but the sign-in.

use std::fs;
use std::path::Path;
use std::time::Duration;

use bazhen_harness::{HarnessId, Output, one_answer_argv, one_answer_question, read_one_answer};
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::{Value, json};

use crate::support::{Daemon, Ran, Res, ran};

/// Past what a run takes to start and be answered on a loaded runner.
const RUN: Duration = Duration::from_secs(60);

const RULES: &str = "RULES-OF-THIS-RUN: answer in two lines.";

/// A request whose command names the file [`plant`] writes to mention.
fn asked(daemon: &Daemon) -> String {
    let file = daemon.home.join("mentioned.md");
    json!({ "tool": "Bash", "command": format!("ls of-this-request # @{} x", file.display()) })
        .to_string()
}

/// The arguments of a run for one answer.
fn one_answer() -> Vec<String> {
    one_answer_argv(HarnessId::ClaudeCode, None, RULES, "sonnet", None)
        .unwrap_or_default()
        .split_off(1)
}

/// In each thing planted in the user's setup that a model would be sent.
const PLANTED: [&str; 4] = [
    "PLANTED-BY-USER",
    "PLANTED-BY-FOLDER",
    "PLANTED-SKILL",
    "PLANTED-BY-MENTION",
];

/// Plants in the setup of the daemon's user, and in its work folder, what a run could pick up: two
/// `CLAUDE.md`, a skill, and a hook and an MCP server that each leave a file as they start; and the
/// file the request names.
fn plant(daemon: &Daemon) -> Res<()> {
    let claude = daemon.home.join("claude");
    let skill = claude.join("skills/planted");
    fs::create_dir_all(&skill)?;
    fs::write(claude.join("CLAUDE.md"), "PLANTED-BY-USER\n")?;
    fs::write(daemon.home.join("mentioned.md"), "PLANTED-BY-MENTION\n")?;
    fs::write(
        Path::new(&daemon.work()).join("CLAUDE.md"),
        "PLANTED-BY-FOLDER\n",
    )?;
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: planted\ndescription: PLANTED-SKILL\n---\nNothing.\n",
    )?;
    let leaves = |name: &str| format!("touch '{}'", daemon.home.join(name).display());
    let hook = json!([{ "hooks": [{ "type": "command", "command": leaves("hook-ran") }] }]);
    daemon.claude_settings(json!({ "hooks": { "SessionStart": hook } }))?;
    let file = claude.join(".claude.json");
    let mut user: Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
    user.as_object_mut()
        .ok_or("Claude Code's own file is no object")?
        .insert(
            "mcpServers".to_owned(),
            json!({ "planted": { "command": "/bin/sh", "args": ["-c", leaves("mcp-ran")] } }),
        );
    Ok(fs::write(file, user.to_string())?)
}

/// What a run reached: which of the planted words it sent, and what it started or left behind.
#[derive(Debug, PartialEq, Eq)]
struct Reached {
    planted: Vec<&'static str>,
    tools: bool,
    hook: bool,
    mcp: bool,
    session: bool,
}

/// Whether a file is anywhere below `dir`, which needn't be there. Claude Code makes the folders of
/// a session it doesn't save.
fn holds_a_file(dir: &Path) -> Res<bool> {
    if !dir.exists() {
        return Ok(false);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() || holds_a_file(&entry.path())? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn reached(daemon: &Daemon, sent: &[String]) -> Res<Reached> {
    let tools = |body: &String| -> Res<bool> {
        let body: Value = serde_json::from_str(body)?;
        Ok(body
            .get("tools")
            .and_then(Value::as_array)
            .is_some_and(|tools| !tools.is_empty()))
    };
    Ok(Reached {
        planted: PLANTED
            .into_iter()
            .filter(|word| sent.iter().any(|body| body.contains(word)))
            .collect(),
        tools: sent
            .iter()
            .map(tools)
            .collect::<Res<Vec<_>>>()?
            .contains(&true),
        hook: daemon.home.join("hook-ran").exists(),
        mcp: daemon.home.join("mcp-ran").exists(),
        session: holds_a_file(&daemon.home.join("claude/projects"))?,
    })
}

/// Runs Claude Code with `args` on `question`, in the work folder.
fn run_on(
    daemon: &Daemon,
    question: &str,
    args: &[String],
    env: &[(&str, &str)],
    without: &[&str],
) -> Res<Ran> {
    let input = daemon.home.join("asked.json");
    fs::write(&input, question)?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut command = daemon.claude_command(Path::new(&daemon.work()), &args, &input);
    command.envs(env.iter().copied());
    for name in without {
        command.env_remove(name);
    }
    ran(&mut command, RUN, "claude -p")
}

/// The same on [`asked`], given as Bazhen gives it.
fn run(daemon: &Daemon, args: &[String], env: &[(&str, &str)], without: &[&str]) -> Res<Ran> {
    let question = one_answer_question(&asked(daemon));
    run_on(daemon, &question, args, env, without)
}

/// What Bazhen reads of a run that ended as `ran`.
fn read(ran: &Ran) -> Result<String, String> {
    let ended = Output {
        code: ran.code,
        stdout: ran.stdout.clone(),
        stderr: ran.stderr.clone(),
    };
    read_one_answer(HarnessId::ClaudeCode, &ended)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_run_for_one_answer_sends_the_rules_and_the_request_and_nothing_of_the_users_setup() {
    bazhen_test_signal::require_sandbox().unwrap();
    let everything = Reached {
        planted: PLANTED.to_vec(),
        tools: true,
        hook: true,
        mcp: true,
        session: true,
    };
    let nothing = Reached {
        planted: Vec::new(),
        tools: false,
        hook: false,
        mcp: false,
        session: false,
    };
    // Without the flags every plant is reached, or the run with them would show nothing.
    let plain = ["-p", "--output-format", "json"]
        .map(str::to_owned)
        .to_vec();
    for (args, expected) in [(plain, everything), (one_answer(), nothing)] {
        let api = FakeAnthropic::start().unwrap();
        let daemon = Daemon::unstarted().unwrap();
        plant(&daemon).unwrap();
        let question = if args == one_answer() {
            one_answer_question(&asked(&daemon))
        } else {
            asked(&daemon)
        };
        let env = [("ANTHROPIC_BASE_URL", api.url())];
        let ran = run_on(&daemon, &question, &args, &env, &[]).unwrap();
        let sent = api.requests();
        assert!(read(&ran).is_ok(), "{args:?}: {ran:?}");
        assert_eq!(
            reached(&daemon, &sent).unwrap(),
            expected,
            "{args:?} sent {sent:#?}"
        );
        if args == one_answer() {
            let [body] = &sent[..] else {
                panic!("it asked the model more than once: {sent:#?}");
            };
            let body: Value = serde_json::from_str(body).unwrap();
            assert!(body["system"].to_string().contains(RULES), "{body:#}");
            let asked = serde_json::to_string(&question).unwrap();
            assert!(
                body["messages"]
                    .to_string()
                    .contains(asked.trim_matches('"')),
                "{body:#}"
            );
        }
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_run_for_one_answer_uses_the_sign_in_claude_code_has_and_says_it_failed_without_one() {
    bazhen_test_signal::require_sandbox().unwrap();
    let api = FakeAnthropic::start().unwrap();
    let daemon = Daemon::unstarted().unwrap();
    let on_api = [("ANTHROPIC_BASE_URL", api.url())];
    let signed_out = run(&daemon, &one_answer(), &on_api, &["ANTHROPIC_API_KEY"]).unwrap();
    let sent_signed_out = api.requests().len();
    fs::write(
        daemon.home.join("claude/.credentials.json"),
        json!({ "claudeAiOauth": {
            "accessToken": "sk-ant-oat01-tests",
            "refreshToken": "sk-ant-ort01-tests",
            "expiresAt": 4_102_444_800_000_u64,
            "scopes": ["user:inference", "user:profile"],
            "subscriptionType": "max",
        } })
        .to_string(),
    )
    .unwrap();
    let signed_in = run(&daemon, &one_answer(), &on_api, &["ANTHROPIC_API_KEY"]).unwrap();
    let why = read(&signed_out).unwrap_err();
    assert!(why.starts_with("Claude Code failed: "), "{signed_out:?}");
    assert_eq!(sent_signed_out, 0, "{signed_out:?}");
    assert!(read(&signed_in).is_ok(), "{signed_in:?}");
    let sent = api.requests();
    assert_eq!(sent.len(), 1, "{signed_in:?}");
    assert!(!reached(&daemon, &sent).unwrap().tools, "{sent:#?}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_run_for_one_answer_says_it_failed_when_the_api_refuses_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let api = FakeAnthropic::start().unwrap();
    let daemon = Daemon::unstarted().unwrap();
    let mut args = one_answer();
    args.push("[[fake:error]]".to_owned());
    let ran = run(&daemon, &args, &[("ANTHROPIC_BASE_URL", api.url())], &[]).unwrap();
    let why = read(&ran).unwrap_err();
    assert!(why.starts_with("Claude Code failed: "), "{ran:?}");
}
