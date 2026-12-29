use bazhen_core::server::ServerId;
use bazhen_protocol::agents::{
    BACKGROUND_MAX, Background, BackgroundItem, BackgroundKind, HarnessId, StartDetail, StartPhase,
};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::AttentionAction;
use bazhen_protocol::shells::{TerminalState, TuiTheme};
use bazhen_protocol::views::{
    AgentArgs, AgentPage, CARD_TEXT_MAX_BYTES, ObservedDirection, ViewBody, ViewOp, diff,
};

use super::AgentSources;
use crate::testing::{TempDir, view};
use crate::{AgentView, AttentionView, Evidence, Listener, OpenAttention, Store};

fn id(prefix: &str, n: u16) -> String {
    format!("{prefix}_0190000000007000800000000000{n:04}")
}

fn at(second: u32) -> String {
    format!("2026-12-01T00:{:02}:{:02}.000Z", second / 60, second % 60)
}

struct Plain;

impl AgentView for Fixture {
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
        self.background.clone()
    }

    /// Only Codex's starts install first.
    fn starting(&self, server: &ServerId) -> Option<StartDetail> {
        (server.harness == HarnessId::Codex).then(|| StartDetail {
            phase: StartPhase::Installing,
            doing: "unpacking it".to_owned(),
        })
    }
}

impl AttentionView for Plain {
    fn attention_actions(&self, _: &OpenAttention<'_>) -> Vec<AttentionAction> {
        vec![AttentionAction::Dismiss]
    }
}

struct Fixture {
    _dir: TempDir,
    store: Store,
    /// What each of its agents has in the background.
    background: Option<Background>,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let store = Store::open(&dir.db("agent.db")).unwrap();
        let fixture = Self {
            _dir: dir,
            store,
            background: None,
        };
        let event = fixture.event(0);
        fixture.sql(&format!(
            "INSERT INTO environments (id, kind, created_event_id)
               VALUES ('{}', 'local', {event})",
            id("env", 1)
        ));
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

    fn agent(&self, n: u16, project: &str, state: &str) -> String {
        let agent = id("agent", n);
        let event = self.event(0);
        self.store
            .db
            .execute(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
                   created_event_id, updated_event_id)
                   VALUES (?1, ?2, 'claude-code', ?3, '/w', ?4, ?5, ?6, ?6)",
                (&agent, id("env", 1), project, state, format!("a{n}"), event),
            )
            .unwrap();
        agent
    }

    fn item(&self, n: u16, agent: &str, state: &str, summary: &str) {
        let event = self.event(n.into());
        self.store
            .db
            .execute(
                "INSERT INTO attention_items (id, agent_session_id, state, summary, main_agent,
                   close_reason, created_event_id, updated_event_id)
                   VALUES (?1, ?2, ?3, ?4, 1,
                     CASE ?3 WHEN 'closed' THEN 'dismissed' END, ?5, ?5)",
                (id("attn", n), agent, state, summary, event),
            )
            .unwrap();
    }

    fn shell(&self, n: u16, agent: &str, state: &str) -> String {
        let shell = id("term", n);
        let event = self.event(0);
        self.store
            .db
            .execute(
                "INSERT INTO terminals (id, host_id, environment_id, state, generation, runtime,
                   locator, kind, cwd, linked_agent_id, created_event_id, updated_event_id)
                   SELECT ?1, id, ?2, ?3, 0, 'tmux', '{}', 'shell', '/w', ?4, ?5, ?5 FROM host",
                (&shell, id("env", 1), state, agent, event),
            )
            .unwrap();
        shell
    }

    fn message(&self, n: u16, from: &str, to: &str, summary: &str) {
        let event = self.event(n.into());
        self.store
            .db
            .execute(
                "INSERT INTO observed_messages (id, from_agent_id, to_agent_id, summary, accepted,
                   tool_use_id, created_event_id) VALUES (?1, ?2, ?3, ?4, 1, ?1, ?5)",
                (id("obs", n), from, to, summary, event),
            )
            .unwrap();
    }

    /// The page of `agent`, from a daemon whose shells report what they run.
    fn page_of(&self, agent: &str, observed: u32) -> Option<AgentPage> {
        let snapshot = crate::SnapshotView {
            shells_report: true,
            ..view()
        };
        self.store
            .reads()
            .agent(
                &AgentArgs {
                    id: AgentId::parse(agent).unwrap(),
                    observed,
                },
                AgentSources {
                    snapshot: &snapshot,
                    agents: self,
                    kinds: &self.store.kinds(),
                    attention: &Plain,
                },
            )
            .unwrap()
    }

    fn page(&self, agent: &str, observed: u32) -> AgentPage {
        self.page_of(agent, observed).unwrap()
    }
}

fn body(page: &AgentPage) -> ViewBody {
    serde_json::from_value(serde_json::to_value(page).unwrap()).unwrap()
}

#[test]
fn serves_an_ended_agent_as_it_ended_and_none_for_one_the_store_never_had() {
    let f = Fixture::new("agent-gone");
    let ended = f.agent(1, "p", "closed");

    let page = f.page(&ended, 40);

    assert_eq!(page.lists.agent[0].id.as_str(), ended);
    assert_eq!(page.lists.live[0].id.as_str(), ended);
    assert!(f.page_of(&id("agent", 2), 40).is_none());
}

#[test]
fn says_its_terminals_state_now_and_none_for_an_agent_without_one() {
    let f = Fixture::new("agent-terminal-state");
    let agent = f.agent(1, "p", "starting");
    let state = || f.page(&agent, 0).lists.agent[0].terminal_state;
    let mut states = vec![state()];
    let terminal = f.shell(1, &agent, "creating");
    f.sql(&format!(
        "UPDATE terminals SET kind = 'agent', linked_agent_id = NULL WHERE id = '{terminal}';
         UPDATE agent_sessions SET terminal_id = '{terminal}' WHERE id = '{agent}'"
    ));
    states.push(state());
    for next in ["running", "exited"] {
        f.sql(&format!(
            "UPDATE terminals SET state = '{next}' WHERE id = '{terminal}'"
        ));
        states.push(state());
    }

    assert_eq!(
        states,
        [
            None,
            Some(TerminalState::Creating),
            Some(TerminalState::Running),
            Some(TerminalState::Exited),
        ]
    );
}

#[test]
fn calls_its_launcher_what_a_row_calls_it_now() {
    let f = Fixture::new("agent-launcher");
    let lead = f.agent(1, "p", "running");
    let worker = f.agent(2, "p", "running");
    let label = || f.page(&worker, 0).lists.agent[0].launched_by_label.clone();
    let mut labels = vec![label()];
    f.sql(&format!(
        "UPDATE agent_sessions SET launched_by = '{lead}' WHERE id = '{worker}'"
    ));
    labels.push(label());
    for change in [
        "name = 'lead'".to_owned(),
        "state = 'closed'".to_owned(),
        format!("name = NULL, project = '{}'", "p".repeat(300)),
    ] {
        f.sql(&format!(
            "UPDATE agent_sessions SET {change} WHERE id = '{lead}'"
        ));
        labels.push(label());
    }

    assert_eq!(
        labels,
        [
            None,
            Some("@a1".to_owned()),
            Some("@lead".to_owned()),
            Some("@lead (000001)".to_owned()),
            Some(format!("{} (000001)", "p".repeat(192))),
        ]
    );
}

#[test]
fn says_the_size_its_launch_has_it_shortened_at_and_none_where_that_is_the_harnesss_own() {
    let f = Fixture::new("agent-compact-window");
    let agent = f.agent(1, "p", "running");
    let size = || f.page(&agent, 0).lists.agent[0].compact_window_tokens;
    let own = size();
    f.sql("UPDATE agent_sessions SET compact_window = 300000");
    assert_eq!((own, size()), (None, Some(300_000)));
}

#[test]
fn says_a_launcher_the_store_lacks_by_its_id_with_no_label() {
    let f = Fixture::new("agent-launcher-gone");
    let gone = id("agent", 9);
    let worker = f.agent(1, "p", "running");
    f.sql("PRAGMA foreign_keys = OFF");
    f.sql(&format!("UPDATE agent_sessions SET launched_by = '{gone}'"));

    let card = &f.page(&worker, 0).lists.agent[0];

    assert_eq!(
        (
            card.launched_by.as_ref().map(AgentId::as_str),
            card.launched_by_label.as_deref()
        ),
        (Some(gone.as_str()), None)
    );
}

#[test]
fn shows_the_newest_messages_either_way_as_many_as_asked_each_once_and_counts_every_one() {
    let f = Fixture::new("agent-observed");
    let one = f.agent(1, "p", "running");
    let two = f.agent(2, "p", "running");
    let gone = id("agent", 9);
    f.message(1, &one, &two, "first");
    f.message(2, &two, &one, "reply");
    f.message(3, &one, &one, "to itself");
    f.message(4, &gone, &one, "from one forgotten");
    f.message(5, &two, &gone, "not its");
    f.message(6, &one, &two, "latest");

    let page = f.page(&one, 4);

    let rows: Vec<(&str, ObservedDirection, &str, &str)> = page
        .lists
        .observed
        .iter()
        .map(|row| {
            (
                row.summary.as_str(),
                row.direction,
                row.other_id.as_str(),
                row.other_label.as_str(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("latest", ObservedDirection::Sent, two.as_str(), "@a2"),
            (
                "from one forgotten",
                ObservedDirection::Received,
                gone.as_str(),
                "000009"
            ),
            ("to itself", ObservedDirection::Sent, one.as_str(), "@a1"),
            ("reply", ObservedDirection::Received, two.as_str(), "@a2"),
        ]
    );
    assert_eq!(page.fields.observed_count, 5);
    assert_eq!(f.page(&one, 0).lists.observed, []);
    assert_eq!(f.page(&one, 100).lists.observed.len(), 5);
}

#[test]
fn lists_its_shells_not_closed_oldest_first_as_many_as_shown_and_counts_them() {
    let f = Fixture::new("agent-shells");
    let one = f.agent(1, "p", "running");
    let two = f.agent(2, "p", "running");
    f.shell(1, &one, "closed");
    f.shell(2, &two, "running");
    let shells: Vec<String> = (3..=24).map(|n| f.shell(n, &one, "running")).collect();

    let page = f.page(&one, 0);

    let listed: Vec<&str> = page
        .lists
        .shells
        .iter()
        .map(|row| row.shell.id.as_str())
        .collect();
    assert_eq!(listed, shells[..20]);
    assert_eq!(page.fields.shell_count, 22);
}

#[test]
fn calls_each_of_its_shells_agent_what_a_row_calls_it() {
    let f = Fixture::new("agent-shells-label");
    let agent = f.agent(1, "p", "closed");
    f.shell(1, &agent, "running");
    f.shell(2, &agent, "lost");

    let labels: Vec<Option<String>> = f
        .page(&agent, 0)
        .lists
        .shells
        .into_iter()
        .map(|row| row.linked_agent_label)
        .collect();

    let own = Some("@a1 (000001)".to_owned());
    assert_eq!(labels, [own.clone(), own]);
}

#[test]
fn cuts_a_shells_name_last_command_and_folders_as_a_list_row_does() {
    let f = Fixture::new("agent-shell-cut");
    let one = f.agent(1, "p", "running");
    let shell = f.shell(1, &one, "lost");
    f.store
        .db
        .execute(
            "UPDATE terminals SET last_command = ?1, name = ?2, cwd = ?3, current_cwd = ?4
               WHERE id = ?5",
            (
                format!("echo\t{}", "x".repeat(300)),
                "n".repeat(300),
                format!("/{}", "\u{1}".repeat(100)),
                format!("/{}", "\"".repeat(300)),
                &shell,
            ),
        )
        .unwrap();

    let page = f.page(&one, 0);

    let row = &page.lists.shells[0].shell;
    assert_eq!(
        row.last_command.as_deref(),
        Some(format!("echo {}", "x".repeat(187)).as_str())
    );
    assert_eq!(row.name.as_deref(), Some("n".repeat(192).as_str()));
    assert_eq!(row.cwd, format!("/{}", " ".repeat(100)));
    assert_eq!(
        row.current_cwd.as_deref(),
        Some(format!("/{}", "\"".repeat(95)).as_str())
    );
}

#[test]
fn shows_its_items_without_their_detail_which_needs_you_shows() {
    let f = Fixture::new("agent-item-detail");
    let one = f.agent(1, "p", "running");
    f.item(1, &one, "open", "s");
    f.sql(
        r#"UPDATE attention_items SET kind = 'approval',
             detail = '{"tool":"Bash","command":"ls","path":null,"cwd":"/w","cut":[]}'"#,
    );

    let page = f.page(&one, 0);

    assert_eq!(page.lists.attention.len(), 1);
    assert_eq!(page.lists.attention[0].detail, None);
}

#[test]
fn shows_its_open_items_the_newest_first_as_many_as_shown_and_counts_them() {
    let f = Fixture::new("agent-items");
    let one = f.agent(1, "p", "running");
    let two = f.agent(2, "p", "running");
    f.item(1, &one, "closed", "shut");
    f.item(2, &two, "open", "not its");
    for n in 3..=24 {
        f.item(n, &one, "open", &format!("s{n}"));
    }

    let page = f.page(&one, 0);

    let shown: Vec<&str> = page
        .lists
        .attention
        .iter()
        .map(|row| row.summary.as_str())
        .collect();
    let newest: Vec<String> = (5..=24).rev().map(|n| format!("s{n}")).collect();
    assert_eq!(shown, newest);
    assert_eq!(page.fields.attention_count, 22);
}

#[test]
fn cuts_its_project_and_notes_line_as_json_writes_them_each_control_character_a_space() {
    let f = Fixture::new("agent-card-cut");
    let one = f.agent(1, &format!("a\u{7}{}", "\"".repeat(600)), "running");
    let event = f.event(0);
    let task = id("task", 1);
    f.store
        .db
        .execute(
            "INSERT INTO agent_notes (event_id, agent_session_id, about, text, at)
               SELECT ?1, ?3, ?2, ?4, ts FROM events WHERE id = ?1",
            (
                event,
                &task,
                &one,
                format!("e{}", "\u{301}".repeat(9)).repeat(600),
            ),
        )
        .unwrap();

    let card = &f.page(&one, 0).lists.agent[0];

    assert_eq!(card.project, format!("a {}", "\"".repeat(511)));
    let marked = format!("e{}", "\u{301}".repeat(9));
    assert_eq!(
        card.headline.as_ref().unwrap().text,
        marked.repeat(CARD_TEXT_MAX_BYTES / marked.len())
    );
}

#[test]
fn an_activity_change_puts_only_the_agents_live_row() {
    let f = Fixture::new("agent-live");
    let one = f.agent(1, "p", "running");
    let before = body(&f.page(&one, 40));
    let event = f.event(3);
    f.store
        .db
        .execute(
            "INSERT INTO activity_latest (agent_session_id, activity, updated_event_id)
               VALUES (?1, ?2, ?3)",
            (
                &one,
                format!(
                    r#"{{"value":"working","source":"native","confidence":1,"observedAt":"{}","detail":"Read","resetsAt":null}}"#,
                    at(3)
                ),
                event,
            ),
        )
        .unwrap();

    let after = body(&f.page(&one, 40));

    let put: Vec<String> = diff(&before, &after)
        .into_iter()
        .map(|op| match op {
            ViewOp::Put { list, .. } => list,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(put, ["live"]);
}

/// `count` shells left running, each with `text` as its title and its command.
fn shells(count: usize, text: &str) -> Background {
    let shell = |n| BackgroundItem {
        id: format!("b{n}"),
        kind: BackgroundKind::Shell,
        title: Some(text.to_owned()),
        command: Some(text.to_owned()),
        next_at: None,
        repeats: false,
    };
    Background {
        items: (0..count).map(shell).collect(),
        as_of: Some(at(1)),
        live: false,
    }
}

#[test]
fn shows_what_a_running_agent_has_in_the_background_each_text_cut_and_nothing_once_it_has_exited() {
    let mut f = Fixture::new("agent-background");
    let running = f.agent(1, "p", "running");
    let exited = f.agent(2, "p", "exited");
    let of = |f: &Fixture, agent: &str| f.page(agent, 0).lists.live.remove(0).background;
    let none = of(&f, &running);
    f.background = Some(shells(1, "make\ntest"));
    let short = of(&f, &running);
    f.background = Some(shells(1, &"m".repeat(2 * CARD_TEXT_MAX_BYTES)));
    let long = of(&f, &running);
    assert_eq!(
        [none, short, long, of(&f, &exited)],
        [
            None,
            Some(shells(1, "make\ntest")),
            Some(shells(1, &"m".repeat(CARD_TEXT_MAX_BYTES))),
            None,
        ]
    );
}

/// What the defaults show of an agent at work: a few shells and items, and messages of the
/// length agents send.
const BODY_BUDGET: usize = 64 << 10;

const BODY_SERVED_MAX: usize = 1 << 20;

#[test]
fn keeps_a_body_of_the_defaults_within_its_budget_however_much_the_agent_has_done() {
    let f = Fixture::new("agent-budget");
    let one = f.agent(1, "p", "running");
    let two = f.agent(2, "p", "running");
    for n in 1..=500 {
        let (from, to) = if n % 2 == 0 {
            (&one, &two)
        } else {
            (&two, &one)
        };
        f.message(n, from, to, &"m".repeat(120));
    }
    for n in 1..=50 {
        f.item(n, &one, "open", &"s".repeat(120));
        f.shell(n, &one, "running");
    }

    let page = f.page(&one, bazhen_protocol::views::OBSERVED_SHOWN);

    let bytes = serde_json::to_vec(&page).unwrap().len();
    assert!(bytes <= BODY_BUDGET, "{bytes}");
}

#[test]
fn keeps_a_body_with_every_list_full_and_every_field_at_its_longest_under_half_what_is_served() {
    let mut f = Fixture::new("agent-largest");
    let control = "\u{1}";
    let quotes = "\"".repeat(2000);
    f.background = Some(shells(BACKGROUND_MAX, &quotes));
    let one = f.agent(1, &quotes, "running");
    let other = f.agent(2, &quotes, "running");
    f.store
        .db
        .execute(
            "UPDATE agent_sessions SET cwd = ?1, external_ref = ?2, launched_by = ?3",
            [
                control.repeat(bazhen_protocol::agents::CWD_MAX_BYTES),
                serde_json::json!({
                    "environmentId": id("env", 1),
                    "kind": bazhen_protocol::agents::ExternalRefKind::ClaudeSession,
                    "id": "\"".repeat(600_000),
                })
                .to_string(),
                other.clone(),
            ],
        )
        .unwrap();
    let event = f.event(0);
    let task = id("task", 1);
    f.store
        .db
        .execute(
            "INSERT INTO agent_notes (event_id, agent_session_id, about, text, at)
               SELECT ?1, ?3, ?2, ?4, ts FROM events WHERE id = ?1",
            (event, &task, &one, control.repeat(2000)),
        )
        .unwrap();
    for n in 1..=250 {
        f.message(n, &one, &other, &control.repeat(480));
    }
    let detail = serde_json::json!({
        "tool": control.repeat(4096),
        "command": control.repeat(4096),
        "path": control.repeat(4096),
        "cwd": control.repeat(4096),
        "cut": []
    });
    for n in 1..=30 {
        f.item(n, &one, "open", &control.repeat(500));
        let shell = f.shell(n, &one, "lost");
        f.store
            .db
            .execute(
                "UPDATE terminals SET last_command = ?1, name = ?1, cwd = ?2, current_cwd = ?2,
                   foreground = ?3 WHERE id = ?4",
                (
                    &quotes,
                    control.repeat(bazhen_protocol::agents::CWD_MAX_BYTES),
                    serde_json::json!({
                        "command": control.repeat(200),
                        "since": "2026-12-01T00:00:00.000Z"
                    })
                    .to_string(),
                    &shell,
                ),
            )
            .unwrap();
    }
    f.store
        .db
        .execute(
            "UPDATE attention_items SET kind = 'approval', detail = ?1",
            [detail.to_string()],
        )
        .unwrap();

    let page = f.page(&one, 100);

    assert_eq!(
        (
            page.lists.observed.len(),
            page.lists.attention.len(),
            page.lists.shells.len()
        ),
        (100, 20, 20)
    );
    let bytes = serde_json::to_vec(&page).unwrap().len();
    let lists = serde_json::to_value(&page.lists).unwrap();
    let each: Vec<(&String, usize)> = lists
        .as_object()
        .unwrap()
        .iter()
        .map(|(list, rows)| (list, rows.to_string().len()))
        .collect();
    assert!(bytes < BODY_SERVED_MAX / 2, "{bytes}: {each:?}");
}

#[test]
fn says_what_a_start_is_doing_in_its_harnesss_words_until_its_terminal_runs() {
    let f = Fixture::new("agent-starting");
    let said = [
        (1, "codex", "creating"),
        (2, "codex", "running"),
        (3, "claude-code", "creating"),
    ]
    .map(|(n, harness, terminal)| {
        let agent = f.agent(n, "p", "starting");
        let own = f.shell(n, &agent, terminal);
        f.sql(&format!(
            "UPDATE agent_sessions SET harness = '{harness}', terminal_id = '{own}'
               WHERE id = '{agent}'"
        ));
        let page = f.page_of(&agent, 0).unwrap();
        page.lists.agent[0]
            .starting
            .as_ref()
            .map(|s| s.doing.clone())
    });
    assert_eq!(said, [Some("unpacking it".to_owned()), None, None]);
}

#[test]
fn finds_the_messages_before_an_event_by_an_index_from_there_on() {
    let f = Fixture::new("agent-observed-before");
    let plan: Vec<String> = f
        .store
        .db
        .prepare(&format!("EXPLAIN QUERY PLAN {}", super::OBSERVED_BEFORE))
        .unwrap()
        .query_map((id("agent", 1), 40, 9), |row| row.get(3))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut ways: Vec<_> = plan
        .iter()
        .filter(|step| step.contains("observed_messages"))
        .collect();
    ways.sort_unstable();
    assert_eq!(
        ways,
        [
            "SEARCH observed_messages USING INDEX observed_messages_from \
             (from_agent_id=? AND created_event_id<?)",
            "SEARCH observed_messages USING INDEX observed_messages_to \
             (to_agent_id=? AND created_event_id<?)",
        ],
        "{plan:?}"
    );
}
