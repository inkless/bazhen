use bazhen_core::server::ServerId;
use bazhen_protocol::agents::{
    ActivityValue, AgentState, Background, BackgroundCount, BackgroundItem, BackgroundKind,
    HarnessId, StartDetail, StartPhase,
};
use bazhen_protocol::ids::{AgentId, EnvironmentId};
use bazhen_protocol::names::{LABELS_MAX_BYTES, LabelWord, LauncherName};
use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::views::{
    AgentListArgs, AgentListRow, AgentListView, ShellCount, ViewBody, ViewOp, diff,
};

use crate::agent_events::AgentChange;
use crate::testing::TempDir;
use crate::{AgentView, Evidence, Listener, NewEvent, Store};

fn id(prefix: &str, n: u16) -> String {
    format!("{prefix}_0190000000007000800000000000{n:04}")
}

fn at(second: u32) -> String {
    format!("2026-12-01T00:{:02}:{:02}.000Z", second / 60, second % 60)
}

/// A daemon whose starts on this server install first.
struct Installing(ServerId);

impl AgentView for Installing {
    fn resumes(&self, _: &Evidence<'_>) -> bool {
        false
    }

    fn themes(&self, _: HarnessId) -> Vec<TuiTheme> {
        Vec::new()
    }

    fn listening(&self, _: &Listener<'_>) -> bool {
        false
    }

    fn background(&self, _: &AgentId) -> Option<Background> {
        let job = BackgroundItem {
            id: "j".to_owned(),
            kind: BackgroundKind::Job,
            title: Some("export TOKEN=s3cret".to_owned()),
            command: None,
            next_at: Some(at(9)),
            repeats: true,
        };
        let shell = BackgroundItem {
            kind: BackgroundKind::Shell,
            command: job.title.clone(),
            next_at: None,
            ..job.clone()
        };
        Some(Background {
            items: vec![shell, job],
            as_of: Some(at(1)),
            live: false,
        })
    }

    fn starting(&self, server: &ServerId) -> Option<StartDetail> {
        (*server == self.0).then(|| StartDetail {
            phase: StartPhase::Installing,
            doing: "unpacking it".to_owned(),
        })
    }
}

struct Fixture {
    _dir: TempDir,
    store: Store,
}

impl Fixture {
    /// A store with environments 1 and 2, registered in that order.
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let store = Store::open(&dir.db("agents.db")).unwrap();
        let fixture = Self { _dir: dir, store };
        for n in [1, 2] {
            let event = fixture.event(0);
            fixture.sql(&format!(
                "INSERT INTO environments (id, kind, created_event_id)
                   VALUES ('{}', 'local', {event})",
                id("env", n)
            ));
        }
        fixture
    }

    fn sql(&self, sql: &str) {
        self.store.db.execute_batch(sql).unwrap();
    }

    fn event(&self, second: u32) -> i64 {
        self.store
            .db
            .execute(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, ?, 'x', 'x', 'x', 'system', '{}' FROM host",
                [at(second)],
            )
            .unwrap();
        self.store.db.last_insert_rowid()
    }

    /// Agent `n` of `project` in environment `env`, in `state`, launched at `second`.
    fn agent(&self, n: u16, env: u16, project: &str, state: &str, second: u32) -> String {
        let agent = id("agent", n);
        let event = self.event(second);
        self.store
            .db
            .execute(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
                   created_event_id, updated_event_id)
                   VALUES (?1, ?2, 'claude-code', ?3, '/w', ?4, ?5, ?6, ?6)",
                (&agent, id("env", env), project, state, format!("a{n}"), event),
            )
            .unwrap();
        agent
    }

    /// An item for `agent`, opened at `second`.
    fn item(&self, n: u16, agent: &str, second: u32) -> String {
        let item = id("attn", n);
        let event = self.event(second);
        self.store
            .db
            .execute(
                "INSERT INTO attention_items (id, agent_session_id, state, summary, main_agent,
                   created_event_id, updated_event_id)
                   VALUES (?1, ?2, 'open', 's', 1, ?3, ?3)",
                (&item, agent, event),
            )
            .unwrap();
        item
    }

    fn close_item(&self, item: &str, second: u32) {
        let event = self.event(second);
        self.store
            .db
            .execute(
                "UPDATE attention_items SET state = 'closed', close_reason = 'dismissed',
                   updated_event_id = ?1 WHERE id = ?2",
                (event, item),
            )
            .unwrap();
    }

    /// A shell `n` linked to `agent`, in `state`, running a program or not.
    fn shell(&self, n: u16, agent: &str, state: &str, busy: bool) {
        let event = self.event(0);
        let foreground = busy.then_some(r#"{"command":"cargo","since":"2026-12-01T00:00:00Z"}"#);
        self.store
            .db
            .execute(
                "INSERT INTO terminals (id, host_id, state, generation, runtime, locator, kind,
                   linked_agent_id, foreground, created_event_id, updated_event_id)
                   SELECT ?1, id, ?2, 0, 'tmux', '{}', 'shell', ?3, ?4, ?5, ?5 FROM host",
                (id("term", n), state, agent, foreground, event),
            )
            .unwrap();
    }

    fn agents(&self) -> AgentListView {
        self.store
            .reads()
            .agent_list(AgentListArgs::default(), None)
            .unwrap()
    }

    fn live(&self, live: u32) -> AgentListView {
        self.store
            .reads()
            .agent_list(AgentListArgs { live }, None)
            .unwrap()
    }

    /// A note by each of `agents` saying `text`, about a task.
    fn notes(&self, agents: &[String], text: &str) {
        let task = id("task", 1);
        for agent in agents {
            let event = self.event(0);
            self.store
                .db
                .execute(
                    "INSERT INTO agent_notes (event_id, agent_session_id, about, text, at)
                       SELECT ?1, ?3, ?2, ?4, ts FROM events WHERE id = ?1",
                    (event, &task, agent, text),
                )
                .unwrap();
        }
    }
}

fn ids(rows: &[AgentListRow]) -> Vec<String> {
    rows.iter().map(|row| row.id.as_str().to_owned()).collect()
}

fn body(view: &AgentListView) -> ViewBody {
    serde_json::from_value(serde_json::to_value(view).unwrap()).unwrap()
}

#[test]
fn groups_by_environment_then_project_by_name_whoever_needs_the_human_and_agents_urgent_first() {
    let f = Fixture::new("agents-order");
    let b1 = f.agent(1, 1, "beta", "running", 1);
    let a2 = f.agent(2, 1, "alpha", "running", 2);
    let b3 = f.agent(3, 1, "beta", "starting", 3);
    let c4 = f.agent(4, 1, "gamma", "running", 4);
    let z5 = f.agent(5, 2, "zeta", "running", 5);
    let a6 = f.agent(6, 2, "alpha", "running", 6);
    f.agent(7, 1, "alpha", "closed", 7);
    f.item(1, &b3, 8);
    f.item(2, &c4, 9);
    f.item(3, &z5, 10);

    let view = f.agents();

    let groups: Vec<(String, String, Vec<String>)> = view
        .lists
        .groups
        .iter()
        .map(|g| {
            let agents = g.agent_ids.iter().map(|a| a.as_str().to_owned()).collect();
            (
                g.environment_id.as_str().to_owned(),
                g.project.clone(),
                agents,
            )
        })
        .collect();
    let (e1, e2) = (id("env", 1), id("env", 2));
    assert_eq!(
        groups,
        [
            (e1.clone(), "alpha".to_owned(), vec![a2.clone()]),
            (e1.clone(), "beta".to_owned(), vec![b3.clone(), b1.clone()]),
            (e1, "gamma".to_owned(), vec![c4.clone()]),
            (e2.clone(), "alpha".to_owned(), vec![a6.clone()]),
            (e2, "zeta".to_owned(), vec![z5.clone()]),
        ]
    );
    assert_eq!(ids(&view.lists.agents), [a2, b3, b1, c4, a6, z5]);
    let needs: Vec<bool> = view.lists.agents.iter().map(|a| a.needs_you).collect();
    assert_eq!(needs, [false, true, false, true, false, true]);
}

#[test]
fn gives_each_group_an_id_stable_for_its_environment_and_project_that_says_neither() {
    let f = Fixture::new("agents-group-ids");
    f.agent(1, 1, "s3cret", "running", 1);
    f.agent(2, 2, "s3cret", "running", 2);
    let first = f.agents().lists.groups;
    f.agent(3, 1, "another", "running", 3);
    let again = f.agents().lists.groups;

    let id_of = |groups: &[bazhen_protocol::views::AgentListGroup], env: u16| {
        let env = EnvironmentId::parse(&id("env", env)).unwrap();
        groups
            .iter()
            .find(|g| g.environment_id == env && g.project == "s3cret")
            .unwrap()
            .id
            .clone()
    };
    assert_eq!(id_of(&first, 1), id_of(&again, 1));
    assert_ne!(id_of(&first, 1), id_of(&first, 2));
    for group in &again {
        assert!(group.id.starts_with("grp_"), "{}", group.id);
        assert!(!group.id.contains("s3cret") && !group.id.contains("env_"));
    }
    let distinct: std::collections::HashSet<&str> = again.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(distinct.len(), 3);
}

#[test]
fn counts_an_agents_shells_not_closed_and_those_running_a_program() {
    let f = Fixture::new("agents-shells");
    let one = f.agent(1, 1, "p", "running", 1);
    let two = f.agent(2, 1, "p", "running", 2);
    f.shell(1, &one, "running", true);
    f.shell(2, &one, "running", false);
    f.shell(3, &one, "exited", true);
    f.shell(4, &one, "closed", true);

    let counts: Vec<ShellCount> = f.agents().lists.agents.iter().map(|a| a.shells).collect();

    assert_eq!(
        counts,
        [
            ShellCount { total: 3, busy: 2 },
            ShellCount { total: 0, busy: 0 },
        ]
    );
    assert_eq!(f.agents().lists.agents.get(1).unwrap().id.as_str(), two);
}

#[test]
fn heads_an_agent_with_its_latest_notes_first_line_and_time_and_none_without_one() {
    let f = Fixture::new("agents-headline");
    let noted = f.agent(1, 1, "p", "running", 1);
    f.agent(2, 1, "p", "running", 2);
    for (second, text) in [(4, "older"), (5, "builder done\nand the rest")] {
        let event = f.event(second);
        f.sql(&format!(
            "INSERT INTO agent_notes (event_id, agent_session_id, about, text, at)
               SELECT {event}, '{noted}', '{}', '{text}', ts FROM events WHERE id = {event}",
            id("task", 1)
        ));
    }

    let agents = f.agents().lists.agents;
    let heads: Vec<Option<(String, String)>> = agents
        .iter()
        .map(|a| a.headline.as_ref().map(|h| (h.text.clone(), h.at.clone())))
        .collect();

    assert_eq!(heads, [Some(("builder done".to_owned(), at(5))), None]);
}

#[test]
fn moves_state_changed_at_with_the_agents_latest_item_opened_or_closed() {
    let f = Fixture::new("agents-items");
    let agent = f.agent(1, 1, "p", "running", 1);
    let changed = |f: &Fixture| {
        f.agents()
            .lists
            .agents
            .first()
            .unwrap()
            .state_changed_at
            .clone()
    };

    assert_eq!(changed(&f), at(1));
    let item = f.item(1, &agent, 7);
    assert_eq!(changed(&f), at(7));
    f.close_item(&item, 9);
    assert_eq!(changed(&f), at(9));
}

/// A store with environment 1, through the events the daemon appends.
struct Appended {
    _dir: TempDir,
    store: Store,
    second: u32,
}

impl Appended {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let mut store = Store::open(&dir.db("agents.db")).unwrap();
        let env = NewEvent::EnvironmentRegistered {
            environment: EnvironmentId::parse(&id("env", 1)).unwrap(),
            payload: serde_json::from_str(r#"{"kind":"local"}"#).unwrap(),
        };
        store.write(|w| w.append(&env)).unwrap();
        Self {
            _dir: dir,
            store,
            second: 0,
        }
    }

    /// Appends `change` for agent 1 a second after the last, and the time it was recorded at.
    fn append(&mut self, change: AgentChange) -> String {
        let event = NewEvent::Agent {
            agent: AgentId::parse(&id("agent", 1)).unwrap(),
            actor: "system".to_owned(),
            change,
        };
        let appended = self.store.write(|w| w.append(&event)).unwrap();
        self.second += 1;
        self.store
            .db
            .execute(
                "UPDATE events SET ts = ?1 WHERE id = ?2",
                (at(self.second), i64::try_from(appended).unwrap()),
            )
            .unwrap();
        at(self.second)
    }

    fn activity(&mut self, value: &str, detail: &str) -> String {
        let activity = format!(
            r#"{{"value":"{value}","source":"native","confidence":1,"observedAt":"2026-12-01T00:00:00.000Z","detail":"{detail}","resetsAt":null}}"#
        );
        self.append(AgentChange::Activity(
            serde_json::from_str(&activity).unwrap(),
        ))
    }

    fn row(&self) -> AgentListRow {
        let view = self
            .store
            .reads()
            .agent_list(AgentListArgs::default(), None)
            .unwrap();
        view.lists.agents.into_iter().next().unwrap()
    }
}

#[test]
fn moves_state_changed_at_on_a_state_or_activity_value_change_and_not_on_a_detail_or_rename() {
    let mut f = Appended::new("agents-state-changed");
    let launched = f.append(AgentChange::Launched(
        serde_json::from_str(&format!(
            r#"{{"environmentId":"{}","harness":"claude-code","project":"p","cwd":"/","terminalId":null}}"#,
            id("env", 1)
        ))
        .unwrap(),
    ));
    assert_eq!(f.row().state_changed_at, launched);
    f.append(AgentChange::Running(
        serde_json::from_str(r#"{"externalRef":null,"runtimeRef":null}"#).unwrap(),
    ));
    assert_eq!(f.row().state_changed_at, launched);
    let running = f.append(AgentChange::Ready(
        serde_json::from_str(r#"{"sign":"claude_hook"}"#).unwrap(),
    ));
    assert_eq!(f.row().state_changed_at, running);
    let working = f.activity("working", "Read");
    assert_eq!(f.row().state_changed_at, working);
    f.activity("working", "Bash");
    f.append(AgentChange::Renamed(
        serde_json::from_str(r#"{"name":"renamed","previous":""}"#).unwrap(),
    ));
    assert_eq!(f.row().state_changed_at, working);
    let idle = f.activity("idle", "Bash");
    assert_eq!(f.row().state_changed_at, idle);
    let closing = f.append(AgentChange::Closing);
    assert_eq!(f.row().state_changed_at, closing);
}

#[test]
fn moves_state_changed_at_when_a_new_process_forgets_what_the_last_was_doing() {
    let mut f = Appended::new("agents-forgotten");
    let holder = |generation: u8| {
        format!(
            r#"{{"externalRef":null,"runtimeRef":{{"runtime":"holder","locator":{{"socket":"/s","generation":"{generation}"}}}}}}"#
        )
    };
    f.append(AgentChange::Launched(
        serde_json::from_str(&format!(
            r#"{{"environmentId":"{}","harness":"codex","project":"p","cwd":"/","terminalId":"{}"}}"#,
            id("env", 1),
            id("term", 1)
        ))
        .unwrap(),
    ));
    f.append(AgentChange::Running(
        serde_json::from_str(&holder(0)).unwrap(),
    ));
    f.append(AgentChange::Ready(
        serde_json::from_str(r#"{"sign":"codex_title"}"#).unwrap(),
    ));
    f.activity("working", "Read");
    f.append(AgentChange::Exited(
        serde_json::from_str(r#"{"exit":{"type":"exited","code":1}}"#).unwrap(),
    ));
    let respawn = f.append(AgentChange::RespawnRequested);
    let asked = f.row();
    let respawned = f.append(AgentChange::Respawned(
        serde_json::from_str(&holder(1)).unwrap(),
    ));
    let answered = f.row();

    assert_eq!(
        (asked.activity, asked.state_changed_at),
        (Some(ActivityValue::Working), respawn)
    );
    assert_eq!(answered.state, asked.state);
    assert_eq!(
        (answered.activity, answered.state_changed_at),
        (None, respawned)
    );
}

#[test]
fn an_activity_detail_changes_no_row_and_a_value_puts_only_its_agent() {
    let f = Fixture::new("agents-diff");
    let one = f.agent(1, 1, "p", "running", 1);
    f.agent(2, 1, "p", "running", 2);
    let before = body(&f.agents());
    let report = |value: &str, detail: &str, second: u32| {
        let event = f.event(second);
        f.store
            .db
            .execute(
                "INSERT INTO activity_latest (agent_session_id, activity, updated_event_id)
                   VALUES (?1, ?2, ?3) ON CONFLICT (agent_session_id) DO UPDATE SET
                   activity = excluded.activity, updated_event_id = excluded.updated_event_id",
                (
                    &one,
                    format!(
                        r#"{{"value":"{value}","source":"native","confidence":1,"observedAt":"{}","detail":"{detail}","resetsAt":null}}"#,
                        at(second)
                    ),
                    event,
                ),
            )
            .unwrap();
    };

    report("working", "Read", 3);
    let working = body(&f.agents());
    report("working", "Bash", 4);
    let detail = body(&f.agents());

    let put: Vec<(String, String)> = diff(&before, &working)
        .into_iter()
        .map(|op| match op {
            ViewOp::Put { list, row } => (list, row["id"].as_str().unwrap().to_owned()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(put, [("agents".to_owned(), one)]);
    assert_eq!(
        diff(&working, &detail),
        [] as [bazhen_protocol::views::ViewOp; 0]
    );
}

#[test]
fn shows_as_many_live_agents_as_asked_those_needing_the_human_first_then_the_latest_moved() {
    let f = Fixture::new("agents-live-shown");
    let urgent = f.agent(1, 1, "p", "running", 1);
    f.item(1, &urgent, 1);
    let agents: Vec<String> = std::iter::once(urgent)
        .chain((2..=22).map(|n| f.agent(n, 1, "p", "running", u32::from(n))))
        .collect();
    f.agent(23, 1, "p", "closed", 23);
    let moved = f.event(40);
    f.sql(&format!(
        "UPDATE agent_sessions SET state_changed_event_id = {moved} WHERE id = '{}'",
        agents[1]
    ));

    let view = f.live(20);

    let mut shown = vec![agents[0].clone(), agents[1].clone()];
    shown.extend(agents.iter().skip(4).cloned());
    assert_eq!(
        ids(&view.lists.agents),
        shown,
        "the two launched before them are cut"
    );
    assert_eq!(view.lists.groups[0].agent_ids.len(), 20);
    assert_eq!(
        view.fields.live_count, 22,
        "every live one, the ended left out"
    );
    assert_eq!(f.live(0).lists.agents, [] as [AgentListRow; 0]);
}

#[test]
fn names_the_model_said_last_or_else_asked_for_without_its_brackets_and_none_for_neither() {
    let f = Fixture::new("agents-model");
    let named = |n: u16, usage: &str, asked: &str| {
        let agent = f.agent(n, 1, "p", "running", u32::from(n));
        f.sql(&format!(
            "UPDATE agent_sessions SET usage = {usage}, model = {asked} WHERE id = '{agent}'"
        ));
        let view = f.agents();
        let mut rows = view.lists.agents.into_iter();
        rows.find(|row| row.id.as_str() == agent).unwrap().model
    };

    let models = [
        named(1, r#"'{"model":"Opus 5.6 (1M context)"}'"#, "'opus'"),
        named(2, r#"'{"model":"gpt-5.3-codex-spark"}'"#, "NULL"),
        named(3, r#"'{"contextUsedPercent":4}'"#, "'opus[1m]'"),
        named(4, "NULL", "NULL"),
        named(5, r#"'{"model":" (none)"}'"#, "NULL"),
    ];

    assert_eq!(
        models.each_ref().map(Option::as_deref),
        [
            Some("Opus 5.6"),
            Some("gpt-5.3-codex-spark"),
            Some("opus[1m]"),
            None,
            None
        ]
    );
}

#[test]
fn shows_each_agents_own_labels_and_none_for_one_with_none() {
    let f = Fixture::new("agents-labels");
    let labelled = f.agent(1, 1, "p", "running", 1);
    f.agent(2, 1, "p", "running", 2);
    let reviewer = f.agent(3, 1, "p", "running", 3);
    f.sql(&format!(
        "INSERT INTO agent_labels (agent_id, key, value) VALUES
           ('{labelled}', 'role', 'lead'), ('{labelled}', 'task', 't-1'),
           ('{reviewer}', 'role', 'reviewer');"
    ));

    let lists = f.agents().lists;

    let word = |text: &str| LabelWord::parse(text).unwrap();
    let role = |value: &str| (word("role"), word(value));
    assert_eq!(
        [0, 1, 2].map(|at: usize| lists.agents[at].labels.clone()),
        [
            [role("lead"), (word("task"), word("t-1"))].into(),
            [].into(),
            [role("reviewer")].into(),
        ]
    );
}

#[test]
fn says_how_much_a_running_agent_has_in_the_background_and_never_what_nor_of_one_that_has_exited() {
    let f = Fixture::new("agents-background");
    f.agent(1, 1, "p", "running", 1);
    f.agent(2, 1, "p", "exited", 2);
    let agents = Installing(ServerId::own(HarnessId::ClaudeCode));
    let view = f
        .store
        .reads()
        .agent_list(AgentListArgs::default(), Some(&agents))
        .unwrap();
    let said: Vec<_> = view
        .lists
        .agents
        .iter()
        .map(|row| (row.state, row.background.clone()))
        .collect();
    let much = BackgroundCount {
        running: 1,
        kind: Some(BackgroundKind::Shell),
        jobs: 1,
        next_job_at: Some(at(9)),
    };
    assert_eq!(
        said,
        [
            (AgentState::Running, Some(much)),
            (AgentState::Exited, None)
        ]
    );
    assert!(!serde_json::to_string(&view).unwrap().contains("s3cret"));
}

/// The budget an `agents` body is held to as the view shows it by default.
const BODY_BUDGET: usize = 64 << 10;

/// The largest body the daemon serves, past which it closes the subscription.
const BODY_SERVED_MAX: usize = 1 << 20;

#[test]
fn keeps_a_body_of_the_default_live_agents_within_its_budget_however_many_are_live() {
    let f = Fixture::new("agents-live-budget");
    let agents: Vec<String> = (1..=150)
        .map(|n| f.agent(n, 1 + n % 2, &format!("project-{}", n % 7), "running", 1))
        .collect();
    f.notes(
        &agents,
        "Builder done; the tests are next and then the pull request",
    );
    f.sql(
        "INSERT INTO agent_labels (agent_id, key, value)
           SELECT id, 'role', 'worker' FROM agent_sessions UNION ALL
           SELECT id, 'task', 'task_' || substr(id, 7) FROM agent_sessions;",
    );

    let view = f.agents();
    let bytes = serde_json::to_vec(&view).unwrap().len();

    assert_eq!(
        (view.lists.agents.len(), view.fields.live_count),
        (100, 150)
    );
    assert!(bytes <= BODY_BUDGET, "{bytes} bytes");
}

#[test]
fn keeps_a_body_of_the_most_agents_with_every_field_at_its_longest_under_half_what_is_served() {
    let f = Fixture::new("agents-largest");
    let agents: Vec<String> = (1..=200)
        .map(|n| {
            f.agent(
                n,
                1 + n % 2,
                &format!("{n:03}{}", "\"".repeat(300)),
                "starting",
                1,
            )
        })
        .collect();
    f.sql(&format!(
        "UPDATE agent_sessions SET
           name = CASE WHEN created_event_id % 2 = 0 THEN substr('n' || id, -40) END,
           terminal_id = 'term_' || substr(id, 7),
           usage = '{{\"contextUsedPercent\":33.333333333333336,\"model\":\"{model}\"}}';
         INSERT INTO agent_labels (agent_id, key, value)
           SELECT a.id, l.column1, '{value}' FROM agent_sessions a, (VALUES ('a'), ('{key}')) l;
         INSERT INTO terminals (id, host_id, state, generation, runtime, locator, kind,
           created_event_id, updated_event_id)
           SELECT 'term_' || substr(a.id, 7), (SELECT id FROM host), 'creating', 0, 'tmux', '{{}}',
             'agent', a.created_event_id, a.created_event_id FROM agent_sessions a;
         INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT (SELECT id FROM host), '2026-12-01T00:00:00.000Z', 'agent.launched', 'agent',
             id, 'system', '{{}}' FROM agent_sessions;
         INSERT INTO activity_latest (agent_session_id, activity, updated_event_id)
           SELECT id, '{{\"value\":\"needs_approval\",\"source\":\"native\",\"confidence\":1,\"observedAt\":\"2026-12-01T00:00:00.000Z\"}}',
             created_event_id FROM agent_sessions;",
        key = "k".repeat(18),
        value = "v".repeat(64),
        model = "m".repeat(200),
    ));
    f.notes(&agents, &"\"".repeat(500));

    let view = f
        .store
        .reads()
        .agent_list(
            AgentListArgs { live: 200 },
            Some(&Installing(ServerId::own(HarnessId::ClaudeCode))),
        )
        .unwrap();
    let bytes = serde_json::to_vec(&view).unwrap().len();

    let row = &view.lists.agents[0];
    assert_eq!(
        (view.lists.agents.len(), view.lists.groups.len()),
        (200, 200)
    );
    assert!(
        row.start_overdue_at.is_some()
            && row.start_phase.is_some()
            && row.model.as_ref().is_some_and(|model| model.len() == 40)
            && serde_json::to_vec(&row.labels).unwrap().len() == LABELS_MAX_BYTES,
        "{row:?}"
    );
    assert!(bytes <= BODY_SERVED_MAX / 2, "{bytes} bytes");
}

#[test]
fn cuts_a_project_and_a_notes_line_as_json_writes_them_each_control_character_a_space() {
    let f = Fixture::new("agents-row-text");
    let agent = f.agent(1, 1, &format!("a\u{7}b{}", "\"".repeat(300)), "running", 1);
    f.sql(&format!(
        "UPDATE agent_sessions SET name = NULL WHERE id = '{agent}'"
    ));
    f.notes(
        std::slice::from_ref(&agent),
        &format!("é\tz{}", "\u{1F9EA}".repeat(60)),
    );

    let view = f.agents();
    let row = &view.lists.agents[0];
    let written = |text: &str| serde_json::to_string(text).unwrap().len() - 2;

    let project = format!("a b{}", "\"".repeat(94));
    assert_eq!(row.project, project);
    assert_eq!(view.lists.groups[0].project, project);
    assert!(row.label.starts_with(&project), "{}", row.label);
    let text = &row.headline.as_ref().unwrap().text;
    assert_eq!(*text, format!("é z{}", "\u{1F9EA}".repeat(47)));
    assert!(written(&row.project) <= 192 && written(text) <= 192);
}

#[test]
fn shows_only_those_needing_the_human_while_more_need_it_than_are_shown_the_stalest_cut() {
    let f = Fixture::new("agents-live-urgent");
    let urgent: Vec<String> = (1..=22)
        .map(|n| {
            let agent = f.agent(n, 1, "p", "running", u32::from(n));
            f.item(n, &agent, u32::from(n));
            agent
        })
        .collect();
    f.agent(23, 1, "p", "running", 23);

    let view = f.live(20);

    assert_eq!(ids(&view.lists.agents), urgent[2..]);
    assert_eq!(view.fields.live_count, 23);
}

#[test]
fn moves_an_agent_across_the_cut_by_putting_one_dropping_the_stalest_and_counting_both() {
    let f = Fixture::new("agents-live-cross");
    let stalest = f.agent(1, 1, "p", "running", 1);
    for n in 2..=20 {
        f.agent(n, 1, "p", "running", u32::from(n));
    }
    let before = body(&f.live(20));
    let launched = f.agent(21, 1, "p", "running", 21);
    let after = body(&f.live(20));

    let ops: Vec<String> = diff(&before, &after)
        .into_iter()
        .map(|op| match op {
            ViewOp::Put { list, row } => format!("put {list} {}", row["id"].as_str().unwrap()),
            ViewOp::Drop { list, id } => format!("drop {list} {id}"),
            ViewOp::Set { field, value } => format!("set {field} {value}"),
            other => format!("{other:?}"),
        })
        .collect();

    let group = &f.live(20).lists.groups[0].id;
    assert_eq!(
        ops,
        [
            "set liveCount 21".to_owned(),
            format!("drop agents {stalest}"),
            format!("put agents {launched}"),
            format!("put groups {group}"),
        ]
    );
}

#[test]
fn says_what_a_start_not_yet_answered_is_doing_only_on_the_server_that_does_it() {
    let f = Fixture::new("agents-start-phase");
    for (n, harness, launcher, state, terminal) in [
        (1, "codex", "NULL", "starting", "creating"),
        (2, "codex", "NULL", "starting", "exited"),
        (3, "codex", "NULL", "starting", "running"),
        (4, "codex", "NULL", "running", "running"),
        (5, "claude-code", "NULL", "starting", "creating"),
        (6, "codex", "'gateway'", "starting", "creating"),
    ] {
        let agent = f.agent(n, 1, "p", state, 1);
        let shell = id("term", n);
        f.shell(n, &agent, terminal, false);
        f.sql(&format!(
            "UPDATE agent_sessions SET harness = '{harness}', launcher = {launcher},
               terminal_id = '{shell}'
               WHERE id = '{agent}'"
        ));
    }
    let phases = |agents: Option<&dyn AgentView>| -> Vec<Option<StartPhase>> {
        let args = AgentListArgs::default();
        let view = f.store.reads().agent_list(args, agents).unwrap();
        view.lists.agents.iter().map(|a| a.start_phase).collect()
    };
    let installing = Some(StartPhase::Installing);
    assert_eq!(
        [
            phases(Some(&Installing(ServerId::own(HarnessId::Codex)))),
            phases(Some(&Installing(ServerId::of(
                HarnessId::Codex,
                LauncherName::parse("gateway")
            )))),
            phases(None)
        ],
        [
            vec![installing, installing, None, None, None, None],
            vec![None, None, None, None, None, installing],
            vec![None; 6]
        ]
    );
}

#[test]
fn reads_no_more_for_an_agent_not_starting_however_long_its_history() {
    let f = Fixture::new("agents-history");
    let ran = f.agent(1, 1, "alpha", "running", 1);
    let ended = f.agent(2, 1, "alpha", "closed", 2);
    let steps = |sql: &str| {
        let mut read = f.store.db.prepare(&sql.replace("{}", "")).unwrap();
        let mut rows = read.query(()).unwrap();
        while rows.next().unwrap().is_some() {}
        drop(rows);
        read.get_status(rusqlite::StatementStatus::VmStep)
    };
    let both = || {
        [
            steps(super::AGENTS),
            steps(crate::agent_snapshot::AGENT_ROWS),
        ]
    };
    let before = both();
    for agent in [&ran, &ended] {
        f.sql(&format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
             INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
             SELECT host.id, '{}', 'agent.usage', 'agent', '{agent}', 'system', '{{}}'
               FROM host, n",
            at(3)
        ));
    }
    assert_eq!(both(), before);
}

#[test]
fn says_an_agent_is_pinned_until_it_is_unpinned_or_closed() {
    let mut f = Appended::new("agents-pinned");
    f.append(AgentChange::Launched(
        serde_json::from_str(&format!(
            r#"{{"environmentId":"{}","harness":"claude-code","project":"p","cwd":"/","terminalId":null}}"#,
            id("env", 1)
        ))
        .unwrap(),
    ));
    let mut said = vec![f.row().pinned];
    for change in [
        AgentChange::Pinned,
        AgentChange::Unpinned,
        AgentChange::Pinned,
    ] {
        f.append(change);
        said.push(f.row().pinned);
    }
    f.append(AgentChange::Closing);
    f.append(AgentChange::Closed);
    let kept: bool = f
        .store
        .db
        .query_row("SELECT pinned FROM agent_sessions", [], |row| row.get(0))
        .unwrap();
    assert_eq!((said, kept), (vec![false, true, false, true], false));
}

#[test]
fn says_an_agent_works_on_another_computer_when_its_launch_did() {
    let said = ["", r#","remote":{"folder":"/workspace/app"}"#].map(|remote| {
        let mut f = Appended::new("agents-remote");
        f.append(AgentChange::Launched(
            serde_json::from_str(&format!(
                r#"{{"environmentId":"{}","harness":"opencode","project":"p","cwd":"/","terminalId":null{remote}}}"#,
                id("env", 1)
            ))
            .unwrap(),
        ));
        f.row().remote
    });
    assert_eq!(said, [false, true]);
}

#[test]
fn reads_a_pinned_agent_before_one_that_needs_the_human_when_it_cannot_read_all() {
    let f = Fixture::new("agents-pinned-limit");
    let pinned = f.agent(1, 1, "p", "running", 1);
    let needing = f.agent(2, 1, "p", "running", 2);
    f.agent(3, 1, "p", "running", 3);
    f.item(1, &needing, 4);
    f.sql(&format!(
        "UPDATE agent_sessions SET pinned = 1 WHERE id = '{pinned}'"
    ));
    assert_eq!(ids(&f.live(1).lists.agents), std::slice::from_ref(&pinned));
    assert_eq!(ids(&f.live(2).lists.agents), [needing, pinned]);
}
