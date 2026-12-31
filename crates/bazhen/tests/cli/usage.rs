//! The command line itself: the usage the CLI prints for no verb or one it doesn't know, and each
//! command it refuses before it looks for a daemon, exiting 2.

use bazhen::bazhen_protocol::agents;
use serde_json::json;

use crate::support::fixtures::{AGENT, OTHER, TASK, snapshot};
use crate::support::{Res, Scene};

const DEV: &str = "dev_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";

#[test]
fn prints_every_verbs_usage_for_no_verb_one_it_doesnt_know_or_one_with_no_namespace() -> Res<()> {
    let s = Scene::new()?;
    let usage = s.bazhen(&[])?;
    assert_eq!((usage.code, usage.stdout.as_str()), (2, ""));
    let lines: Vec<&str> = usage.stderr.lines().collect();
    for line in [
        "usage: bazhen <start|stop|restart|status|doctor|env refresh> [--home <dir>] [--port <port>]",
        "usage: bazhen config <check | apply> [--home <dir>]",
        "usage: bazhen devices [list | pair | revoke <id>]",
        "  bazhen terminals attach <agent|shell|terminal> [--direct] [--detach-keys <keys>] [--home <dir>]",
        "  bazhen terminals screen <agent|shell|terminal> [--history <n>] [--json] [--home <dir>]",
        "  bazhen agents [list] [--on <computer>] [--json]",
        "  bazhen agents send <agent> [--on <computer>] (<text> | --file <path>) [--wait | --reply] [--timeout <seconds>] [--json]",
        "  bazhen agents launch claude-code|codex|opencode|<launcher> [--dir <dir>] [--name <name>] [--project <project>] [--as <preset>] [--compact-window <tokens>] [--model <model>] [--effort <effort>] [--permission-mode <mode>] [--session <id>] [--json]",
        "  bazhen agents sessions claude-code|codex [--dir <dir>] [--json]",
        "  bazhen agents connect <launcher> [--json]",
        "  bazhen agents signal <agent> INT|TERM|HUP|KILL [--json]",
        "  bazhen agents wait <agent> <state>|ended|ready|idle [--timeout <seconds>] [--json]",
        "  bazhen tasks create --title <title> (--brief <text> | --brief-file <path>) [--project <project>] [--parent <task>] [--launch claude-code|codex|opencode|<launcher> [--model <model>] [--effort <effort>] [--dir <dir>] [--as <preset>] [--worktree | --no-worktree | --in <task> | --from <task>]]",
        "  bazhen tasks start <task> --launch claude-code|codex|opencode|<launcher> [--model <model>] [--effort <effort>] [--dir <dir>] [--as <preset>] [--worktree | --no-worktree | --in <task> | --from <task>]",
        "  bazhen tasks wait <task> done [--timeout <seconds>] [--json]",
        "  bazhen inbox escalate <question> [--option <answer>]...",
        "  bazhen inbox escalate <question> --page <file>",
        "  bazhen inbox withdraw <question's id>",
        "  bazhen inbox list --json",
        "  bazhen shells open [<agent> | --dir <dir>] [--json]",
        "  bazhen shells wait <shell> <state>|ended [--timeout <seconds>] [--json]",
        "  bazhen projects add <name> <folder> [--no-worktrees] [--json]",
        "  bazhen projects worktrees <project> on|off [--json]",
        "  bazhen worktrees remove <task> [--force] [--json]",
        "  bazhen spending [--days 1|7|30] [--project <project>] [--json]",
        "  bazhen events follow [--after <event>] [--json]",
    ] {
        assert!(lines.contains(&line), "no {line:?} in\n{}", usage.stderr);
    }
    // Each command that has a namespace, given without one, as before namespaces were.
    let bare: &[&[&str]] = &[
        &["frobnicate"],
        &["send", OTHER, "hi"],
        &["send", "--task", TASK, "hi"],
        &["task", "list"],
        &["whoami"],
        &["rename", OTHER, "reviewer"],
        &["delegate", OTHER, "--title", "t", "--brief", "b"],
        &["escalate", "Pin it?"],
        &["launch", "codex"],
        &["close", OTHER],
        &["respawn", OTHER],
        &["relaunch", OTHER],
        &["signal", OTHER, "INT"],
        &["wait", OTHER, "running"],
        &["attach", OTHER],
        &["pair"],
    ];
    for argv in bare {
        assert_eq!(
            s.bazhen_with(argv, &[("BAZHEN_AGENT_ID", AGENT)])?,
            usage,
            "{argv:?}"
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

/// What this build of the CLI says it is, before the commit it may add.
const NUMBER: &str = concat!("bazhen ", env!("CARGO_PKG_VERSION"));

#[test]
fn says_its_version_asking_no_daemon_and_takes_no_other_word_with_it() -> Res<()> {
    let s = Scene::new()?;
    let said = s.bazhen(&["--version"])?;
    let line = said.stdout.trim_end();
    let commit = line.strip_prefix(NUMBER).ok_or(line.to_owned())?;
    assert_eq!((said.code, said.stderr.as_str()), (0, ""));
    assert!(commit.is_empty() || commit.starts_with('+'), "{line}");
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    assert_eq!(s.bazhen(&["status", "--version"])?.code, 2);
    Ok(())
}

/// An agent reads the part it needs, not all of it, and no command runs for it.
#[test]
fn prints_with_help_the_part_of_the_usage_the_command_is_in_and_runs_nothing() -> Res<()> {
    let s = Scene::new()?;
    let parts: &[(&[&str], &str, &str)] = &[
        (
            &["agents", "--help"],
            "  bazhen agents send ",
            "bazhen tasks note",
        ),
        (
            &["agents", "close", OTHER, "--help"],
            "  bazhen agents send ",
            "bazhen tasks note",
        ),
        (
            &["tasks", "show", "--help"],
            "  bazhen tasks note ",
            "bazhen inbox",
        ),
        (
            &["inbox", "escalate", "--help"],
            "  bazhen inbox withdraw ",
            "bazhen tasks",
        ),
        (
            &["stop", "--help"],
            "usage: bazhen <start|stop|",
            "bazhen agents",
        ),
    ];
    for (argv, has, lacks) in parts {
        let ran = s.bazhen(argv)?;
        assert_eq!((ran.code, ran.stderr.as_str()), (0, ""), "{argv:?}");
        assert!(ran.stdout.contains(has), "{argv:?}: {}", ran.stdout);
        assert!(!ran.stdout.contains(lacks), "{argv:?}: {}", ran.stdout);
    }
    let all = s.bazhen(&[])?.stderr;
    assert_eq!(s.bazhen(&["--help"])?.stdout, all);
    let unknown = s.bazhen(&["frobnicate", "--help"])?;
    assert_eq!((unknown.code, unknown.stderr), (2, all));
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

/// Each refusal by the first lines it prints: a namespace's own usage alone for a verb it
/// doesn't have, or none; and a word after a verb that takes none.
#[test]
fn refuses_a_verb_a_namespace_hasnt_and_a_word_after_a_verb_that_takes_none_sending_nothing()
-> Res<()> {
    let s = Scene::new()?;
    let revoke_more = format!("devices revoke {DEV} takes no x");
    let whoami_more = format!("agents whoami takes no {OTHER}");
    let refused: &[(&[&str], &[&str])] = &[
        (
            &["tasks", "frobnicate"],
            &[
                "tasks has no verb frobnicate",
                "usage:",
                "  bazhen tasks [list] [--all] [--json]",
            ],
        ),
        (
            &["agents", "frobnicate"],
            &[
                "agents has no verb frobnicate",
                "usage:",
                "  bazhen agents [list] [--on <computer>] [--json]",
            ],
        ),
        (
            &["inbox"],
            &[
                "inbox needs a verb",
                "usage:",
                "  bazhen inbox escalate <question> [--option <answer>]...",
            ],
        ),
        (
            &["events", "frobnicate"],
            &[
                "events has no verb frobnicate",
                "usage:",
                "  bazhen events follow [--after <event>] [--json]",
            ],
        ),
        (
            &["terminals"],
            &[
                "terminals needs a verb",
                "usage:",
                "  bazhen terminals attach <agent|shell|terminal> [--direct] [--detach-keys <keys>] [--home <dir>]",
            ],
        ),
        (
            &["events", "--follow"],
            &["unexpected argument '--follow' found"],
        ),
        (&["stop", "agents"], &["stop takes no agents"]),
        (&["start", "now"], &["start takes no now"]),
        (&["status", "x"], &["status takes no x"]),
        (&["doctor", "x"], &["doctor takes no x"]),
        (&["env", "refresh", "x"], &["env refresh takes no x"]),
        (&["config", "check", "x"], &["config check takes no x"]),
        (&["tasks", "links"], &["tasks links needs check", "usage:"]),
        (
            &["tasks", "links", "check", "x"],
            &["tasks links check takes no x"],
        ),
        (&["config", "apply", "x"], &["config apply takes no x"]),
        (
            &["config"],
            &[
                "config needs a verb",
                "usage: bazhen config <check | apply> [--home <dir>]",
            ],
        ),
        (&["devices", "pair", "x"], &["devices pair takes no x"]),
        (&["devices", "list", "x"], &["devices list takes no x"]),
        (&["devices", "revoke", DEV, "x"], &[revoke_more.as_str()]),
        (&["agents", "list", "all"], &["agents list takes no all"]),
        (&["presets", "list", "all"], &["presets list takes no all"]),
        (&["tasks", "list", "all"], &["tasks list takes no all"]),
        (&["agents", "whoami", OTHER], &[whoami_more.as_str()]),
        (
            &["docs", "presets", "x"],
            &["docs presets takes no x", "usage: bazhen docs [<name>]"],
        ),
    ];
    for (argv, first) in refused {
        let ran = s.bazhen(argv)?;
        let said: Vec<&str> = ran.stderr.lines().take(first.len()).collect();
        assert_eq!(
            (ran.code, ran.stdout.as_str(), &said[..]),
            (2, "", *first),
            "{argv:?}"
        );
        // A namespace's usage is its own alone.
        if first.len() > 1 {
            assert!(
                !ran.stderr.contains("bazhen shells"),
                "{argv:?}: {}",
                ran.stderr
            );
        }
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

#[test]
fn lists_with_the_namespace_alone_as_with_its_verb_list() -> Res<()> {
    let s = Scene::new()?;
    s.daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})))?;
    let pairs: &[(&[&str], &[&str])] = &[
        (&["tasks", "--all"], &["tasks", "list", "--all"]),
        (&["agents"], &["agents", "list"]),
        (&["shells"], &["shells", "list"]),
    ];
    for (bare, listed) in pairs {
        let ran = s.bazhen(bare)?;
        assert_eq!(ran.code, 0, "{bare:?}: {}", ran.stderr);
        assert_eq!(ran, s.bazhen(listed)?, "{bare:?}");
    }
    Ok(())
}

/// Whoever has no source finds from the command where each file is, and what says more.
#[test]
fn says_in_the_help_of_config_and_presets_where_the_files_are_and_which_page_says_more() -> Res<()>
{
    let s = Scene::new()?;
    let config = s.bazhen(&["config", "--help"])?.stdout;
    let presets = s.bazhen(&["presets", "--help"])?.stdout;
    for (text, says) in [
        (&config, "~/.config/bazhen/config.toml"),
        (&config, "$BAZHEN_HOME/config/config.toml"),
        (&config, "bazhen docs configuration"),
        (&presets, "~/.config/bazhen/presets/"),
        (&presets, "~/.config/bazhen/prompts/"),
        (&presets, "bazhen docs presets"),
    ] {
        assert!(text.contains(says), "no {says:?} in\n{text}");
    }
    Ok(())
}

#[test]
fn names_the_list_for_a_page_there_is_none_of_and_takes_a_page_by_its_files_name() -> Res<()> {
    let s = Scene::new()?;
    let unknown = s.bazhen(&["docs", "preset"])?;
    assert_eq!(
        (
            unknown.code,
            unknown.stdout.as_str(),
            unknown.stderr.as_str()
        ),
        (
            2,
            "",
            "there is no page preset: bazhen docs lists those there are\n"
        )
    );
    let page = s.bazhen(&["docs", "presets"])?;
    assert_eq!(page.code, 0);
    assert_eq!(s.bazhen(&["docs", "presets.md"])?, page);
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
