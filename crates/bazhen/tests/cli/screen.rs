//! `bazhen terminals screen`: a terminal's screen as text, found by an agent's or a shell's name,
//! with nothing in it that could act on the reader's own terminal.

use bazhen::bazhen_protocol::{agents, terminals};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, agent, shell, snapshot};
use crate::support::{Ran, Res, Scene};

const SH1: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c71";
const TERM: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c75";

/// An exited agent, its terminal still held, and a shell named build.
fn holding(s: &Scene) -> Res<()> {
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({
            "agents": [agent(AGENT, "reviewer", json!({ "state": "exited", "terminalId": TERM }))],
            "shells": [shell(SH1, json!({ "name": "build" }))],
        })),
    )?;
    Ok(())
}

fn screen(terminal: &str, history: u32) -> String {
    format!("GET /v1/terminals/{terminal}/screen?history={history}")
}

#[test]
fn prints_a_terminals_screen_found_by_name_after_the_rows_of_history_asked_for() -> Res<()> {
    let s = Scene::new()?;
    holding(&s)?;
    s.daemon.answer::<terminals::TerminalScreen>(
        &screen(SH1, 2),
        json!({ "text": "1\n2\n$ ls\nREADME.md\n", "history": 2 }),
    )?;
    s.daemon.answer::<terminals::TerminalScreen>(
        &screen(TERM, 0),
        json!({ "text": "done\n", "history": 0 }),
    )?;
    let shell = s.bazhen(&["terminals", "screen", "build", "--history", "2"])?;
    let exited = s.bazhen(&["terminals", "screen", "reviewer", "--json"])?;
    assert_eq!(
        shell,
        Ran {
            code: 0,
            stdout: "1\n2\n$ ls\nREADME.md\n".into(),
            stderr: String::new()
        }
    );
    assert_eq!(exited.code, 0);
    assert_eq!(
        serde_json::from_str::<Value>(&exited.stdout)?,
        json!({ "text": "done\n", "history": 0 })
    );
    Ok(())
}

/// A screen is another program's output: an escape in it would retitle, recolour or worse the
/// terminal of whoever reads it.
#[test]
fn prints_each_control_the_daemon_sent_as_a_replacement_in_text_and_in_json() -> Res<()> {
    let s = Scene::new()?;
    holding(&s)?;
    let answer = |text: &str| json!({ "text": text, "history": 0 }).to_string();
    s.daemon
        .raw(&screen(SH1, 0), 200, &answer("\u{1b}]0;owned\u{7}\n"));
    let text = s.bazhen(&["terminals", "screen", SH1])?;
    s.daemon
        .raw(&screen(SH1, 0), 200, &answer("a\u{7f}b\u{9b}c\n"));
    let json = s.bazhen(&["terminals", "screen", SH1, "--json"])?;
    assert_eq!(text.stdout, "\u{fffd}]0;owned\u{fffd}\n");
    assert!(
        !json
            .stdout
            .chars()
            .any(|c| ('\u{7f}'..='\u{9f}').contains(&c)),
        "{:?}",
        json.stdout
    );
    let printed: Value = serde_json::from_str(&json.stdout)?;
    assert_eq!(printed["text"], "a\u{fffd}b\u{fffd}c\n");
    Ok(())
}

#[test]
fn says_when_nothing_has_the_name_or_it_has_no_terminal_reading_no_screen() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "agents": [agent(AGENT, "reviewer", json!({}))] })),
    )?;
    let nothing = s.bazhen(&["terminals", "screen", "nobody"])?;
    let bare = s.bazhen(&["terminals", "screen", "reviewer"])?;
    assert_eq!(
        [nothing.stderr, bare.stderr],
        [
            "no agent, shell or terminal is named nobody\n",
            "reviewer has no terminal to read\n"
        ]
    );
    assert_eq!(s.daemon.routes(), ["GET /v1/state", "GET /v1/state"]);
    Ok(())
}

#[test]
fn prints_the_daemons_refusal() -> Res<()> {
    let s = Scene::new()?;
    holding(&s)?;
    s.daemon.fail(
        &screen(SH1, 0),
        403,
        json!({ "error": "forbidden", "message": "an agent can read only an agent's screen" }),
    )?;
    let ran = s.bazhen(&["terminals", "screen", "build"])?;
    assert_ne!(ran.code, 0);
    assert!(
        ran.stderr
            .contains("an agent can read only an agent's screen"),
        "{}",
        ran.stderr
    );
    Ok(())
}

#[test]
fn refuses_history_that_isnt_a_whole_number_of_rows_to_10000_asking_the_daemon_nothing() -> Res<()>
{
    let s = Scene::new()?;
    for rows in ["-1", "10001", "1.5", "x"] {
        let ran = s.bazhen(&["terminals", "screen", "build", &format!("--history={rows}")])?;
        assert_eq!(ran.code, 2, "{rows}");
        assert_eq!(
            ran.stderr.lines().next(),
            Some(
                format!("--history is a whole number of rows from 0 to 10000, not {rows}").as_str()
            )
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
