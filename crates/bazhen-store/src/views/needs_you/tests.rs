use bazhen_protocol::mail::{AttentionAction, AttentionKind};
use bazhen_protocol::views::{NeedRow, NeedsYouArgs, NeedsYouView, Tone};

use crate::testing::TempDir;
use crate::{
    AttentionKindSpec, AttentionView, OpenAttention, Segment, Store, ViewError, ViewerClass,
};

const NOTES: &[AttentionKindSpec] = &[AttentionKindSpec {
    name: "note.stale",
    label: "Stale note",
    tone: Tone::Caution,
    actions: &[AttentionAction::Reply, AttentionAction::Dismiss],
    held: false,
}];

/// Offers allow and deny for a request the harness holds, nothing for an approval or a question
/// without one, and dismiss for the rest.
struct Offers;

impl AttentionView for Offers {
    fn attention_actions(&self, item: &OpenAttention<'_>) -> Vec<AttentionAction> {
        match (item.kind, item.tool_use_id) {
            (_, Some(_)) => vec![AttentionAction::Allow, AttentionAction::Deny],
            (AttentionKind::Approval | AttentionKind::Question, None) => Vec::new(),
            _ => vec![AttentionAction::Dismiss],
        }
    }
}

fn id(prefix: &str, n: u16) -> String {
    format!("{prefix}_0190000000007000800000000000{n:04}")
}

fn at(second: u32) -> String {
    format!("2026-12-01T00:{:02}:{:02}.000Z", second / 60, second % 60)
}

/// A store opened with a layer raising `note.stale`, and one environment.
struct Fixture {
    _dir: TempDir,
    store: Store,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let store = Store::open_layered(
            &dir.db("views.db"),
            &[Segment {
                name: "notes",
                owns: &[],
                adopts: &[],
                migrations: &[],
                events: &[],
                attention: NOTES,
            }],
        )
        .unwrap();
        let fixture = Self { _dir: dir, store };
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

    /// A new event at `second`, by its id.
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

    fn agent(&self, n: u16, name: Option<&str>, state: &str) -> String {
        let agent = id("agent", n);
        let event = self.event(0);
        self.store
            .db
            .execute(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
                   created_event_id, updated_event_id)
                   VALUES (?1, ?2, 'claude-code', 'p', '/w', ?3, ?4, ?5, ?5)",
                (&agent, id("env", 1), state, name, event),
            )
            .unwrap();
        agent
    }

    /// An open item of `kind` for `agent`, opened at `second`.
    fn item(&self, n: u16, agent: &str, kind: &str, second: u32) -> String {
        self.raise(n, agent, kind, second, None, None)
    }

    fn raise(
        &self,
        n: u16,
        agent: &str,
        kind: &str,
        second: u32,
        tool_use_id: Option<&str>,
        detail: Option<&str>,
    ) -> String {
        let item = id("attn", n);
        let event = self.event(second);
        self.store
            .db
            .execute(
                "INSERT INTO attention_items (id, agent_session_id, state, summary, tool_use_id,
                   main_agent, kind, detail, created_event_id, updated_event_id)
                   VALUES (?1, ?2, 'open', ?3, ?4, 1, ?5, ?6, ?7, ?7)",
                (
                    &item,
                    agent,
                    format!("{kind} {n}"),
                    tool_use_id,
                    kind,
                    detail,
                    event,
                ),
            )
            .unwrap();
        item
    }

    fn close_item(&self, item: &str, reason: Option<&str>, second: u32) {
        let event = self.event(second);
        self.store
            .db
            .execute(
                "UPDATE attention_items SET state = 'closed', close_reason = ?2,
                   updated_event_id = ?3 WHERE id = ?1",
                (item, reason, event),
            )
            .unwrap();
    }

    fn device(&self, n: u16, name: &str) -> String {
        let device = id("dev", n);
        self.store
            .db
            .execute(
                "INSERT INTO devices (id, name, token_hash, paired_at, last_seen_at, secure)
                   VALUES (?1, ?2, ?1, ?3, ?3, 0)",
                (&device, name, at(0)),
            )
            .unwrap();
        device
    }

    /// An open notice of `kind`, about `device` when one is given, opened at `second`.
    fn notice(&self, n: u16, kind: &str, device: Option<&str>, second: u32) -> String {
        let notice = id("ntc", n);
        let event = self.event(second);
        self.store
            .db
            .execute(
                "INSERT INTO notices (id, kind, state, summary, device_id, device_name,
                   device_origin, device_address, created_event_id, updated_event_id)
                   VALUES (?1, ?2, 'open', ?3, ?4, CASE WHEN ?4 IS NULL THEN NULL ELSE 'phone' END,
                     CASE WHEN ?4 IS NULL THEN NULL ELSE 'https://h' END, NULL, ?5, ?5)",
                (&notice, kind, format!("{kind} {n}"), device, event),
            )
            .unwrap();
        notice
    }

    fn close_notice(&self, notice: &str, reason: &str, from: Option<&str>, second: u32) {
        let event = self.event(second);
        self.store
            .db
            .execute(
                "UPDATE notices SET state = 'closed', close_reason = ?2, closed_from_device = ?3,
                   updated_event_id = ?4 WHERE id = ?1",
                (notice, reason, from, event),
            )
            .unwrap();
    }

    fn view(&self, viewer: ViewerClass, closed: u32) -> Result<NeedsYouView, ViewError> {
        self.store.reads().needs_you(
            viewer,
            NeedsYouArgs { closed },
            &self.store.kinds(),
            &Offers,
        )
    }

    fn owner(&self, closed: u32) -> NeedsYouView {
        self.view(ViewerClass::Owner, closed).unwrap()
    }
}

fn ids(rows: &[NeedRow]) -> Vec<&str> {
    rows.iter().map(|row| row.id.as_str()).collect()
}

fn row<'v>(rows: &'v [NeedRow], id: &str) -> &'v NeedRow {
    rows.iter().find(|row| row.id == id).unwrap()
}

#[test]
fn puts_what_holds_an_agent_up_first_then_failures_then_the_rest_each_newest_first() {
    let f = Fixture::new("urgency");
    let agent = f.agent(1, Some("lead"), "running");
    let escalation = f.item(1, &agent, "escalation", 1);
    let approval = f.item(2, &agent, "approval", 2);
    let failed = f.item(3, &agent, "failed", 3);
    let question = f.item(4, &agent, "question", 4);
    let done = f.item(5, &agent, "task_done", 5);
    let undeliverable = f.item(6, &agent, "undeliverable", 6);
    let stuck = f.item(7, &agent, "stuck_starting", 7);
    let notice = f.notice(1, "device_paired", None, 8);
    let stale = f.item(8, &agent, "note.stale", 9);
    assert_eq!(
        ids(&f.owner(0).lists.open),
        [
            &stuck,
            &question,
            &approval,
            &undeliverable,
            &failed,
            &stale,
            &notice,
            &done,
            &escalation,
        ]
    );
}

#[test]
fn serves_the_latest_closed_newest_closed_first_as_many_as_asked_and_counts_every_closed() {
    let f = Fixture::new("closed");
    let agent = f.agent(1, Some("lead"), "running");
    let open = f.item(100, &agent, "approval", 0);
    let first = f.notice(1, "device_paired", None, 1);
    let items: Vec<String> = (1..=22)
        .map(|n| f.item(n, &agent, "failed", 1 + u32::from(n)))
        .collect();
    let second = f.notice(2, "device_paired", None, 30);
    f.close_notice(&second, "dismissed", None, 99);
    for (n, item) in items.iter().rev().enumerate() {
        f.close_item(item, Some("dismissed"), 100 + u32::try_from(n).unwrap());
    }
    f.close_notice(&first, "dismissed", None, 200);
    let mut newest_closed = vec![first.clone()];
    newest_closed.extend(items.iter().cloned());
    let (none, twenty, forty) = (f.owner(0), f.owner(20), f.owner(40));
    assert_eq!(
        (
            ids(&none.lists.closed).len(),
            ids(&twenty.lists.closed),
            ids(&forty.lists.closed).len(),
            ids(&forty.lists.closed).last().copied(),
            [none.fields.closed_count, forty.fields.closed_count],
            ids(&forty.lists.open),
        ),
        (
            0,
            newest_closed[..20].iter().map(String::as_str).collect(),
            24,
            Some(second.as_str()),
            [24, 24],
            vec![open.as_str()],
        )
    );
}

#[test]
fn shows_a_device_an_approval_as_the_owner_but_no_action_on_a_notice() {
    let f = Fixture::new("viewer");
    let agent = f.agent(1, Some("lead"), "running");
    let detail = r#"{"tool":"Bash","command":"ls","path":null,"cwd":"/w","cut":[]}"#;
    let approval = f.raise(1, &agent, "approval", 1, Some("toolu_1"), Some(detail));
    let device = f.device(1, "phone");
    let notice = f.notice(1, "device_paired", Some(&device), 2);
    let seen = |viewer| {
        let view = f.view(viewer, 0).unwrap();
        let (item, notice) = (
            row(&view.lists.open, &approval),
            row(&view.lists.open, &notice),
        );
        (
            item.actions.clone(),
            item.detail.as_ref().and_then(|d| d.command.clone()),
            notice.actions.clone(),
            notice.device.as_ref().map(|d| d.name.clone()),
        )
    };
    let both = vec![AttentionAction::Allow, AttentionAction::Deny];
    let phone = Some("phone".to_owned());
    assert_eq!(
        (seen(ViewerClass::Owner), seen(ViewerClass::Device)),
        (
            (
                both.clone(),
                Some("ls".to_owned()),
                vec![AttentionAction::Dismiss],
                phone.clone()
            ),
            (both, Some("ls".to_owned()), vec![], phone),
        )
    );
}

#[test]
fn names_and_draws_a_layer_kind_as_its_layer_declares_and_one_nobody_declares_by_its_name() {
    let f = Fixture::new("layer");
    let agent = f.agent(1, Some("lead"), "running");
    let stale = f.item(1, &agent, "note.stale", 1);
    let gone = f.item(2, &agent, "gone.kind", 2);
    let notice = f.notice(1, "later_kind", None, 3);
    let view = f.owner(0);
    let drawn = |id: &str| {
        let row = row(&view.lists.open, id);
        (row.kind.clone(), row.label.clone(), row.tone)
    };
    assert_eq!(
        [drawn(&stale), drawn(&gone), drawn(&notice)],
        [
            (
                "note.stale".to_owned(),
                "Stale note".to_owned(),
                Tone::Caution
            ),
            (
                "gone.kind".to_owned(),
                "gone.kind".to_owned(),
                Tone::Neutral
            ),
            ("later_kind".to_owned(), "Notice".to_owned(), Tone::Neutral),
        ]
    );
}

#[test]
fn labels_each_item_s_agent_by_name_with_its_short_id_once_ended_and_one_the_store_lacks() {
    let f = Fixture::new("labels");
    let live = f.agent(1, Some("lead"), "running");
    let closed = f.agent(2, Some("lead"), "closed");
    let failed = f.agent(3, Some("tester"), "failed");
    let unnamed = f.agent(4, None, "running");
    f.sql("PRAGMA foreign_keys = OFF");
    let items = [&live, &closed, &failed, &unnamed, &id("agent", 9)]
        .into_iter()
        .zip(1..)
        .map(|(agent, n)| f.item(n, agent, "escalation", u32::from(n)))
        .collect::<Vec<_>>();
    let view = f.owner(0);
    assert_eq!(
        items
            .iter()
            .map(|id| row(&view.lists.open, id).agent_label.clone().unwrap())
            .collect::<Vec<_>>(),
        [
            "lead",
            "lead (000002)",
            "tester (000003)",
            "p (000004)",
            "agent 000009"
        ]
    );
}

#[test]
fn says_how_each_closed_item_and_notice_ended_and_when() {
    let f = Fixture::new("ended");
    let agent = f.agent(1, Some("lead"), "running");
    let answered = f.item(1, &agent, "approval", 1);
    let in_tui = f.item(2, &agent, "question", 2);
    let unsaid = f.item(3, &agent, "failed", 3);
    let device = f.device(1, "phone");
    let here = f.notice(1, "device_paired", Some(&device), 4);
    let shell = f.notice(2, "other", None, 5);
    let tablet = f.device(2, "tablet");
    let revoked = f.notice(3, "device_paired", Some(&tablet), 6);
    f.close_item(&answered, Some("answered"), 10);
    f.close_item(&in_tui, Some("answered_in_tui"), 11);
    f.close_item(&unsaid, None, 12);
    f.close_notice(&here, "dismissed", None, 13);
    f.close_notice(&shell, "dismissed", Some(&device), 14);
    f.close_notice(&revoked, "revoked", None, 15);
    let view = f.owner(20);
    let ended = |id: &str| {
        let row = row(&view.lists.closed, id);
        (
            row.close_text.clone().unwrap(),
            row.closed_at.clone().unwrap(),
        )
    };
    assert_eq!(
        [&answered, &in_tui, &unsaid, &here, &shell, &revoked].map(|id| ended(id)),
        [
            ("answered here", 10),
            ("answered in the terminal", 11),
            ("closed", 12),
            ("dismissed on this machine", 13),
            ("dismissed from a paired device's shell (unverified)", 14),
            ("device revoked", 15),
        ]
        .map(|(text, second)| (text.to_owned(), at(second)))
    );
}

#[test]
fn marks_only_an_open_approval_or_question_with_nothing_to_do_here_as_answered_in_the_terminal() {
    let f = Fixture::new("terminal");
    let agent = f.agent(1, Some("lead"), "running");
    let held = f.raise(1, &agent, "approval", 1, Some("toolu_1"), None);
    let approval = f.item(2, &agent, "approval", 2);
    let question = f.item(3, &agent, "question", 3);
    let failed = f.item(4, &agent, "failed", 4);
    let closed = f.item(5, &agent, "approval", 5);
    f.close_item(&closed, Some("timed_out"), 6);
    let view = f.owner(20);
    let all: Vec<&NeedRow> = view.lists.open.iter().chain(&view.lists.closed).collect();
    let marked = |id: &str| {
        all.iter()
            .find(|row| row.id == id)
            .unwrap()
            .answers_in_terminal
    };
    assert_eq!(
        [&held, &approval, &question, &failed, &closed].map(|id| marked(id)),
        [false, true, true, false, false]
    );
}

#[test]
fn gives_each_item_its_agent_s_project_cut_to_the_row_bound_and_labels_it_by_the_cut_one() {
    let f = Fixture::new("projects");
    let named = f.agent(1, Some("lead"), "running");
    let nameless = f.agent(2, None, "running");
    let long = format!("{}e\u{301}z", "x".repeat(199));
    for (agent, project) in [(&named, "web"), (&nameless, long.as_str())] {
        f.store
            .db
            .execute(
                "UPDATE agent_sessions SET project = ?2 WHERE id = ?1",
                (agent, project),
            )
            .unwrap();
    }
    let items = [
        f.item(1, &named, "escalation", 1),
        f.item(2, &nameless, "escalation", 2),
    ];
    let view = f.owner(0);
    let cut = "x".repeat(199);
    assert_eq!(
        items
            .iter()
            .map(|id| {
                let row = row(&view.lists.open, id);
                (row.project.clone(), row.agent_label.clone())
            })
            .collect::<Vec<_>>(),
        [
            (Some("web".to_owned()), Some("lead".to_owned())),
            (Some(cut.clone()), Some(format!("{cut} (000002)"))),
        ]
    );
}

#[test]
fn calls_each_item_s_agent_beside_its_project_by_name_and_a_nameless_one_by_its_short_id() {
    let f = Fixture::new("short-labels");
    let live = f.agent(1, Some("lead"), "running");
    let closed = f.agent(2, Some("lead"), "closed");
    let unnamed = f.agent(3, None, "running");
    f.sql("PRAGMA foreign_keys = OFF");
    let items = [&live, &closed, &unnamed, &id("agent", 9)]
        .into_iter()
        .zip(1..)
        .map(|(agent, n)| f.item(n, agent, "escalation", u32::from(n)))
        .collect::<Vec<_>>();
    let notice = f.notice(5, "device_paired", None, 5);
    let view = f.owner(0);
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        items
            .iter()
            .chain([&notice])
            .map(|id| {
                let row = row(&view.lists.open, id);
                (row.agent_short_label.clone(), row.project.clone())
            })
            .collect::<Vec<_>>(),
        [
            (some("lead"), some("p")),
            (some("lead (000002)"), some("p")),
            (some("000003"), some("p")),
            (some("agent 000009"), None),
            (None, None),
        ]
    );
}
