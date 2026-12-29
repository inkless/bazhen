//! What agents spent, as the route answers the human.

use super::routes::{router, send};
use super::*;

/// Has `agent` spend `usd` millionths of a dollar `ago` days before today, by this computer's clock.
fn spent(f: &Fixture, agent: &str, ago: i64, usd: u32) {
    let agent = agent.to_owned();
    let day = jiff::Zoned::now().date() - jiff::Span::new().days(ago);
    on_store(f, move |store| {
        store.write(|w| {
            w.connection().execute(
                "INSERT INTO agent_costs (agent_id, agent_name, harness, day, model, usd_micros)
                 VALUES (?, 'was', 'claude-code', ?, '', ?)",
                (agent, day.to_string(), usd),
            )
        })
    })
    .unwrap();
}

#[test]
fn answers_what_was_spent_in_the_last_days_with_each_agents_project_and_a_removed_ones_unknown() {
    let f = fixture();
    let to = f.to.to_string();
    let gone = "agent_019000000000700080000000000000ff";
    spent(&f, &to, 0, 10);
    spent(&f, &to, 6, 20);
    spent(&f, &to, 7, 40);
    spent(&f, gone, 0, 5);
    let ask = |path: &str| send(&f, &router(&f, true), "GET", path, None);
    let (status, week) = ask("/v1/spending?days=7");
    assert_eq!(status, 200, "{week}");
    let agents: Vec<Value> = week["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| json!([a["id"], a["project"], a["state"], a["spent"]["usdMicros"]]))
        .collect();
    assert_eq!(
        (
            week["total"]["usdMicros"].clone(),
            week["days"].as_array().unwrap().len(),
            agents
        ),
        (
            json!(35),
            7,
            vec![
                json!([to, "repo", "running", 30]),
                json!([gone, null, null, 5])
            ]
        )
    );
    let (_, today) = ask("/v1/spending?days=1&project=Repo");
    assert_eq!(today["total"]["usdMicros"], json!(10), "{today}");
}

#[test]
fn refuses_any_other_number_of_days_or_agents_and_what_it_doesnt_know() {
    let f = fixture();
    let socket = router(&f, true);
    let answered = [
        "",
        "?days=2",
        "?days=7&limit=0",
        "?days=7&limit=501",
        "?days=7&agent=a",
        "?days=30&limit=500",
    ]
    .map(|query| send(&f, &socket, "GET", &format!("/v1/spending{query}"), None).0);
    assert_eq!(answered, [400, 400, 400, 400, 400, 200]);
}
