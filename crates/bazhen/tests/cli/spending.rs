//! `bazhen spending`: what agents spent, for the person.

use serde_json::{Value, json};

use crate::support::{Res, Scene};

const WEEK: &str = "GET /v1/spending?days=7&limit=50";

fn amount(usd: u64, input: u64, output: u64) -> Value {
    json!({ "usdMicros": usd, "inputTokens": input, "cachedInputTokens": 0, "outputTokens": output })
}

/// Two days, a project, no project and a project not known, and agents of each kind.
fn spending() -> Value {
    let agent = |id: &str, name: Value, project: Value, spent: Value| {
        json!({ "id": id, "name": name, "project": project, "harness": "claude-code",
                "state": "running", "spent": spent })
    };
    json!({
        "total": amount(1_233_460_000, 52_000, 1_990),
        "days": [
            { "day": "2026-12-27", "spent": amount(0, 0, 0) },
            { "day": "2026-12-28", "spent": amount(1_233_460_000, 52_000, 1_990) },
        ],
        "projects": [
            { "project": "larkspur", "spent": amount(1_230_000_000, 52_000, 1_990),
              "agents": 3, "unknown": 1, "spentNothing": 2 },
            { "project": null, "spent": amount(3_456_000, 0, 0),
              "agents": 1, "unknown": 0, "spentNothing": 0 },
            { "project": "", "spent": amount(4_000, 0, 0),
              "agents": 1, "unknown": 0, "spentNothing": 0 },
        ],
        "agents": [
            agent("agent_1", json!("ada"), json!("larkspur"), amount(1_230_000_000, 0, 0)),
            agent("agent_2", json!("finch"), json!("larkspur"), amount(0, 52_000, 1_990)),
            agent("agent_3", Value::Null, Value::Null, amount(3_456_000, 0, 0)),
            agent("agent_4", json!("wren"), json!("larkspur"), Value::Null),
        ],
        "agentCount": 5,
    })
}

#[test]
fn shows_the_total_as_an_estimate_then_each_day_project_and_agent() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.raw(WEEK, 200, &spending().to_string());
    let ran = s.bazhen(&["spending"])?;
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (
            0,
            "$1,233 and 53.9K tokens in the last 2 days. Dollars are an estimate at list price, not \
             your bill.\n\
             \n\
             2026-12-27  nothing\n\
             2026-12-28  $1,233 and 53.9K tokens\n\
             \n\
             larkspur           $1,230 and 53.9K tokens  3 agents, 1 of them not known, 2 more spent \
             nothing\n\
             project not known  $3.46                    1 agent\n\
             no project         under $0.01              1 agent\n\
             \n\
             @ada      $1,230        larkspur\n\
             @finch    53.9K tokens  larkspur\n\
             @agent_3  $3.46         project not known\n\
             @wren     not known     larkspur\n\
             and 1 more\n",
            ""
        )
    );
    Ok(())
}

#[test]
fn asks_for_the_days_and_project_named_and_prints_all_of_it_as_json() -> Res<()> {
    let s = Scene::new()?;
    let route = "GET /v1/spending?days=30&limit=500&project=my%20app";
    s.daemon.raw(route, 200, &spending().to_string());
    let ran = s.bazhen(&["spending", "--days", "30", "--project", "my app", "--json"])?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(serde_json::from_str::<Value>(&ran.stdout)?, spending());
    Ok(())
}

#[test]
fn tells_an_agent_the_daemon_refuses_to_ask_the_person_and_exits_1() -> Res<()> {
    let s = Scene::new()?;
    let refusal = json!({ "error": "forbidden", "message": "an agent can't use GET /v1/spending" });
    s.daemon.fail(WEEK, 403, refusal)?;
    let ran = s.bazhen(&["spending"])?;
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (
            1,
            "",
            "an agent can't use GET /v1/spending\n\
             What agents spend is for the person to see. Ask them.\n"
        )
    );
    Ok(())
}

#[test]
fn refuses_other_days_and_what_it_doesnt_take_asking_nothing() -> Res<()> {
    let s = Scene::new()?;
    let said = |args: &[&str]| -> Res<_> {
        let ran = s.bazhen(args)?;
        Ok((
            ran.code,
            ran.stderr.lines().next().unwrap_or_default().to_owned(),
        ))
    };
    assert_eq!(
        [
            said(&["spending", "--days", "2"])?,
            said(&["spending", "today"])?,
            said(&["spending", "--task", "LK-1"])?,
        ],
        [
            (2, "--days is 1, 7 or 30, not 2".to_owned()),
            (2, "spending takes no today".to_owned()),
            (2, "spending takes no --task".to_owned()),
        ]
    );
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
