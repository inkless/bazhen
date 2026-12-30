//! `bazhen doctor`: what the daemon runs with, said line by line, with a warning under each line
//! that needs one, and an exit that fails only when a runtime can't be read or no daemon answers.

use bazhen::bazhen_protocol::daemon;
use serde_json::{Value, json};

use crate::support::fixtures::{doctor, health, short_id};
use crate::support::{Ran, Res, Scene};

const NEW: &str = "3f9a0c1d2e4b5a67";
const OLD: &str = "81ce22d09b7f4410";
const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;

/// `bazhen doctor` against a daemon whose doctor is the fixture with `over`.
fn doctored(s: &Scene, over: Value) -> Res<Ran> {
    s.daemon
        .answer::<daemon::HealthResponse>("GET /v1/health", health(json!({})))?;
    s.daemon
        .answer::<daemon::DoctorResponse>("GET /v1/daemon/doctor", doctor(over))?;
    s.bazhen(&["doctor"])
}

/// `run` appears in `out` as lines one after another.
fn says(out: &str, run: &[&str]) -> Res<()> {
    let lines: Vec<&str> = out.lines().collect();
    if lines.windows(run.len()).any(|w| w == run) {
        return Ok(());
    }
    Err(format!("doctor didn't say\n{}\nin\n{out}", run.join("\n")).into())
}

/// The lines between `agents.shell` and `environment`, where web, terminals, holders and
/// containment are said, are `lines` and no more.
fn section_is(out: &str, lines: &[&str]) -> Res<()> {
    let section: Vec<&str> = out
        .lines()
        .skip_while(|l| !l.starts_with("agents.shell:"))
        .skip(1)
        .take_while(|l| !l.starts_with("environment:"))
        .collect();
    if section == lines {
        return Ok(());
    }
    Err(format!(
        "doctor said\n{}\nnot\n{}\nin\n{out}",
        section.join("\n"),
        lines.join("\n")
    )
    .into())
}

/// The line after `line` in `out`, if any.
fn after<'a>(out: &'a str, line: &str) -> Option<&'a str> {
    out.lines().skip_while(|l| *l != line).nth(1)
}

fn holder_on(build: Option<&str>, protocol: &[&str]) -> Value {
    json!({ "terminalId": "t", "build": build, "protocol": protocol })
}

/// A store the daemon can't open is said first, with how to open it again, and doctor fails
/// though every runtime answers.
#[test]
fn says_first_a_store_the_daemon_cant_open_and_fails() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<daemon::HealthResponse>(
        "GET /v1/health",
        health(json!({ "store": { "unreadable": "unable to open database file: /h/bazhen.db" } })),
    )?;
    s.daemon
        .answer::<daemon::DoctorResponse>("GET /v1/daemon/doctor", doctor(json!({})))?;
    let ran = s.bazhen(&["doctor"])?;
    let build = format!("bazhen 0.1.0 (protocol {})", short_id());
    assert_eq!(
        (
            ran.code,
            ran.stdout.lines().take(2).collect::<Vec<_>>(),
            ran.stderr.as_str()
        ),
        (
            1,
            vec![
                "store: can't be read (unable to open database file: /h/bazhen.db); restart the \
                 daemon with `bazhen restart`",
                build.as_str(),
            ],
            ""
        ),
        "{}",
        ran.stdout
    );
    Ok(())
}

/// What doctor says here of notifications the daemon has on: a Mac's daemon shows none.
fn notifications() -> &'static str {
    match std::env::consts::OS {
        "macos" => "the desktop app shows them",
        _ => "on",
    }
}

#[test]
fn shows_what_the_daemon_runs_with_and_passes_when_every_runtime_answers() -> Res<()> {
    let (ours, notifications) = (short_id(), notifications());
    let s = Scene::new()?;
    let ran = doctored(
        &s,
        json!({
            "agents": { "shell": "login", "loginShell": "/bin/zsh" },
            "codex": { "daemon": null, "cli": "0.166.0" },
            "notifications": { "desktop": true },
        }),
    )?;
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(
        ran.stdout,
        format!(
            "bazhen 0.1.0 (protocol {ours})\n\
             holder: healthy holder/1.2\n\
             hook client: /repo/target/release/bazhen-hook\n\
             config: /home/u/.config/bazhen/config.toml\n\
             agents.shell: login (/bin/zsh)\n\
             codex: app-server not connected yet, cli 0.166.0\n\
             desktop notifications: {notifications}\n\
             environment: captured 2026-11-16T12:00:00.000Z at start, 40 variables kept\n  \
             removed: secrets 2, session 1\n"
        )
    );
    Ok(())
}

#[test]
fn warns_of_the_hook_script_a_missing_config_and_says_a_capture_by_refresh() -> Res<()> {
    let s = Scene::new()?;
    let out = doctored(
        &s,
        json!({
            "hookClient": { "path": "/repo/hook.sh", "fallback": true },
            "config": { "path": "/c.toml", "found": false },
            "codex": { "daemon": "0.160.0", "cli": null },
            "env": { "capturedAt": "t", "source": "refresh", "kept": 3, "removed": {} },
        }),
    )?
    .stdout;
    says(
        &out,
        &[
            "hook client: /repo/hook.sh",
            "  warning: bazhen-hook is not built; hooks use the slower curl script",
        ],
    )?;
    says(
        &out,
        &[
            "config: /c.toml (none; defaults)",
            "agents.shell: direct",
            "codex: app-server 0.160.0 (as last connected), cli not found",
        ],
    )?;
    says(
        &out,
        &[
            "environment: captured t by bazhen env refresh, 3 variables kept",
            "  removed: none",
        ],
    )
}

#[test]
fn says_which_login_shell_the_environment_came_from_or_that_it_is_an_agents_and_why() -> Res<()> {
    let s = Scene::new()?;
    let of_env = |asked: Value| -> Res<Vec<String>> {
        let env = json!({
            "env": { "capturedAt": "t", "source": "start", "kept": 3, "removed": {}, "asked": asked }
        });
        let out = doctored(&s, env)?.stdout;
        let from = out.lines().skip_while(|l| !l.starts_with("environment:"));
        Ok(from.take(2).map(str::to_owned).collect())
    };
    assert_eq!(
        of_env(json!({ "shell": "/bin/fish" }))?,
        [
            "environment: captured t at start from your login shell (/bin/fish), 3 variables kept",
            "  removed: none",
        ]
    );
    assert_eq!(
        of_env(json!({ "shell": "/bin/fish", "failed": "it hung", "inside": "agent" }))?,
        [
            "environment: captured t at start, 3 variables kept",
            "  warning: your login shell (/bin/fish) gave no environment: it hung, so agents get the one of the agent Bazhen was started in. Once it answers, restart Bazhen in a new terminal of yours: `bazhen restart`. Agents and shells keep running.",
        ]
    );
    Ok(())
}

#[test]
fn tells_an_agent_to_ask_the_person_where_the_login_shell_gave_no_environment() -> Res<()> {
    let s = Scene::new()?;
    let asked = json!({ "shell": "/bin/fish", "failed": "it hung" });
    let env = json!({
        "env": { "capturedAt": "t", "source": "start", "kept": 3, "removed": {}, "asked": asked }
    });
    doctored(&s, env)?;
    let agent = [("BAZHEN_AGENT_ID", "agent_x")];
    let codex = [("CODEX_THREAD_ID", "01a1e0f0-593e")];
    let person = [("BAZHEN_AGENT_ID", "")];
    let mut ends = Vec::new();
    for env in [agent, codex, person] {
        let out = s.bazhen_with(&["doctor"], &env)?.stdout;
        let warning = out
            .lines()
            .find(|line| line.contains("gave no environment"));
        let end = warning.and_then(|line| line.split_once(". Once it answers, "));
        ends.push(end.map(|(_, end)| end.to_owned()));
    }
    let ask = "Bazhen has to be restarted. Only the person can do that: ask them.";
    let restart = "restart Bazhen in a new terminal of yours: `bazhen restart`. \
                   Agents and shells keep running.";
    assert_eq!(ends, [ask, ask, restart].map(|end| Some(end.to_owned())));
    Ok(())
}

/// What doctor says of a Codex whose server isn't connected: the line, and what is under it.
#[test]
fn says_why_codexs_server_is_down_or_that_it_is_starting() -> Res<()> {
    let s = Scene::new()?;
    let refused = "Codex's server can't start: no package\u{1b}[2J";
    let of = |daemon: Value, cli: Value, down: Value| -> Res<Vec<String>> {
        let codex = json!({ "daemon": daemon, "cli": cli, "serverDown": down });
        let out = doctored(&s, json!({ "codex": codex }))?.stdout;
        let lines = out.lines().skip_while(|line| !line.starts_with("codex:"));
        let own = lines.take_while(|l| l.starts_with("codex:") || l.contains("warning: Codex"));
        Ok(own.map(str::to_owned).collect())
    };
    let down = |starting: bool, why: &str| json!({ "starting": starting, "why": why });
    let version = || json!("0.180.0");
    let warned = "  warning: Codex's server can't start: no package?[2J";
    assert_eq!(
        [
            of(Value::Null, version(), down(false, refused))?,
            of(version(), Value::Null, down(false, refused))?,
            of(Value::Null, version(), down(true, "installing it"))?,
            of(Value::Null, Value::Null, Value::Null)?,
        ],
        [
            vec!["codex: app-server not connected, cli 0.180.0", warned],
            vec![
                "codex: app-server 0.180.0 (as last connected), cli not found",
                warned
            ],
            vec!["codex: app-server not connected yet (installing it), cli 0.180.0"],
            vec!["codex: app-server not connected yet, cli not found"],
        ]
    );
    Ok(())
}

/// Whether a Codex agent's commands could pass as the human's turns on whether the peer reader
/// can tell Codex's app-server from another caller.
#[test]
fn warns_when_codexs_app_server_cant_be_told_for_one() -> Res<()> {
    let s = Scene::new()?;
    let codex = "codex: app-server 0.169.0 (as last connected), cli 0.169.0";
    let said: &[(Value, Option<&str>)] = &[
        (json!("marked"), None),
        (Value::Null, None),
        (
            json!("unmarked"),
            Some(
                "  warning: the peer reader doesn't know this app-server for Codex's, so a live Codex agent's commands could pass as yours",
            ),
        ),
        (
            json!("unread"),
            Some(
                "  warning: the peer reader can't read Codex's app-server, so whether a live Codex agent's commands pass as yours is unknown",
            ),
        ),
    ];
    for (tool_calls, warning) in said {
        let over =
            json!({ "codex": { "daemon": "0.169.0", "cli": "0.169.0", "toolCalls": tool_calls } });
        let out = doctored(&s, over)?.stdout;
        let next = after(&out, codex).ok_or(format!("no codex line in\n{out}"))?;
        match warning {
            Some(warning) => assert_eq!(next, *warning),
            None => assert!(!next.contains("warning"), "{tool_calls}: {next}"),
        }
    }
    Ok(())
}

#[test]
fn says_who_installed_bazhen_and_where_or_what_is_wrong_with_what_should_say_it() -> Res<()> {
    let s = Scene::new()?;
    for (by, said) in [
        ("bazhen", "Bazhen itself"),
        ("homebrew", "Homebrew"),
        ("npm", "npm"),
        ("cargo", "Cargo"),
        ("archive", "hand, from an archive"),
    ] {
        let installed = json!({ "installed": { "folder": "/opt/bazhen", "by": by } });
        let line = format!("installed by: {said}, in /opt/bazhen");
        let out = doctored(&s, installed)?.stdout;
        assert_eq!(
            after(&out, &line),
            Some("holder: healthy holder/1.2"),
            "{out}"
        );
    }
    let unknown = doctored(&s, json!({ "installed": { "folder": "/opt/bazhen" } }))?.stdout;
    let line = "installed by: not known, in /opt/bazhen";
    assert_eq!(
        after(&unknown, line),
        Some("holder: healthy holder/1.2"),
        "{unknown}"
    );
    let problem = "/opt/bazhen/install.json names nobody this Bazhen knows";
    let broken = json!({ "installed": { "folder": "/opt/bazhen", "problem": problem } });
    let broken = doctored(&s, broken)?.stdout;
    let warned =
        format!("  warning: {problem}, so this install of Bazhen is broken: install Bazhen again");
    assert_eq!(after(&broken, line), Some(warned.as_str()), "{broken}");
    Ok(())
}

/// What doctor says of an install, by what is missing from it, to the person or to an agent: which
/// file, and never to build it.
#[test]
fn says_of_a_program_missing_from_an_install_to_install_again_and_to_an_agent_to_ask() -> Res<()> {
    let s = Scene::new()?;
    let lacking = json!({
        "installed": { "folder": "/opt/bazhen", "by": "archive" },
        "hookClient": { "path": "/opt/bazhen/bazhen-hook", "fallback": true },
        "agentCli": { "expected": null, "onPath": null },
        "web": {
            "externalOrigins": [],
            "app": null,
            "appRefused": "/opt/bazhen/bazhen-daemon has no page in it",
        },
    });
    doctored(&s, lacking)?;
    for (env, mend) in [
        (&[][..], ": install Bazhen again"),
        (
            &[("BAZHEN_AGENT_ID", "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d")][..],
            ". Only the person can mend that: ask them.",
        ),
    ] {
        let out = s.bazhen_with(&["doctor"], env)?.stdout;
        let broken = format!("so this install of Bazhen is broken{mend}");
        let hook = format!(
            "  warning: no agent can be started: /opt/bazhen/bazhen-hook isn't there, {broken}"
        );
        let cli = format!("  warning: /opt/bazhen/bazhen isn't there, {broken}");
        let page =
            format!("web app: not served: /opt/bazhen/bazhen-daemon has no page in it, {broken}");
        assert_eq!(
            after(&out, "hook client: none"),
            Some(hook.as_str()),
            "{out}"
        );
        assert_eq!(after(&out, "agent CLI: none"), Some(cli.as_str()), "{out}");
        assert!(out.lines().any(|line| line == page), "{out}");
        assert!(!out.contains("make "), "{out}");
    }
    Ok(())
}

#[test]
fn says_which_bazhen_agents_find_warning_when_wrong() -> Res<()> {
    let s = Scene::new()?;
    let cli: &[(Value, &[&str])] = &[
        (
            json!({ "expected": "/r/bazhen", "onPath": "/r/bazhen" }),
            &["agent CLI: /r/bazhen"],
        ),
        (
            json!({ "expected": "/r/bazhen", "onPath": "/h/bazhen" }),
            &[
                "agent CLI: /h/bazhen",
                "  warning: that is not the bazhen built with this daemon (/r/bazhen), so agents may speak another protocol; link /r/bazhen into a directory on the PATH agents start with",
            ],
        ),
        (
            json!({ "expected": "/r/bazhen", "onPath": null }),
            &[
                "agent CLI: none",
                "  warning: no bazhen on the PATH agents start with, so they can't run it; link /r/bazhen into a directory on it",
            ],
        ),
    ];
    for (agent_cli, lines) in cli {
        says(
            &doctored(&s, json!({ "agentCli": agent_cli }))?.stdout,
            lines,
        )?;
    }
    let unsaid = doctored(&s, json!({}))?.stdout;
    assert!(!unsaid.contains("agent CLI"), "{unsaid}");
    Ok(())
}

#[test]
fn fails_when_the_holder_cant_be_read_listing_no_workaround_or_when_nothing_answers() -> Res<()> {
    let mut s = Scene::new()?;
    let mut body = doctor(
        json!({ "runtimes": [{ "kind": "holder", "state": "unreachable", "version": "holder/1.2" }] }),
    );
    body["runtimes"][0]["workarounds"] = json!(["w"]);
    s.daemon
        .answer::<daemon::HealthResponse>("GET /v1/health", health(json!({})))?;
    s.daemon
        .raw("GET /v1/daemon/doctor", 200, &body.to_string());
    let unreachable = s.bazhen(&["doctor"])?;
    assert_eq!(unreachable.code, 1);
    says(
        &unreachable.stdout,
        &[
            "holder: unreachable holder/1.2",
            "hook client: /repo/target/release/bazhen-hook",
        ],
    )?;
    s.daemon.stop();
    let none = s.bazhen(&["doctor"])?;
    assert_eq!(
        (none.code, none.stdout),
        (
            1,
            format!(
                "daemon: not running (no answer on {})\n",
                s.socket.display()
            )
        )
    );
    Ok(())
}

#[test]
fn says_who_the_web_serves_where_the_app_is_and_that_every_browser_pairs() -> Res<()> {
    let s = Scene::new()?;
    let cases: &[(Value, &[&str])] = &[
        (
            json!({ "externalOrigins": [], "from": null, "app": null }),
            &[
                "external origins: none (loopback only)",
                "web app: not built; `make build` builds it, and the daemon serves only the API until then",
                "pairing: every browser pairs once; `bazhen devices pair`",
            ],
        ),
        (
            json!({
                "externalOrigins": ["https://box.tail.ts.net", "http://localhost:7901"],
                "from": "config",
                "app": "/repo/apps/web/dist",
            }),
            &[
                "external origins: https://box.tail.ts.net, http://localhost:7901 (from config)",
                "  note: pairing is the only lock behind a proxy; SSH is recommended (bazhen docs other-devices)",
                "web app: served from /repo/apps/web/dist",
                "pairing: every browser pairs once; `bazhen devices pair`",
            ],
        ),
        (
            json!({
                "externalOrigins": [], "from": null, "app": null,
                "appRefused": "/tmp: other users may write it; the daemon serves only a build in a checkout of this user's that no other user can write",
            }),
            &[
                "external origins: none (loopback only)",
                "web app: not served: /tmp: other users may write it; the daemon serves only a build in a checkout of this user's that no other user can write",
                "pairing: every browser pairs once; `bazhen devices pair`",
            ],
        ),
    ];
    for (web, lines) in cases {
        let said = section_is(&doctored(&s, json!({ "web": web }))?.stdout, lines);
        assert!(said.is_ok(), "{said:?}");
    }
    Ok(())
}

#[test]
fn shows_open_terminals_against_the_budget_and_the_machines_ptys_saying_when_new_are_refused()
-> Res<()> {
    let s = Scene::new()?;
    let cases: &[(Value, &[&str])] = &[
        (
            json!({ "open": 3, "max": 100, "host": { "used": 37, "max": 4096, "exact": true }, "refusing": null }),
            &[
                "terminals: 3 open, at most 100 (terminals.max_open)",
                "  machine PTYs: 37 of 4096 in use",
            ],
        ),
        (
            json!({ "open": 4, "max": 4, "host": null, "refusing": "budget" }),
            &[
                "terminals: 4 open, at most 4 (terminals.max_open)",
                "  new agents and shells are refused until one is closed",
                "  machine PTYs: can't be counted here",
            ],
        ),
        (
            json!({ "open": 1, "max": 100, "host": { "used": 40, "max": 511, "exact": false }, "refusing": "host" }),
            &[
                "terminals: 1 open, at most 100 (terminals.max_open)",
                "  new agents and shells are refused: the machine is short of PTYs",
                "  machine PTYs: as many as 40 of 511 in use (the count includes closed ones)",
            ],
        ),
    ];
    for (terminals, lines) in cases {
        section_is(
            &doctored(&s, json!({ "terminals": terminals }))?.stdout,
            lines,
        )?;
    }
    Ok(())
}

#[test]
fn counts_terminals_by_holder_build_and_lists_each_holder_once_the_daemon_says_them() -> Res<()> {
    let s = Scene::new()?;
    let none = doctored(
        &s,
        json!({ "holder": { "binary": null, "build": null, "reason": "x isn't built", "holders": [] } }),
    )?;
    section_is(&none.stdout, &["holder: none installed (x isn't built)"])?;
    let binary = format!("/s/holder/{NEW}/bazhen-holder");
    let by_build = json!([
        holder_on(Some(NEW), &["1.2"]),
        holder_on(Some(OLD), &["1.2"]),
        holder_on(Some(NEW), &["1.2"]),
        holder_on(None, &["1.2"]),
        holder_on(Some(OLD), &["1.3", "1.2"]),
    ]);
    let counted = doctored(
        &s,
        json!({ "holder": { "binary": binary, "build": NEW, "reason": null, "holders": by_build } }),
    )?;
    section_is(
        &counted.stdout,
        &[
            &format!("holder: build {NEW} ({binary})"),
            &format!("  2 terminals on {NEW}, protocol 1.2"),
            &format!("  1 terminal on {OLD} (older build), protocol 1.2"),
            "  1 terminal on an unknown build, protocol 1.2",
            &format!("  1 terminal on {OLD} (older build), protocol 1.3, 1.2"),
            "  An older build goes on working, and a restarted agent stays on it. Only a new terminal gets",
            "  the new build, as when you close an agent and start it again on its session.",
        ],
    )?;
    let with = |id: &str, pid: Value, stats: Value, build: Option<&str>, protocol: &[&str]| {
        let mut h = holder_on(build, protocol);
        h["terminalId"] = json!(id);
        h["socket"] = json!(format!("/r/holders/{id}.sock"));
        h["holderPid"] = pid;
        h["stats"] = stats;
        h
    };
    let listed = json!([
        with(
            "term_a",
            json!(4242),
            json!({ "engineBytes": 2 * MIB, "rss": MIB * 39 / 4, "ringBytes": MIB, "historyLines": 812 }),
            Some(NEW),
            &["1.2"]
        ),
        with(
            "term_b",
            json!(4243),
            json!({ "engineBytes": 0, "rss": null, "ringBytes": 0, "historyLines": 0 }),
            Some(NEW),
            &["1.2"]
        ),
        with("term_c", json!(4244), Value::Null, Some(NEW), &["1.2"]),
        with("term_d", Value::Null, Value::Null, None, &["0.9"]),
        holder_on(Some(NEW), &["1.2"]),
    ]);
    let each = doctored(
        &s,
        json!({ "holder": { "binary": binary, "build": NEW, "reason": null, "holders": listed } }),
    )?;
    section_is(
        &each.stdout,
        &[
            &format!("holder: build {NEW} ({binary})"),
            &format!("  4 terminals on {NEW}, protocol 1.2"),
            "  1 terminal on an unknown build, protocol 0.9",
            "  term_a: pid 4242, 9.8 MiB resident (engine 2.0 MiB, ring 1.0 MiB), 812 history lines (/r/holders/term_a.sock)",
            "  term_b: pid 4243, resident size unknown (engine 0.0 MiB, ring 0.0 MiB), 0 history lines (/r/holders/term_b.sock)",
            "  term_c: pid 4244, memory not reported (/r/holders/term_c.sock)",
            "  term_d: shares no protocol with this build, so Bazhen can't show it; only a new terminal gets the new build (/r/holders/term_d.sock)",
        ],
    )
}

fn scoped() -> Value {
    json!({
        "state": "scoped", "systemd": 255, "oomPolicy": true,
        "terminal": { "asked": "50%", "bytes": 31 * GIB },
        "total": { "asked": "infinity", "bytes": null },
        "swap": { "asked": "0", "bytes": 0 },
    })
}

#[test]
fn says_how_holder_terminals_are_contained_with_each_cap_rounded_as_said() -> Res<()> {
    let s = Scene::new()?;
    let scoped_out = doctored(&s, json!({ "containment": scoped() }))?;
    section_is(
        &scoped_out.stdout,
        &[
            "containment: each holder terminal in a systemd scope of its own, at most 50% (31.0 GiB) each with 0 (none) of swap, and infinity (no cap) together",
        ],
    )?;
    let mut quarter = scoped();
    quarter["oomPolicy"] = json!(false);
    quarter["systemd"] = json!(249);
    quarter["terminal"] = json!({ "asked": "256M", "bytes": GIB / 4 });
    quarter["total"] = json!({ "asked": "1.15G", "bytes": 1_234_803_098_u64 });
    let rounded = doctored(
        &s,
        json!({ "containment": quarter, "runtimes": [{ "kind": "holder", "state": "healthy", "version": null }] }),
    )?;
    section_is(
        &rounded.stdout,
        &[
            "containment: each holder terminal in a systemd scope of its own, at most 256M (0.3 GiB) each with 0 (none) of swap, and 1.15G (1.2 GiB) together",
            "  note: systemd 249 predates OOMPolicy for scopes (253), so the kernel alone decides what dies past a cap",
        ],
    )?;
    let unchecked = doctored(&s, json!({ "containment": { "state": "unchecked" } }))?;
    section_is(
        &unchecked.stdout,
        &["containment: not checked yet (no holder terminal has started since the daemon did)"],
    )
}

/// Said where Bazhen runs under the user's systemd manager alone: a daemon that runs elsewhere, one
/// that couldn't tell and an older one leave the field out. A warning doesn't make doctor fail.
#[test]
fn says_what_a_logout_ends_only_where_the_daemon_says_whether_the_user_lingers() -> Res<()> {
    let s = Scene::new()?;
    let lines = |over: Value| -> Res<(i32, Vec<String>)> {
        let ran = doctored(&s, over)?;
        let said = ran
            .stdout
            .lines()
            .skip_while(|l| !l.starts_with("agents.shell:"))
            .skip(1)
            .take_while(|l| !l.starts_with("environment:"))
            .map(str::to_owned)
            .collect();
        Ok((ran.code, said))
    };
    let off = lines(json!({ "lingering": false }))?;
    let on = lines(json!({ "lingering": true }))?;
    let unsaid = lines(json!({}))?;
    assert_eq!(
        [off, on, unsaid],
        [
            (
                0,
                vec![
                    "logout: ends Bazhen, your agents and your shells, about 10 seconds after your \
                     last one"
                        .to_owned(),
                    "  warning: to keep them running, turn on lingering for your account: \
                     `loginctl enable-linger`. To turn it off again: `loginctl disable-linger`"
                        .to_owned(),
                ]
            ),
            (
                0,
                vec![
                    "logout: Bazhen, your agents and your shells keep running (lingering is on)"
                        .to_owned()
                ]
            ),
            (0, vec![]),
        ]
    );
    Ok(())
}

#[test]
fn counts_holder_terminals_outside_a_scope_saying_to_start_them_anew_only_when_scopes_are_made()
-> Res<()> {
    let s = Scene::new()?;
    let on_b = |contained: Value| {
        let mut h = holder_on(Some("b"), &["1.2"]);
        h["contained"] = contained;
        h
    };
    // Two outside, one inside, one unknown, and one from a daemon that doesn't say.
    let several = json!({ "binary": "/h", "build": "b", "reason": null, "holders": [
        on_b(json!(false)), on_b(json!(false)), on_b(json!(true)), on_b(Value::Null),
        holder_on(Some("b"), &["1.2"]),
    ] });
    let one =
        json!({ "binary": "/h", "build": "b", "reason": null, "holders": [on_b(json!(false))] });
    let runtimes = json!([{ "kind": "holder", "state": "healthy", "version": null }]);
    let mut outside = Vec::new();
    for holder in [several, one.clone()] {
        let over = json!({ "containment": scoped(), "holder": holder, "runtimes": runtimes });
        let said = doctored(&s, over)?.stdout;
        let lines = said.lines().filter(|l| l.contains("outside a scope"));
        outside.extend(lines.map(str::to_owned));
    }
    assert_eq!(
        outside,
        [
            "  2 holder terminals run outside a scope; close them and start them anew to contain them",
            "  1 holder terminal runs outside a scope; close it and start it anew to contain it",
        ]
    );
    let uncontained = json!({ "state": "uncontained", "why": "no systemd user manager" });
    section_is(
        &doctored(
            &s,
            json!({ "containment": uncontained, "holder": one, "runtimes": runtimes }),
        )?
        .stdout,
        &[
            "holder: build b (/h)",
            "  1 terminal on b, protocol 1.2",
            "containment: none (no systemd user manager)",
            "  warning: one terminal's runaway memory can end every other terminal",
            "  1 holder terminal runs outside a scope",
        ],
    )
}

#[test]
fn lists_each_launcher_with_its_command_and_warns_of_one_it_cant_use() -> Res<()> {
    let s = Scene::new()?;
    let ran = doctored(
        &s,
        json!({ "launchers": {
            "launchers": [
                { "name": "bad", "harness": null, "command": [], "models": [], "started": "yes", "digest": null, "problem": "it has no command" },
                { "name": "gateway", "harness": "claude-code", "command": ["wrapper", "claude"], "models": [], "started": "yes", "digest": "a".repeat(64), "problem": null },
                { "name": "devbox", "harness": "opencode", "command": ["devbox", "where"], "connect": ["devbox", "up"], "remote": true, "models": [], "started": "yes", "digest": "a".repeat(64), "problem": null },
            ],
            "problem": "it names 17 launchers",
        } }),
    )?;
    assert_eq!(ran.code, 0);
    let said = section_is(
        &ran.stdout,
        &[
            "launchers: warning: it names 17 launchers",
            "launcher bad:",
            "  warning: it can't be used: it has no command",
            "launcher gateway: starts claude-code as wrapper claude",
            "launcher devbox: starts opencode as devbox where, connects as devbox up",
        ],
    );
    assert_eq!(said.map_err(|why| why.to_string()), Ok(()));
    Ok(())
}

#[test]
fn says_what_config_names_for_new_sessions_of_each_harness() -> Res<()> {
    let s = Scene::new()?;
    let ran = doctored(
        &s,
        json!({ "launchers": { "launchers": [], "problem": null, "harnesses": [
            { "harness": "claude-code", "model": "maker-big-5[1m]", "effort": "high", "models": [] },
            { "harness": "codex", "models": ["small"] },
            { "harness": "opencode", "model": "maker/big", "models": [] },
        ] } }),
    )?;
    let said = section_is(
        &ran.stdout,
        &[
            "harness claude-code: new sessions start on maker-big-5[1m] at high effort",
            "harness opencode: new sessions start on maker/big",
        ],
    );
    assert_eq!(said.map_err(|why| why.to_string()), Ok(()));
    Ok(())
}
