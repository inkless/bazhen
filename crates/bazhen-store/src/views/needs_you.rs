//! `needs_you`: the open items and notices for the human, the most urgent first, as many as
//! [`OPEN_SHOWN`], with how many there are in all, and the latest closed ones, as many as the app
//! asks: a step of 20 up to 100, which the protocol holds args to.

use std::cmp::Reverse;

use bazhen_core::text::{fit_inputs, inputs_width};
use bazhen_protocol::approver::APPROVER;
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::{
    ApprovalDetail, ApprovalDetailField, ApprovalFiles, AttentionAction, AttentionCloseReason,
    AttentionKind,
};
use bazhen_protocol::mail_events::{ApprovalDecision, AttentionAnswered};
use bazhen_protocol::notices::{
    ASKED_CHANGED, NoticeCloseReason, NoticeCloser, PLUGIN_CONFIRMED, PLUGIN_FAILED,
    PLUGIN_STOPPED, PROGRAM_CONFIRMED, PROGRAM_FAILED, PROGRAM_STOPPED,
};
use bazhen_protocol::views::{
    AgentPlace, CLOSED_MAX, CLOSED_SUMMARY_MAX_BYTES, DETAIL_COMMAND_MAX_BYTES,
    DETAIL_INPUT_MIN_BYTES, DETAIL_PATH_MAX_BYTES, DETAIL_SAYS_MAX_BYTES, DETAIL_TOOL_MAX_BYTES,
    NEED_QUESTION_MAX_BYTES, NEED_SUMMARY_MAX_BYTES, NeedRow, NeedSource, NeedsYouArgs,
    NeedsYouFields, NeedsYouLists, NeedsYouView, OPEN_SHOWN, ROW_TEXT_MAX_BYTES, Tone, agent_label,
    agent_short_label, short_id,
};

use super::{ViewError, ViewerClass, cut, cut_exact, json_bytes};
use crate::agent_snapshot::{kept_asks, kept_detail};
use crate::agents::{ENDED, word};
use crate::events::{Kinds, Reads};
use crate::{AttentionView, OpenAttention, needs};

/// How soon a kind wants the human: an approval, a question and a harness that hasn't come up
/// hold an agent up, so they come first; then failures; then the rest, notices among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Urgency {
    HoldsUp,
    Failed,
    Rest,
}

/// Every open item, and the latest closed, as many as asked, each with its agent: by an index on
/// state and the event that last changed it, not by reading every item there has been.
/// What each item row reads, as [`ITEM_NEEDS`] does, before the rows it is of.
const ITEM_COLUMNS: &str = "SELECT i.id, i.agent_session_id, i.state, i.close_reason,
     i.summary, i.kind, i.task_id, i.message_id, i.tool_use_id, i.main_agent = 1, i.detail,
     opened.ts, i.created_event_id, shut.ts, i.updated_event_id, a.state, a.name, a.project,
     CASE shut.actor WHEN 'approver' THEN shut.payload END,
     CASE i.state WHEN 'open' THEN json_extract(opened.payload, '$.asks') END,
     a.remote IS NOT NULL
   FROM attention_items i JOIN events opened ON opened.id = i.created_event_id
     JOIN events shut ON shut.id = i.updated_event_id
     LEFT JOIN agent_sessions a ON a.id = i.agent_session_id
   ";

/// Agent `?1`'s open items.
const AGENT_OPEN: &str = "WHERE i.agent_session_id = ?1 AND i.state = 'open'";

pub(crate) const ITEM_NEEDS: &str = "SELECT i.id, i.agent_session_id, i.state, i.close_reason,
     i.summary, i.kind, i.task_id, i.message_id, i.tool_use_id, i.main_agent = 1, i.detail,
     opened.ts, i.created_event_id, shut.ts, i.updated_event_id, a.state, a.name, a.project,
     CASE shut.actor WHEN 'approver' THEN shut.payload END,
     CASE i.state WHEN 'open' THEN json_extract(opened.payload, '$.asks') END,
     a.remote IS NOT NULL
   FROM attention_items i JOIN events opened ON opened.id = i.created_event_id
     JOIN events shut ON shut.id = i.updated_event_id
     LEFT JOIN agent_sessions a ON a.id = i.agent_session_id
   WHERE i.state = 'open' OR i.id IN (
     SELECT id FROM attention_items WHERE state = 'closed'
     ORDER BY updated_event_id DESC LIMIT ?)";

/// A row and what it is ordered by: its urgency and the event that opened it, while it is open;
/// the event that closed it, once closed.
struct Need {
    urgency: Urgency,
    event: i64,
    row: NeedRow,
}

impl Reads<'_> {
    /// The `needs_you` view as `viewer` is shown it. The kinds of item layers raise are named
    /// and drawn as `kinds` declares them, and what can be done about an open item is `view`'s
    /// to say.
    ///
    /// # Errors
    ///
    /// A stored row that doesn't read as the protocol's.
    pub fn needs_you(
        self,
        viewer: ViewerClass,
        args: NeedsYouArgs,
        kinds: &Kinds,
        view: &dyn AttentionView,
    ) -> Result<NeedsYouView, ViewError> {
        let closed = args.closed;
        let mut open = Vec::new();
        let mut shut = Vec::new();
        for need in self
            .attention_needs(closed, kinds, view)?
            .into_iter()
            .chain(self.notice_needs(viewer, closed)?)
        {
            if need.row.closed_at.is_none() {
                open.push(need);
            } else {
                shut.push(need);
            }
        }
        open.sort_by_key(|need| (need.urgency, Reverse(need.event)));
        let open_count = open.len();
        let mut openings: Vec<u64> = open
            .iter()
            .filter(|need| need.row.source == NeedSource::Attention)
            .map(|need| need.row.opened_event)
            .collect();
        openings.sort_unstable_by_key(|event| Reverse(*event));
        openings.truncate(OPEN_SHOWN);
        open.truncate(OPEN_SHOWN);
        shut.sort_by_key(|need| Reverse(need.event));
        shut.truncate(usize::try_from(closed).unwrap_or(usize::MAX));
        let closed_count: i64 = self.0.query_row(
            "SELECT (SELECT count(*) FROM attention_items WHERE state = 'closed')
               + (SELECT count(*) FROM notices WHERE state = 'closed')",
            (),
            |row| row.get(0),
        )?;
        let mut unanswered = self.0.prepare(
            "SELECT shut.ts FROM (
               SELECT close_reason, updated_event_id, ts
               FROM attention_items JOIN events ON events.id = updated_event_id
               WHERE state = 'closed' AND actor != ?2
               ORDER BY updated_event_id DESC LIMIT ?1) shut
             WHERE close_reason = 'timed_out' ORDER BY updated_event_id DESC",
        )?;
        let unanswered_at = unanswered
            .query_map((CLOSED_MAX, APPROVER), |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(NeedsYouView {
            fields: NeedsYouFields {
                unanswered_at,
                approver_on: self.approver_on()?,
                // The rules are a file: the daemon says who it is.
                approver_by: None,
                approver_harness: None,
                approver_problem: None,
                approver_file: None,
                // As is the folder it serves.
                files_folder: None,
                open_count: u64::try_from(open_count).unwrap_or(u64::MAX),
                openings,
                closed_count: u64::try_from(closed_count).unwrap_or(0),
            },
            lists: NeedsYouLists {
                open: open.into_iter().map(|need| need.row).collect(),
                closed: shut.into_iter().map(|need| need.row).collect(),
            },
        })
    }

    /// Every open item, and the latest `closed` closed.
    fn attention_needs(
        self,
        closed: u32,
        kinds: &Kinds,
        view: &dyn AttentionView,
    ) -> Result<Vec<Need>, ViewError> {
        self.item_needs(ITEM_NEEDS, [closed], kinds, view)
    }

    /// The open items of `agent`, the most urgent first, and as many as the store holds.
    pub(crate) fn agent_needs(
        self,
        agent: &str,
        kinds: &Kinds,
        view: &dyn AttentionView,
    ) -> Result<Vec<NeedRow>, ViewError> {
        let mut open =
            self.item_needs(&format!("{ITEM_COLUMNS}{AGENT_OPEN}"), [agent], kinds, view)?;
        open.sort_by_key(|need| (need.urgency, Reverse(need.event)));
        Ok(open.into_iter().map(|need| need.row).collect())
    }

    fn item_needs(
        self,
        sql: &str,
        params: impl rusqlite::Params,
        kinds: &Kinds,
        view: &dyn AttentionView,
    ) -> Result<Vec<Need>, ViewError> {
        let mut statement = self.0.prepare(sql)?;
        let rows = statement
            .query_map(params, |row| {
                Ok(ItemRow {
                    id: row.get(0)?,
                    agent_id: row.get(1)?,
                    open: row.get::<_, String>(2)? == "open",
                    close_reason: row.get(3)?,
                    summary: row.get(4)?,
                    kind: row.get(5)?,
                    task_id: row.get(6)?,
                    message_id: row.get(7)?,
                    tool_use_id: row.get(8)?,
                    main_agent: row.get(9)?,
                    detail: row.get(10)?,
                    opened_at: row.get(11)?,
                    opened_event: row.get(12)?,
                    closed_at: row.get(13)?,
                    closed_event: row.get(14)?,
                    agent: match row.get::<_, Option<String>>(15)? {
                        Some(state) => Some(KnownAgent {
                            name: row.get::<_, Option<String>>(16)?.unwrap_or_default(),
                            project: row.get(17)?,
                            ended: ENDED.contains(&state.as_str()),
                        }),
                        None => None,
                    },
                    agent_state: row.get(15)?,
                    approver_said: row.get(18)?,
                    asks: row.get(19)?,
                    remote: row.get(20)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|row| item_need(row, kinds, view))
            .collect()
    }

    /// Every open notice, and the latest `closed` closed.
    fn notice_needs(self, viewer: ViewerClass, closed: u32) -> Result<Vec<Need>, ViewError> {
        let mut statement = self.0.prepare(
            "SELECT n.id, n.kind, n.state, n.close_reason, n.summary, opened.ts,
               n.created_event_id, shut.ts, n.updated_event_id,
               n.closed_from_device IS NOT NULL, n.closed_by
             FROM notices n JOIN events opened ON opened.id = n.created_event_id
               JOIN events shut ON shut.id = n.updated_event_id
             WHERE n.state = 'open' OR n.id IN (
               SELECT id FROM notices WHERE state = 'closed'
               ORDER BY updated_event_id DESC LIMIT ?)",
        )?;
        let rows = statement
            .query_map([closed], |row| {
                Ok(NoticeRow {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    open: row.get::<_, String>(2)? == "open",
                    close_reason: row.get(3)?,
                    summary: row.get(4)?,
                    opened_at: row.get(5)?,
                    opened_event: row.get(6)?,
                    closed_at: row.get(7)?,
                    closed_event: row.get(8)?,
                    from_a_shell: row.get(9)?,
                    closed_by: row.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|row| notice_need(row, viewer))
            .collect()
    }
}

/// An item's row, with its agent's.
struct ItemRow {
    id: String,
    agent_id: String,
    open: bool,
    close_reason: Option<String>,
    summary: String,
    kind: String,
    task_id: Option<String>,
    message_id: Option<String>,
    tool_use_id: Option<String>,
    main_agent: bool,
    detail: Option<String>,
    opened_at: String,
    opened_event: i64,
    closed_at: String,
    closed_event: i64,
    agent_state: Option<String>,
    /// None for an agent the store no longer has.
    agent: Option<KnownAgent>,
    /// The answer's payload, where the approver gave it.
    approver_said: Option<String>,
    /// What an open item offers to pick from, as the event that opened it has it.
    asks: Option<String>,
    remote: bool,
}

/// An item's agent, as the store has it.
struct KnownAgent {
    name: String,
    project: String,
    ended: bool,
}

fn item_need(row: ItemRow, kinds: &Kinds, view: &dyn AttentionView) -> Result<Need, ViewError> {
    let id: AttentionId = word(row.id)?;
    let agent_id: AgentId = word(row.agent_id)?;
    let kind: AttentionKind = word(row.kind.clone())?;
    let (urgency, label, tone) = item_kind(&kind, kinds);
    let actions = if row.open {
        view.attention_actions(&OpenAttention {
            id: &id,
            agent_id: &agent_id,
            kind: &kind,
            tool_use_id: row.tool_use_id.as_deref(),
            main_agent: row.main_agent,
            message_id: row.message_id.as_deref(),
            task_id: row.task_id.as_deref(),
            agent_state: row.agent_state.as_deref(),
        })
    } else {
        Vec::new()
    };
    let id_text = agent_id.as_str();
    let (agent_label, agent_short_label, project) = match row.agent {
        Some(agent) => {
            let project = cut(&agent.project, ROW_TEXT_MAX_BYTES);
            (
                agent_label(id_text, &agent.name, &project, agent.ended),
                agent_short_label(id_text, &agent.name, agent.ended),
                Some(project).filter(|project| !project.is_empty()),
            )
        }
        None => (unknown_agent(id_text), unknown_agent(id_text), None),
    };
    let reason = row
        .close_reason
        .map(word::<AttentionCloseReason>)
        .transpose()?;
    let asks = matches!(kind, AttentionKind::Question | AttentionKind::Escalation);
    let (summary, summary_cut) = summary_of(row.summary, row.open, asks);
    let close_text = (!row.open).then(|| {
        approver_said(row.approver_said.as_deref()).unwrap_or_else(|| {
            reason
                .map_or("closed", |why| item_closed(&kind, why))
                .to_owned()
        })
    });
    Ok(Need {
        urgency,
        event: if row.open {
            row.opened_event
        } else {
            row.closed_event
        },
        row: NeedRow {
            answers_in_terminal: row.open
                && matches!(kind, AttentionKind::Approval | AttentionKind::Question)
                && actions.is_empty(),
            refuses_at: row.open.then(|| view.refuses_at(&id)).flatten(),
            unanswered: !row.open && matches!(reason, Some(AttentionCloseReason::TimedOut)),
            id: id.as_str().to_owned(),
            source: NeedSource::Attention,
            kind: row.kind,
            label: label.to_owned(),
            tone,
            agent_id: Some(agent_id),
            agent_place: Some(if row.remote {
                AgentPlace::Elsewhere
            } else {
                AgentPlace::Here
            }),
            agent_label: Some(agent_label),
            agent_short_label: Some(agent_short_label),
            project,
            summary,
            summary_cut,
            opened_event: u64::try_from(row.opened_event).unwrap_or(0),
            opened_at: row.opened_at,
            closed_at: (!row.open).then_some(row.closed_at),
            close_text,
            actions,
            reopenable: !row.open && needs::attention_reopens(reason),
            detail: row
                .open
                .then(|| kept_detail(row.detail.as_deref()))
                .flatten()
                .map(shown_detail)
                .map(|detail| ApprovalDetail {
                    titled: detail.titled && !summary_cut,
                    ..detail
                }),
            asks: kept_asks(row.asks.as_deref()),
        },
    })
}

/// `text` as the summary of a row, one that `asks` the human something or not, and whether it is
/// only the start of it.
fn summary_of(text: String, open: bool, asks: bool) -> (String, bool) {
    let max = match (open, asks) {
        (true, true) => NEED_QUESTION_MAX_BYTES,
        (true, false) => NEED_SUMMARY_MAX_BYTES,
        (false, _) => CLOSED_SUMMARY_MAX_BYTES,
    };
    match cut_exact(&text, max) {
        Some(start) if open => (start.to_owned(), true),
        Some(start) => (before_split_address(&text, start).to_owned(), true),
        None => (text, false),
    }
}

/// `start`, a start of `text`, without the address it ends within, if it does: half of one leads
/// elsewhere. One that `start` begins with stays, as nothing would be left.
fn before_split_address<'t>(text: &'t str, start: &'t str) -> &'t str {
    let word = start
        .rfind(char::is_whitespace)
        .map_or(0, |at| start.ceil_char_boundary(at + 1));
    let Some(rest) = text.get(word..) else {
        return start;
    };
    let whole = rest.split(char::is_whitespace).next().unwrap_or(rest);
    if word + whole.len() <= start.len() {
        return start;
    }
    let address = ["http://", "https://"]
        .iter()
        .flat_map(|scheme| whole.match_indices(scheme))
        .map(|(at, _)| word + at)
        .filter(|&at| at < start.len())
        .max();
    match address.and_then(|at| start.get(..at)) {
        Some(before) if !before.trim().is_empty() => before,
        _ => start,
    }
}

/// `detail` with each field cut to what a row shows of it, and named in `cut` if it was.
fn shown_detail(mut detail: ApprovalDetail) -> ApprovalDetail {
    let ApprovalDetail {
        tool,
        command,
        path,
        cwd,
        files,
        input,
        says,
        titled: _,
        cut,
    } = &mut detail;
    let kept_for_input = inputs_width(input, json_bytes).min(DETAIL_INPUT_MIN_BYTES);
    let most = DETAIL_COMMAND_MAX_BYTES - kept_for_input;
    let fields = [
        (Some(tool), DETAIL_TOOL_MAX_BYTES, ApprovalDetailField::Tool),
        (command.as_mut(), most, ApprovalDetailField::Command),
        (
            path.as_mut(),
            DETAIL_PATH_MAX_BYTES,
            ApprovalDetailField::Path,
        ),
        (
            cwd.as_mut(),
            DETAIL_PATH_MAX_BYTES,
            ApprovalDetailField::Cwd,
        ),
    ];
    for (text, max, field) in fields {
        let Some(text) = text else { continue };
        let Some(kept) = cut_exact(text, max).map(str::len) else {
            continue;
        };
        text.truncate(kept);
        if !cut.contains(&field) {
            cut.push(field);
        }
    }
    if let Some(files) = files
        && leaves_files_out(files, command.as_deref(), most)
        && !cut.contains(&ApprovalDetailField::Files)
    {
        cut.push(ApprovalDetailField::Files);
    }
    let names = files.iter().flat_map(|files| &files.names);
    let taken = written(command.as_deref().unwrap_or_default())
        + names.map(|name| name_written(name)).sum::<usize>();
    let left = DETAIL_COMMAND_MAX_BYTES.saturating_sub(taken);
    if fit_inputs(input, left, json_bytes) && !cut.contains(&ApprovalDetailField::Input) {
        cut.push(ApprovalDetailField::Input);
    }
    let left = left.saturating_sub(inputs_width(input, json_bytes));
    *says = says.take().and_then(|words| fitted(words, left));
    detail
}

/// `words` of an agent's own, cut to `left` and to their most; none where that leaves nothing.
fn fitted(mut words: String, left: usize) -> Option<String> {
    let most = left.min(DETAIL_SAYS_MAX_BYTES);
    if let Some(kept) = cut_exact(&words, most).map(str::len) {
        let kept = cut_exact(&words, most.saturating_sub('…'.len_utf8())).map_or(kept, str::len);
        words.truncate(kept);
        if words.is_empty() {
            return None;
        }
        words.push('…');
    }
    Some(words)
}

/// How many bytes JSON writes `text` as, but for its quotes.
fn written(text: &str) -> usize {
    text.chars().map(json_bytes).sum()
}

/// How many bytes JSON writes a file's `name` as in a list, with its quotes and comma.
fn name_written(name: &str) -> usize {
    written(name) + 3
}

/// Keeps the first of `files` that fit together in what `command` leaves of `room`, each whole;
/// whether that leaves any out.
fn leaves_files_out(files: &mut ApprovalFiles, command: Option<&str>, room: usize) -> bool {
    let mut room = room.saturating_sub(command.map_or(0, written));
    let fits = files.names.iter().map_while(|name| {
        room = room.checked_sub(name_written(name))?;
        Some(())
    });
    let (fits, all) = (fits.count(), files.names.len());
    files.names.truncate(fits);
    fits < all
}

/// What a screen calls an agent the store no longer has.
fn unknown_agent(id: &str) -> String {
    format!("agent {}", short_id(id))
}

/// How soon a kind of item wants the human, what a screen calls it and how it draws it: a core
/// kind's from this build, a layer's as the layer declares it, and one neither knows by its name.
fn item_kind<'k>(kind: &'k AttentionKind, kinds: &Kinds) -> (Urgency, &'k str, Tone) {
    match kind {
        AttentionKind::Approval => (Urgency::HoldsUp, "Approval", Tone::Attention),
        AttentionKind::Question => (Urgency::HoldsUp, "Question", Tone::Attention),
        AttentionKind::StuckStarting => (Urgency::HoldsUp, "Not started", Tone::Caution),
        AttentionKind::Failed => (Urgency::Failed, "Failed", Tone::Danger),
        AttentionKind::Undeliverable => (Urgency::Failed, "Not delivered", Tone::Danger),
        AttentionKind::Escalation => (Urgency::Rest, "Question", Tone::Attention),
        AttentionKind::TaskDone => (Urgency::Rest, "Task done", Tone::Neutral),
        AttentionKind::Unknown(name) => match kinds.attention(name) {
            Some(spec) => (Urgency::Rest, spec.label, spec.tone),
            None => (Urgency::Rest, name, Tone::Neutral),
        },
    }
}

/// What the approver answered and why, from its answer's payload; none where it gave none.
fn approver_said(payload: Option<&str>) -> Option<String> {
    let answered: AttentionAnswered = serde_json::from_str(payload?).ok()?;
    let said = match answered.decision {
        ApprovalDecision::Allow => "yes",
        ApprovalDecision::Deny => "no",
    };
    Some(format!("the approver said {said}: {}", answered.because?))
}

/// Why a closed item ended, as a screen says it.
fn item_closed(kind: &AttentionKind, reason: AttentionCloseReason) -> &'static str {
    match reason {
        AttentionCloseReason::Stale if *kind == AttentionKind::Escalation => {
            "the agent took it back"
        }
        AttentionCloseReason::Answered => "answered here",
        AttentionCloseReason::AnsweredInTui => "answered in the terminal",
        AttentionCloseReason::TimedOut => "nobody answered: refused",
        AttentionCloseReason::Superseded => "no longer applies",
        AttentionCloseReason::AgentClosed => "agent closed",
        AttentionCloseReason::Stale => "the request is gone",
        AttentionCloseReason::Replied => "replied",
        AttentionCloseReason::Dismissed => "dismissed",
        AttentionCloseReason::Resent => "sent again",
    }
}

/// A notice's row, with whether it was dismissed from a paired device's shell.
struct NoticeRow {
    id: String,
    kind: String,
    open: bool,
    close_reason: Option<String>,
    summary: String,
    opened_at: String,
    opened_event: i64,
    closed_at: String,
    closed_event: i64,
    from_a_shell: bool,
    closed_by: Option<String>,
}

fn notice_need(row: NoticeRow, viewer: ViewerClass) -> Result<Need, ViewError> {
    let (label, tone) = match row.kind.as_str() {
        PROGRAM_CONFIRMED => ("Program confirmed", Tone::Caution),
        PROGRAM_STOPPED => ("Program stopped", Tone::Caution),
        PROGRAM_FAILED => ("Program failed", Tone::Danger),
        PLUGIN_CONFIRMED => ("Plugin confirmed", Tone::Caution),
        PLUGIN_STOPPED => ("Plugin stopped", Tone::Caution),
        PLUGIN_FAILED => ("Plugin failed", Tone::Danger),
        ASKED_CHANGED => ("Who is asked", Tone::Caution),
        _ => ("Notice", Tone::Neutral),
    };
    let reopenable = !row.open
        && viewer == ViewerClass::Owner
        && needs::notice_reopens("closed", row.close_reason.as_deref());
    let close_text = if row.open {
        None
    } else {
        let reason = row
            .close_reason
            .map(word::<NoticeCloseReason>)
            .transpose()?;
        let by_device = row.closed_by.as_deref() == Some(NoticeCloser::PairedDevice.as_str());
        Some(notice_closed(reason, by_device, row.from_a_shell).to_owned())
    };
    let (summary, summary_cut) = summary_of(row.summary, row.open, false);
    Ok(Need {
        urgency: Urgency::Rest,
        event: if row.open {
            row.opened_event
        } else {
            row.closed_event
        },
        row: NeedRow {
            id: row.id,
            source: NeedSource::Notice,
            kind: row.kind,
            label: label.to_owned(),
            tone,
            agent_id: None,
            agent_place: None,
            agent_label: None,
            agent_short_label: None,
            project: None,
            summary,
            summary_cut,
            opened_event: u64::try_from(row.opened_event).unwrap_or(0),
            opened_at: row.opened_at,
            closed_at: (!row.open).then_some(row.closed_at),
            close_text,
            actions: if row.open {
                vec![AttentionAction::Dismiss]
            } else {
                Vec::new()
            },
            reopenable,
            answers_in_terminal: false,
            refuses_at: None,
            unanswered: false,
            detail: None,
            asks: Vec::new(),
        },
    })
}

/// How a closed notice ended, as a screen says it. The device a dismissal came from is the claim
/// of the shell it ran in, so it is said as a lead, and without the device's name: that is text
/// given at pairing, which nothing yet keeps from a caller other than the human.
fn notice_closed(
    reason: Option<NoticeCloseReason>,
    by_device: bool,
    from_a_shell: bool,
) -> &'static str {
    match (reason, by_device, from_a_shell) {
        (Some(NoticeCloseReason::Revoked), ..) => "device revoked",
        (Some(NoticeCloseReason::Dismissed), true, _) => "dismissed on a paired device",
        (Some(NoticeCloseReason::Dismissed), false, true) => {
            "dismissed from a paired device's shell (unverified)"
        }
        (Some(NoticeCloseReason::Dismissed), false, false) => "dismissed on this machine",
        (None, ..) => "closed",
    }
}

#[cfg(test)]
mod tests;
