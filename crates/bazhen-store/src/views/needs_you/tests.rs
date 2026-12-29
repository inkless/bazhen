use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::{ApprovalDetailField, AttentionAction, AttentionKind};
use bazhen_protocol::mail_events::AttentionClosedReason;
use bazhen_protocol::views::{
    AgentPlace, CLOSED_MAX, DETAIL_COMMAND_MAX_BYTES, NeedRow, NeedsYouArgs, NeedsYouView,
    OPEN_SHOWN, Tone,
};

use crate::attention::raised;
use crate::events::Writer;
use crate::testing::TempDir;
use crate::{
    AttentionKindSpec, AttentionView, NewDevice, OpenAttention, Reopening, Segment, Store,
    ViewError, Viewer, ViewerClass,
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

    fn refuses_at(&self, id: &AttentionId) -> Option<String> {
        (!id.as_str().ends_with("0002")).then(|| at(90))
    }
}

/// Tells no one that an item opened again.
const UNTOLD: fn(&Writer<'_>, &AttentionId, u64) -> rusqlite::Result<Vec<u64>> =
    |_, _, _| Ok(Vec::new());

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

    /// Has the event that closed `item` be `actor`'s, holding `payload`.
    fn closed_by(&self, item: &str, actor: &str, payload: &str) {
        self.store
            .db
            .execute(
                "UPDATE events SET actor = ?2, payload = ?3
                   WHERE id = (SELECT updated_event_id FROM attention_items WHERE id = ?1)",
                (item, actor, payload),
            )
            .unwrap();
    }

    fn device(&self, n: u16, name: &str) -> String {
        let device = id("dev", n);
        self.store
            .db
            .execute(
                "INSERT INTO devices (id, name, kind, paired_at, last_seen_at)
                   VALUES (?1, ?2, 'browser', ?3, ?3)",
                (&device, name, at(0)),
            )
            .unwrap();
        device
    }

    /// An open notice of `kind`, opened at `second`.
    fn notice(&self, n: u16, kind: &str, second: u32) -> String {
        let notice = id("ntc", n);
        let event = self.event(second);
        self.store
            .db
            .execute(
                "INSERT INTO notices (id, kind, state, summary, created_event_id, updated_event_id)
                   VALUES (?1, ?2, 'open', ?3, ?4, ?4)",
                (&notice, kind, format!("{kind} {n}"), event),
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
    let notice = f.notice(1, "program_failed", 8);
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
    let first = f.notice(1, "program_failed", 1);
    let items: Vec<String> = (1..=22)
        .map(|n| f.item(n, &agent, "failed", 1 + u32::from(n)))
        .collect();
    let second = f.notice(2, "program_failed", 30);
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
fn shows_a_device_an_approval_as_the_owner_sees_it() {
    let f = Fixture::new("viewer");
    let agent = f.agent(1, Some("lead"), "running");
    let detail = r#"{"tool":"Bash","command":"ls","path":null,"cwd":"/w","cut":[]}"#;
    let approval = f.raise(1, &agent, "approval", 1, Some("toolu_1"), Some(detail));
    let seen = |viewer| {
        let view = f.view(viewer, 0).unwrap();
        let item = row(&view.lists.open, &approval);
        (
            item.actions.clone(),
            item.detail.as_ref().and_then(|d| d.command.clone()),
        )
    };
    let whole = (
        vec![AttentionAction::Allow, AttentionAction::Deny],
        Some("ls".to_owned()),
    );
    assert_eq!(
        [seen(ViewerClass::Owner), seen(ViewerClass::Device)],
        [whole.clone(), whole]
    );
}

/// The owner is told of a pairing by the desktop, and finds the device among the paired ones.
#[test]
fn asks_nothing_of_the_owner_once_a_device_is_paired() {
    let mut f = Fixture::new("paired");
    f.store
        .pair_device(&NewDevice {
            name: "Phone".to_owned(),
            public_key: [7; 65],
            origin: "http://127.0.0.1:7900".to_owned(),
        })
        .unwrap();
    let view = f.owner(20);
    assert_eq!(
        (
            ids(&view.lists.open),
            ids(&view.lists.closed),
            view.fields.open_count
        ),
        (vec![], vec![], 0)
    );
}

#[test]
fn a_device_may_dismiss_a_plugins_notice() {
    let f = Fixture::new("plugin-notice");
    f.device(1, "phone");
    let notices = ["plugin_confirmed", "plugin_stopped", "plugin_failed"];
    let ids = [1, 2, 3].map(|n| f.notice(n, notices[n as usize - 1], 1));
    let view = f.view(ViewerClass::Device, 0).unwrap();
    let drawn = ids.map(|id| {
        let row = row(&view.lists.open, &id);
        (row.label.clone(), row.tone, row.actions.clone())
    });
    let dismiss = || vec![AttentionAction::Dismiss];
    assert_eq!(
        drawn,
        [
            ("Plugin confirmed".to_owned(), Tone::Caution, dismiss()),
            ("Plugin stopped".to_owned(), Tone::Caution, dismiss()),
            ("Plugin failed".to_owned(), Tone::Danger, dismiss()),
        ]
    );
}

#[test]
fn a_device_may_dismiss_a_programs_notice_and_a_closed_one_says_where() {
    let f = Fixture::new("program-notice");
    let device = f.device(1, "phone");
    let confirmed = f.notice(1, "program_confirmed", 1);
    let stopped = f.notice(2, "program_stopped", 2);
    let failed = f.notice(4, "program_failed", 2);
    let asked = f.notice(5, "asked_changed", 2);
    let view = f.view(ViewerClass::Device, 0).unwrap();
    let drawn = |id: &str| {
        let row = row(&view.lists.open, id);
        (row.label.clone(), row.tone, row.actions.clone())
    };
    let dismiss = vec![AttentionAction::Dismiss];
    assert_eq!(
        [
            drawn(&confirmed),
            drawn(&stopped),
            drawn(&failed),
            drawn(&asked)
        ],
        [
            (
                "Program confirmed".to_owned(),
                Tone::Caution,
                dismiss.clone()
            ),
            ("Program stopped".to_owned(), Tone::Caution, dismiss.clone()),
            ("Program failed".to_owned(), Tone::Danger, dismiss.clone()),
            ("Who is asked".to_owned(), Tone::Caution, dismiss),
        ]
    );
    f.close_notice(&confirmed, "dismissed", Some(&device), 3);
    f.store
        .db
        .execute("UPDATE notices SET closed_by = 'paired-device'", ())
        .unwrap();
    assert_eq!(
        row(&f.owner(20).lists.closed, &confirmed)
            .close_text
            .as_deref(),
        Some("dismissed on a paired device")
    );
}

#[test]
fn names_and_draws_a_layer_kind_as_its_layer_declares_and_one_nobody_declares_by_its_name() {
    let f = Fixture::new("layer");
    let agent = f.agent(1, Some("lead"), "running");
    let stale = f.item(1, &agent, "note.stale", 1);
    let gone = f.item(2, &agent, "gone.kind", 2);
    let notice = f.notice(1, "later_kind", 3);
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
fn draws_an_escalation_as_it_draws_a_question() {
    let f = Fixture::new("escalation");
    let agent = f.agent(1, Some("lead"), "running");
    let asked = f.item(1, &agent, "question", 1);
    let escalated = f.item(2, &agent, "escalation", 2);
    let view = f.owner(0);
    let drawn = |id: &str| {
        let row = row(&view.lists.open, id);
        (row.label.clone(), row.tone)
    };
    let question = ("Question".to_owned(), Tone::Attention);
    assert_eq!(
        [drawn(&asked), drawn(&escalated)],
        [question.clone(), question]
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
            "@lead",
            "@lead (000002)",
            "@tester (000003)",
            "p (000004)",
            "agent 000009"
        ]
    );
}

#[test]
fn says_when_an_open_items_answer_becomes_no_and_that_it_did_once_closed() {
    let f = Fixture::new("refuses");
    let agent = f.agent(1, Some("lead"), "running");
    let timed = f.item(1, &agent, "approval", 1);
    let untimed = f.item(2, &agent, "approval", 2);
    let open = f.owner(0).lists.open;
    f.close_item(&timed, Some("timed_out"), 10);
    let closed = f.owner(20).lists.closed;
    let said = |row: &NeedRow| {
        let NeedRow {
            refuses_at,
            close_text,
            unanswered,
            ..
        } = row.clone();
        (refuses_at, close_text, unanswered)
    };
    assert_eq!(
        [
            said(row(&open, &timed)),
            said(row(&open, &untimed)),
            said(row(&closed, &timed))
        ],
        [
            (Some(at(90)), None, false),
            (None, None, false),
            (None, Some("nobody answered: refused".to_owned()), true)
        ]
    );
}

#[test]
fn says_when_each_request_nobody_answered_became_no_among_as_many_closed_as_it_shows() {
    let f = Fixture::new("unanswered");
    let agent = f.agent(1, Some("lead"), "running");
    let closed = |n: u16, reason: &str| {
        let second = u32::from(n);
        let item = f.item(n, &agent, "approval", second);
        f.close_item(&item, Some(reason), second);
    };
    closed(1, "timed_out");
    closed(2, "answered");
    closed(3, "timed_out");
    let few = f.owner(0).fields.unanswered_at;
    for n in 4..=u16::try_from(CLOSED_MAX).unwrap() + 1 {
        closed(n, "answered");
    }
    let many = f.owner(0).fields.unanswered_at;
    assert_eq!((few, many), (vec![at(3), at(1)], vec![at(3)]));
}

#[test]
fn says_what_the_approver_answered_and_why() {
    let f = Fixture::new("approver-said");
    let agent = f.agent(1, Some("lead"), "running");
    let said = [
        (r#"{"decision":"allow","because":"it reads"}"#, "approver"),
        (r#"{"decision":"deny","because":"it wipes"}"#, "approver"),
        (r#"{"decision":"allow","because":"it reads"}"#, "user"),
    ];
    let texts = (1..).zip(said).map(|(n, (payload, actor))| {
        let item = f.item(n, &agent, "approval", 1);
        f.close_item(&item, Some("answered"), 2);
        f.closed_by(&item, actor, payload);
        row(&f.owner(20).lists.closed, &item).close_text.clone()
    });
    assert_eq!(
        texts.collect::<Vec<_>>(),
        [
            "the approver said yes: it reads",
            "the approver said no: it wipes",
            "answered here"
        ]
        .map(|text| Some(text.to_owned()))
    );
}

#[test]
fn counts_a_request_nobody_answered_however_many_the_approver_answers_after_it() {
    let f = Fixture::new("unanswered-approver");
    let agent = f.agent(1, Some("lead"), "running");
    let unanswered = f.item(1, &agent, "approval", 1);
    f.close_item(&unanswered, Some("timed_out"), 1);
    for n in 2..=u16::try_from(CLOSED_MAX).unwrap() + 1 {
        let item = f.item(n, &agent, "approval", 2);
        f.close_item(&item, Some("answered"), 2);
        f.closed_by(&item, "approver", r#"{"decision":"allow","because":"x"}"#);
    }
    assert_eq!(f.owner(0).fields.unanswered_at, [at(1)]);
}

#[test]
fn says_how_each_closed_item_and_notice_ended_and_when() {
    let f = Fixture::new("ended");
    let agent = f.agent(1, Some("lead"), "running");
    let answered = f.item(1, &agent, "approval", 1);
    let in_tui = f.item(2, &agent, "question", 2);
    let unsaid = f.item(3, &agent, "failed", 3);
    let taken_back = f.item(4, &agent, "escalation", 3);
    let gone = f.item(5, &agent, "approval", 3);
    let device = f.device(1, "phone");
    let here = f.notice(1, "program_failed", 4);
    let shell = f.notice(2, "other", 5);
    let revoked = f.notice(3, "other", 6);
    f.close_item(&answered, Some("answered"), 10);
    f.close_item(&in_tui, Some("answered_in_tui"), 11);
    f.close_item(&unsaid, None, 12);
    f.close_item(&taken_back, Some("stale"), 16);
    f.close_item(&gone, Some("stale"), 17);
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
        [
            &answered,
            &in_tui,
            &unsaid,
            &here,
            &shell,
            &revoked,
            &taken_back,
            &gone
        ]
        .map(|id| ended(id)),
        [
            ("answered here", 10),
            ("answered in the terminal", 11),
            ("closed", 12),
            ("dismissed on this machine", 13),
            ("dismissed from a paired device's shell (unverified)", 14),
            ("device revoked", 15),
            ("the agent took it back", 16),
            ("the request is gone", 17),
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
fn marks_the_items_open_and_closed_of_an_agent_on_another_computer() {
    let f = Fixture::new("remote");
    let [here, there] =
        [1, 2].map(|n| f.agent(n, Some(if n == 1 { "here" } else { "there" }), "running"));
    f.sql(&format!(
        r#"UPDATE agent_sessions SET remote = '{{"folder":"/workspace/app"}}' WHERE id = '{there}'"#
    ));
    let local = f.item(1, &here, "question", 1);
    let open = f.item(2, &there, "question", 2);
    let closed = f.item(3, &there, "question", 3);
    f.close_item(&closed, Some("answered_in_tui"), 4);
    let view = f.owner(20);
    assert_eq!(
        [
            row(&view.lists.open, &local).agent_place,
            row(&view.lists.open, &open).agent_place,
            row(&view.lists.closed, &closed).agent_place,
        ],
        [
            Some(AgentPlace::Here),
            Some(AgentPlace::Elsewhere),
            Some(AgentPlace::Elsewhere)
        ]
    );
}

#[test]
fn gives_each_item_its_agent_s_project_cut_to_the_row_bound_and_labels_it_by_the_cut_one() {
    let f = Fixture::new("projects");
    let named = f.agent(1, Some("lead"), "running");
    let nameless = f.agent(2, None, "running");
    let long = format!("{}e\u{301}z", "x".repeat(191));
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
    let cut = "x".repeat(191);
    assert_eq!(
        items
            .iter()
            .map(|id| {
                let row = row(&view.lists.open, id);
                (row.project.clone(), row.agent_label.clone())
            })
            .collect::<Vec<_>>(),
        [
            (Some("web".to_owned()), Some("@lead".to_owned())),
            (Some(cut.clone()), Some(format!("{cut} (000002)"))),
        ]
    );
}

#[test]
fn gives_an_item_of_an_agent_in_no_project_none_to_show_before_its_name() {
    let f = Fixture::new("no-project");
    let agent = f.agent(1, Some("lead"), "running");
    f.store
        .db
        .execute(
            "UPDATE agent_sessions SET project = '' WHERE id = ?1",
            [&agent],
        )
        .unwrap();
    let item = f.item(1, &agent, "escalation", 1);
    let view = f.owner(0);
    let row = row(&view.lists.open, &item);
    assert_eq!(
        (row.project.as_deref(), row.agent_short_label.as_deref()),
        (None, Some("@lead"))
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
    let notice = f.notice(5, "program_failed", 5);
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
            (some("@lead"), some("p")),
            (some("@lead (000002)"), some("p")),
            (some("000003"), some("p")),
            (some("agent 000009"), None),
            (None, None),
        ]
    );
}

#[test]
fn offers_to_open_again_only_what_was_dismissed_and_a_notice_only_to_the_owner() {
    let f = Fixture::new("reopenable");
    let agent = f.agent(1, Some("lead"), "running");
    let dismissed = f.item(1, &agent, "escalation", 1);
    let answered = f.item(2, &agent, "approval", 2);
    let replied = f.item(3, &agent, "failed", 3);
    let unsaid = f.item(4, &agent, "failed", 4);
    let open = f.item(5, &agent, "escalation", 5);
    let device = f.device(1, "phone");
    let put_away = f.notice(1, "program_failed", 6);
    let revoked = f.notice(2, "other", 7);
    f.close_item(&dismissed, Some("dismissed"), 10);
    f.close_item(&answered, Some("answered"), 11);
    f.close_item(&replied, Some("replied"), 12);
    f.close_item(&unsaid, None, 13);
    f.close_notice(&put_away, "dismissed", Some(&device), 14);
    f.close_notice(&revoked, "revoked", None, 15);
    let rows = [
        &dismissed, &answered, &replied, &unsaid, &put_away, &revoked, &open,
    ];
    let offered = |viewer: ViewerClass| {
        let view = f.view(viewer, 20).unwrap();
        let all: Vec<&NeedRow> = view.lists.open.iter().chain(&view.lists.closed).collect();
        rows.map(|id| all.iter().find(|row| row.id == *id).unwrap().reopenable)
    };
    assert_eq!(
        offered(ViewerClass::Owner),
        [true, false, false, false, true, false, false]
    );
    assert_eq!(
        offered(ViewerClass::Device),
        [true, false, false, false, false, false, false]
    );
}

#[test]
fn puts_an_item_opened_again_back_where_it_was_among_the_open_with_its_open_actions() {
    let dir = TempDir::new("reopened");
    let mut store = Store::open(&dir.db("views.db")).unwrap();
    store
        .db
        .execute_batch(&format!(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
               SELECT id, '{}', 'x', 'x', 'x', 'system', '{{}}' FROM host;
             INSERT INTO environments (id, kind, created_event_id) VALUES ('{}', 'local', 1);
             INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               created_event_id, updated_event_id)
               VALUES ('{}', '{}', 'claude-code', 'p', '/w', 'running', 1, 1);",
            at(0),
            id("env", 1),
            id("agent", 1),
            id("env", 1),
        ))
        .unwrap();
    let agent = AgentId::parse(&id("agent", 1)).unwrap();
    let raise = |store: &mut Store| {
        store
            .write(|w| w.open_attention(raised(&agent, AttentionKind::Escalation, "s", None)))
            .unwrap()
            .0
    };
    let first = raise(&mut store);
    let second = raise(&mut store);
    let third = raise(&mut store);
    store
        .write(|w| w.close_attention(&second, AttentionClosedReason::Dismissed, "user"))
        .unwrap();
    let view = |store: &Store| {
        store
            .reads()
            .needs_you(
                ViewerClass::Owner,
                NeedsYouArgs { closed: 20 },
                &store.kinds(),
                &Offers,
            )
            .unwrap()
    };
    assert_eq!(view(&store).fields.closed_count, 1);
    store
        .reopen_need(
            &Reopening {
                need: second.to_string(),
                key: "k".to_owned(),
                by: Viewer::OwnerSocket,
                from_device: None,
            },
            UNTOLD,
        )
        .unwrap();
    let reopened = view(&store);
    assert_eq!(
        (
            ids(&reopened.lists.open),
            reopened.lists.closed.len(),
            reopened.fields.closed_count
        ),
        (vec![third.as_str(), second.as_str(), first.as_str()], 0, 0)
    );
    let row = row(&reopened.lists.open, second.as_str());
    assert_eq!(
        (
            row.actions.as_slice(),
            row.reopenable,
            row.close_text.as_deref()
        ),
        (&[AttentionAction::Dismiss][..], false, None)
    );
}

#[test]
fn shows_the_most_urgent_of_too_many_open_and_counts_them_all_notices_included() {
    let f = Fixture::new("open-cap");
    let agent = f.agent(1, Some("lead"), "running");
    let approval = f.item(1, &agent, "approval", 1);
    let notice = f.notice(1, "program_failed", 2);
    let oldest = f.item(2, &agent, "escalation", 3);
    for n in 3..=OPEN_SHOWN {
        f.item(u16::try_from(n).unwrap(), &agent, "escalation", 4);
    }
    let full = f.owner(0);
    assert_eq!(full.lists.open.len(), OPEN_SHOWN);
    assert_eq!(full.fields.open_count, 51);
    let shown = ids(&full.lists.open);
    assert_eq!(
        (
            shown[0],
            shown.contains(&notice.as_str()),
            shown.contains(&oldest.as_str())
        ),
        (approval.as_str(), false, true)
    );
}

#[test]
fn names_the_items_opened_last_whether_shown_or_not_and_no_notice_or_closed_one() {
    let f = Fixture::new("openings");
    let agent = f.agent(1, Some("lead"), "running");
    for n in 1..=OPEN_SHOWN {
        f.item(u16::try_from(n).unwrap(), &agent, "approval", 1);
    }
    let last = f.item(90, &agent, "escalation", 0);
    let closed = f.item(91, &agent, "approval", 2);
    f.close_item(&closed, Some("dismissed"), 3);
    f.notice(1, "program_failed", 4);
    let opened = |item: &str| -> u64 {
        let sql = "SELECT created_event_id FROM attention_items WHERE id = ?1";
        let event: i64 = f.store.db.query_row(sql, [item], |row| row.get(0)).unwrap();
        event.try_into().unwrap()
    };
    let view = f.owner(0);
    let mut wanted: Vec<u64> = (2..=OPEN_SHOWN)
        .rev()
        .map(|n| opened(&id("attn", u16::try_from(n).unwrap())))
        .collect();
    wanted.insert(0, opened(&last));
    assert!(!ids(&view.lists.open).contains(&last.as_str()));
    assert_eq!(view.fields.openings, wanted);
    let shown = id("attn", 7);
    assert_eq!(row(&view.lists.open, &shown).opened_event, opened(&shown));
}

#[test]
fn shows_a_detail_within_its_bounds_as_it_was_asked_its_lines_kept() {
    let f = Fixture::new("detail-whole");
    let agent = f.agent(1, Some("lead"), "running");
    let command = format!("cat <<E\n\t\u{1}{}\nE", "x".repeat(4000));
    let asked = serde_json::json!({
        "tool": "Bash", "command": command, "path": "/w/a", "cwd": "/w",
        "files": null, "says": "To see", "titled": true, "cut": ["path"],
        "input": [{ "name": "env", "text": "\u{1}", "cut": false, "loosens": false }],
    });
    let item = f.raise(1, &agent, "approval", 1, None, Some(&asked.to_string()));
    let view = f.owner(0);
    let shown = serde_json::to_value(&row(&view.lists.open, &item).detail).unwrap();
    assert_eq!(shown, asked);
}

#[test]
fn cuts_each_field_of_a_detail_by_its_length_in_json_and_names_each_once() {
    let f = Fixture::new("detail-cut");
    let agent = f.agent(1, Some("lead"), "running");
    let long = "\u{1}".repeat(4096);
    let asked = serde_json::json!({
        "tool": "\"".repeat(256), "command": long, "path": long, "cwd": long, "cut": ["command"]
    });
    let item = f.raise(1, &agent, "approval", 1, None, Some(&asked.to_string()));
    let view = f.owner(0);
    let detail = row(&view.lists.open, &item).detail.clone().unwrap();
    assert_eq!(
        (
            detail.tool.len(),
            detail.command.map(|text| text.len()),
            detail.path.map(|text| text.len()),
            detail.cwd.map(|text| text.len()),
            detail.cut,
        ),
        (
            32,
            // JSON writes each of its characters as six bytes.
            Some(DETAIL_COMMAND_MAX_BYTES / 6),
            Some(42),
            Some(42),
            vec![
                ApprovalDetailField::Command,
                ApprovalDetailField::Tool,
                ApprovalDetailField::Path,
                ApprovalDetailField::Cwd,
            ],
        )
    );
}

#[test]
fn shows_a_flag_whole_beside_a_command_that_takes_all_the_room_and_marks_the_long_input_cut() {
    let f = Fixture::new("detail-input");
    let agent = f.agent(1, Some("lead"), "running");
    let mut at = 0;
    let mut shown = |command: &str| {
        at += 1;
        let given = |name: &str, text: &str, loosens: bool| serde_json::json!({ "name": name, "text": text, "cut": false, "loosens": loosens });
        let asked = serde_json::json!({
            "tool": "Bash", "command": command, "path": null, "cwd": null, "cut": [],
            "says": "\"".repeat(200),
            "input": [
                given("dangerouslyDisableSandbox", "true", true),
                given("env", &"x".repeat(3000), false),
                given("timeout", "600", false),
            ],
        });
        let item = f.raise(at, &agent, "approval", 1, None, Some(&asked.to_string()));
        let detail = row(&f.owner(0).lists.open, &item).detail.clone().unwrap();
        let input = detail
            .input
            .iter()
            .map(|given| (given.text.len(), given.cut));
        (input.collect::<Vec<_>>(), detail.cut, detail.says)
    };
    let (whole, _, says) = shown("ls");
    assert_eq!(whole, [(4, false), (3000, false), (3, false)]);
    assert_eq!(says, Some(format!("{}…", "\"".repeat(148))));
    let (tight, cut, says) = shown(&"x".repeat(DETAIL_COMMAND_MAX_BYTES));
    assert_eq!((tight[0], tight[2]), ((4, false), (3, false)));
    assert!(tight[1].1 && tight[1].0 > 200, "{tight:?}");
    let cut_both = vec![ApprovalDetailField::Command, ApprovalDetailField::Input];
    assert_eq!((cut, says), (cut_both, None));
}

#[test]
fn never_says_a_title_is_whole_where_the_row_shows_only_its_start() {
    let f = Fixture::new("titled");
    let agent = f.agent(1, Some("lead"), "running");
    let asked = serde_json::json!({
        "tool": "Bash", "command": "ls", "path": null, "cwd": null, "titled": true, "cut": [],
    });
    let titled = [1, 2].map(|n| {
        let item = f.raise(n, &agent, "approval", 1, None, Some(&asked.to_string()));
        if n == 2 {
            says(&f, &item, &"x".repeat(400));
        }
        let row = row(&f.owner(0).lists.open, &item).clone();
        (row.summary_cut, row.detail.unwrap().titled)
    });
    assert_eq!(titled, [(false, true), (true, false)]);
}

#[test]
fn shows_the_first_files_of_a_change_that_fit_each_whole_and_marks_the_rest_left_out() {
    let f = Fixture::new("detail-files");
    let agent = f.agent(1, Some("lead"), "running");
    // Each quote takes two bytes in JSON, and each name two quotes and a comma.
    let half = "\"".repeat((DETAIL_COMMAND_MAX_BYTES / 2 - 3) / 2);
    let mut at = 0;
    let mut shown = |command: Option<&str>, names: &[&str], cut: &[&str]| {
        at += 1;
        let asked = serde_json::json!({
            "tool": "fileChange", "command": command, "path": null, "cwd": null,
            "files": { "names": names, "total": 9 }, "cut": cut,
        });
        let item = f.raise(at, &agent, "approval", 1, None, Some(&asked.to_string()));
        let detail = row(&f.owner(0).lists.open, &item).detail.clone().unwrap();
        let files = detail.files.unwrap();
        let lengths: Vec<_> = files.names.iter().map(String::len).collect();
        (lengths, files.total, detail.cut)
    };
    let whole = half.len();
    let left_out = || vec![ApprovalDetailField::Files];
    assert_eq!(
        [
            shown(None, &[&half, &half], &[]),
            shown(None, &[&half, &half, "a"], &[]),
            shown(Some(&half), &[&half, &half], &[]),
            shown(None, &[&half, &format!("{half}aaa"), "a"], &["files"]),
        ],
        [
            (vec![whole, whole], Some(9), vec![]),
            (vec![whole, whole], Some(9), left_out()),
            (vec![whole], Some(9), left_out()),
            (vec![whole], Some(9), left_out()),
        ]
    );
}

#[test]
fn says_when_a_summary_is_only_its_start() {
    let f = Fixture::new("summary-cut");
    let agent = f.agent(1, Some("lead"), "running");
    let (fits, long) = (
        f.item(1, &agent, "failed", 1),
        f.item(2, &agent, "failed", 2),
    );
    for (item, length) in [(&fits, 300), (&long, 301)] {
        f.sql(&format!(
            "UPDATE attention_items SET summary = '{}' WHERE id = '{item}'",
            "s".repeat(length)
        ));
    }
    let view = f.owner(0);
    let summary = |item| {
        let row = row(&view.lists.open, item);
        (row.summary.len(), row.summary_cut)
    };
    assert_eq!(
        (summary(&fits), summary(&long)),
        ((300, false), (300, true))
    );
}

#[test]
fn drops_a_closed_items_detail_and_keeps_an_open_ones() {
    let f = Fixture::new("closed-detail");
    let agent = f.agent(1, Some("lead"), "running");
    let asked = r#"{"tool":"Bash","command":"ls","path":null,"cwd":"/w","cut":[]}"#;
    let open = f.raise(1, &agent, "approval", 1, None, Some(asked));
    let closed = f.raise(2, &agent, "approval", 2, None, Some(asked));
    f.close_item(&closed, Some("dismissed"), 3);
    let view = f.owner(20);
    assert_eq!(
        (
            row(&view.lists.open, &open).detail.is_some(),
            row(&view.lists.closed, &closed).detail.is_some()
        ),
        (true, false)
    );
}

#[test]
fn cuts_a_closed_items_summary_shorter_than_an_open_ones() {
    let f = Fixture::new("closed-summary-cut");
    let agent = f.agent(1, Some("lead"), "running");
    let items = [240, 241, 300].map(|length: u16| {
        let item = f.item(length, &agent, "failed", 1);
        f.sql(&format!(
            "UPDATE attention_items SET summary = '{}' WHERE id = '{item}'",
            "s".repeat(length.into())
        ));
        item
    });
    let [fits, long, open] = &items;
    f.close_item(fits, Some("dismissed"), 2);
    f.close_item(long, Some("dismissed"), 3);
    let view = f.owner(20);
    let summary = |rows: &[NeedRow], item: &str| {
        let row = row(rows, item);
        (row.summary.len(), row.summary_cut)
    };
    assert_eq!(
        [
            summary(&view.lists.closed, fits),
            summary(&view.lists.closed, long),
            summary(&view.lists.open, open)
        ],
        [(240, false), (240, true), (300, false)]
    );
}

/// Sets the summary of `item` to `text`.
fn says(f: &Fixture, item: &str, text: &str) {
    f.store
        .db
        .execute(
            "UPDATE attention_items SET summary = ?1 WHERE id = ?2",
            [text, item],
        )
        .unwrap();
}

#[test]
fn shows_an_open_question_of_500_characters_whole_whatever_they_are() {
    let f = Fixture::new("question-whole");
    let agent = f.agent(1, Some("lead"), "running");
    let mut at = 0;
    let mut shown = |kind: &str, text: &str| {
        at += 1;
        let item = f.item(at, &agent, kind, 1);
        says(&f, &item, text);
        let row = row(&f.owner(0).lists.open, &item).clone();
        (row.summary == text, row.summary_cut)
    };
    let longest = ["x", "\"", "界", "\u{1}"].map(|c| c.repeat(500));
    for kind in ["escalation", "question"] {
        for text in &longest {
            assert_eq!(shown(kind, text), (true, false), "{kind} {text:.3}");
        }
        assert_eq!(shown(kind, &"x".repeat(3001)), (false, true), "{kind}");
    }
    for kind in ["approval", "undeliverable"] {
        assert_eq!(shown(kind, &longest[0]), (false, true), "{kind}");
    }
}

#[test]
fn ends_a_closed_summary_before_an_address_it_would_end_within() {
    let f = Fixture::new("closed-address");
    let agent = f.agent(1, Some("lead"), "running");
    let page = "http://127.0.0.1:7900/tasks/LK-214";
    let mut at = 0;
    let mut kept = |text: &str| {
        at += 1;
        let item = f.item(at, &agent, "escalation", 1);
        says(&f, &item, text);
        f.close_item(&item, Some("replied"), 2);
        let row = row(&f.owner(20).lists.closed, &item).clone();
        assert!(row.summary_cut && text.starts_with(&row.summary), "{text}");
        row.summary.len()
    };
    let words = |length: usize| "w".repeat(length - 1) + " ";
    let ends_at = 240 - page.len();
    assert_eq!(
        [
            kept(&format!("{}{page} and more", words(230))),
            kept(&format!("{}({page}) and more", words(230))),
            // It ends where the row does.
            kept(&format!("{}{page} and more", words(ends_at))),
            kept(&format!("{}{page}", words(ends_at + 1))),
            // Nothing would be left.
            kept(&format!("{page}/{}", "x".repeat(300))),
            kept(&"界 ".repeat(100)),
        ],
        [230, 231, 240, ends_at + 1, 240, 240]
    );
}

#[test]
fn shows_what_an_open_question_offers_and_nothing_once_closed_or_where_it_does_not_read() {
    let f = Fixture::new("asks");
    let agent = f.agent(1, Some("lead"), "running");
    let asks = serde_json::json!([{
        "question": null,
        "options": [
            { "label": "Yes", "why": "it is ready", "recommended": true },
            { "label": "No", "why": null, "recommended": false },
        ],
        "many": false,
    }]);
    let offering = |n: u16, stored: &str| {
        let item = f.item(n, &agent, "escalation", 1);
        f.store
            .db
            .execute(
                "UPDATE events SET payload = json_object('asks', json(?1))
                 WHERE id = (SELECT created_event_id FROM attention_items WHERE id = ?2)",
                [stored, &item],
            )
            .unwrap();
        item
    };
    let [open, closed, odd] = [
        offering(1, &asks.to_string()),
        offering(2, &asks.to_string()),
        offering(3, r#"[{"question":null}]"#),
    ];
    let plain = f.item(4, &agent, "escalation", 1);
    f.close_item(&closed, Some("dismissed"), 2);
    let lists = f.owner(20).lists;
    let shown = |rows: &[NeedRow], id: &str| serde_json::to_value(&row(rows, id).asks).unwrap();
    assert_eq!(
        [
            shown(&lists.open, &open),
            shown(&lists.closed, &closed),
            shown(&lists.open, &odd),
            shown(&lists.open, &plain),
        ],
        [
            asks,
            serde_json::json!([]),
            serde_json::json!([]),
            serde_json::json!([])
        ]
    );
}

/// The most a body may come to: an app gets it whole as it opens the view, over a phone's link too.
const BODY_BUDGET: usize = 512 * 1024;

#[test]
fn keeps_a_body_with_both_lists_full_and_every_field_at_its_longest_within_its_budget() {
    let f = Fixture::new("largest");
    f.sql(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 9000000000000000, id, '2026-12-14T10:00:00.000Z', 'x', 'x', 'x', 'system', '{}'
             FROM host",
    );
    let agent = f.agent(1, None, "closed");
    let control = "\u{1}".repeat(4096);
    // A request is to run a command or to change files, never both.
    let names = vec!["\u{1}".repeat(20); 200];
    let details = [
        (Some(&control), None),
        (
            None,
            Some(serde_json::json!({ "names": names, "total": u64::MAX })),
        ),
    ]
    .map(|(command, files)| {
        serde_json::json!({
            "tool": control, "command": command, "path": control, "cwd": control,
            "files": files, "says": control, "cut": [],
            "input": [{ "name": "n", "text": control, "cut": false, "loosens": false }],
        })
        .to_string()
    });
    for n in 1..=200 {
        let item = f.raise(n, &agent, "approval", 1, Some("toolu_1"), Some(&details[0]));
        if n > 80 {
            f.close_item(&item, Some("timed_out"), 2);
        }
    }
    f.store
        .db
        .execute("UPDATE attention_items SET summary = ?1", [&control])
        .unwrap();
    f.store
        .db
        .execute(
            r#"UPDATE agent_sessions SET project = ?1, remote = '{"folder":"/w"}'"#,
            ["\"".repeat(4096)],
        )
        .unwrap();

    let mut most = 0;
    for detail in details {
        f.store
            .db
            .execute("UPDATE attention_items SET detail = ?1", [&detail])
            .unwrap();
        let view = f.owner(CLOSED_MAX);
        let bytes = serde_json::to_vec(&view).unwrap().len();

        let full = [
            view.lists.open.len(),
            view.lists.closed.len(),
            view.fields.unanswered_at.len(),
        ];
        assert_eq!(full, [50, 100, 100]);
        assert!(bytes <= BODY_BUDGET, "{bytes} bytes");
        most = most.max(bytes);
    }

    f.sql("UPDATE attention_items SET kind = 'escalation', detail = NULL");
    // An option is at most 200 characters, and one the inbox can print, so none is escaped longer.
    let option = serde_json::json!({
        "label": "界".repeat(80), "why": "界".repeat(118), "recommended": false
    });
    let asks = serde_json::json!([{ "question": null, "options": vec![option; 4], "many": false }]);
    f.store
        .db
        .execute(
            "UPDATE events SET payload = json_object('asks', json(?1))",
            [asks.to_string()],
        )
        .unwrap();
    let view = f.owner(CLOSED_MAX);
    let questions = serde_json::to_vec(&view).unwrap().len();
    assert_eq!(view.lists.open.len(), 50);
    assert!(
        questions < most,
        "{questions} bytes of questions, {most} of approvals"
    );
}
