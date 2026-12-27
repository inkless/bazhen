use bazhen_protocol::agents::AgentState;
use bazhen_protocol::views::AgentNamesArgs;

use crate::views::shell_list::tests::{Fixture, id};

/// What the view says of the agents `asked` for: each one's label and state.
fn named(f: &Fixture, asked: &[u16]) -> Vec<(String, AgentState)> {
    let ids = asked
        .iter()
        .map(|n| bazhen_protocol::ids::AgentId::parse(&id("agent", *n)).unwrap())
        .collect();
    let view = f
        .store
        .reads()
        .agent_names(&AgentNamesArgs { ids })
        .unwrap();
    let agents = view.lists.agents.into_iter();
    agents.map(|agent| (agent.label, agent.state)).collect()
}

/// Agent `n` of the project `lark`, called `name`, in `state`.
fn agent(f: &Fixture, n: u16, name: &str, state: &str) {
    f.sql(&format!(
        "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
           created_event_id, updated_event_id)
           SELECT '{}', '{}', 'codex', 'lark', '/w', '{state}', {name}, max(id), max(id) FROM events",
        id("agent", n),
        id("env", 1),
    ));
}

#[test]
fn names_a_live_agent_plainly_and_one_that_ended_with_its_short_id_and_how() {
    let f = Fixture::new("names-ended");
    agent(&f, 2, "'LK-1'", "running");
    agent(&f, 3, "'LK-1'", "closed");
    agent(&f, 4, "'LK-2'", "failed");
    agent(&f, 5, "NULL", "closed");

    assert_eq!(
        named(&f, &[2, 3, 4, 5]),
        [
            ("@LK-1".to_owned(), AgentState::Running),
            ("@LK-1 (000003)".to_owned(), AgentState::Closed),
            ("@LK-2 (000004)".to_owned(), AgentState::Failed),
            ("lark (000005)".to_owned(), AgentState::Closed),
        ]
    );
}

#[test]
fn names_only_the_agents_asked_for_each_once_and_none_the_store_never_had() {
    let f = Fixture::new("names-asked");
    agent(&f, 2, "'LK-1'", "closed");
    agent(&f, 3, "'LK-2'", "closed");

    assert_eq!(
        named(&f, &[2, 9, 2]),
        [("@LK-1 (000002)".to_owned(), AgentState::Closed)]
    );
    assert_eq!(named(&f, &[]), []);
}
