//! The kinds of item the layer raises for the human, drawn and offered as the core drew and
//! offered them while it raised them; and what an agent is told when the human dismisses its
//! question.

use bazhen_daemon::layer::{
    AttentionAction, AttentionId, AttentionItem, AttentionKindSpec, AttentionTurn, HookError,
    LayerTx,
};
use bazhen_protocol::views::Tone;
use rusqlite::OptionalExtension as _;

use crate::asked_pages::{question, replied_mail};
use crate::store::asked_pages::{forget, set_dismissed};
use crate::task_mail::{dismissed_mail, reopened_mail};
use crate::telling::{Tell, tell};

/// An agent asks the human for help, or a subtask fell to the human.
pub(crate) const ESCALATION: &str = "escalation";

/// A task the human gave finished: raised by earlier builds, and kept for the items they left.
pub(crate) const TASK_DONE: &str = "task_done";

/// Each kind the layer raises or has raised: it tells the human something whether or not its agent
/// is still there, so it stays open until the human dismisses it.
pub(crate) const KINDS: &[AttentionKindSpec] = &[
    AttentionKindSpec {
        name: ESCALATION,
        label: "Question",
        tone: Tone::Attention,
        actions: &[AttentionAction::Reply, AttentionAction::Dismiss],
        held: true,
    },
    AttentionKindSpec {
        name: TASK_DONE,
        label: "Task done",
        tone: Tone::Neutral,
        actions: &[AttentionAction::Reply, AttentionAction::Dismiss],
        held: true,
    },
];

/// Whether item `id` tells the human of a subtask that fell to them, which its agent never asked.
pub(crate) fn fell(tx: &LayerTx<'_>, id: &AttentionId) -> rusqlite::Result<bool> {
    let fell = tx
        .query_row(
            "SELECT fell FROM escalations WHERE attention_id = ?",
            [id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(fell.unwrap_or(false))
}

/// Tells the agent that asked the human `item` that they dismissed it, or opened it again, as
/// event `event` recorded: an agent may have stopped to wait for the answer. The answer itself
/// reaches it as a message of the human's; where the question is about a page, it is told beside
/// that which of the page's decisions have no other. A subtask that fell to
/// the human was never its agent's question, so its agent is told nothing.
///
/// # Errors
///
/// `SQLite`'s, or mail refused other than for an agent that takes none now; the core undoes what
/// the hook wrote, logs it, and what the human did stands.
pub(crate) fn on_attention(
    tx: &LayerTx<'_>,
    item: &AttentionItem,
    turn: AttentionTurn,
    event: u64,
) -> Result<Vec<u64>, HookError> {
    if item.kind.as_str() != ESCALATION || fell(tx, &item.id)? {
        return Ok(Vec::new());
    }
    let body = match turn {
        AttentionTurn::Dismissed => {
            set_dismissed(tx, &item.id, true)?;
            dismissed_mail(&item.id)
        }
        AttentionTurn::Reopened => {
            set_dismissed(tx, &item.id, false)?;
            reopened_mail(&item.id)
        }
        AttentionTurn::Replied => {
            let asked = question(tx, &item.id)?;
            forget(tx, &item.id)?;
            match asked.as_ref().and_then(replied_mail) {
                Some(body) => body,
                None => return Ok(Vec::new()),
            }
        }
    };
    let to = vec![Tell {
        agent: item.agent.clone(),
        body,
    }];
    Ok(tell(tx, event, to, None)?)
}

#[cfg(test)]
mod tests {
    use bazhen_daemon::testing::TempDir;
    use bazhen_protocol::views::Tone;
    use bazhen_store::Store;

    use super::{ESCALATION, KINDS};
    use crate::testing::segment;

    #[test]
    fn calls_an_escalation_a_question_in_a_question_s_tone() {
        let drawn: Vec<_> = KINDS
            .iter()
            .filter(|kind| kind.name == ESCALATION)
            .map(|kind| (kind.label, kind.tone))
            .collect();
        assert_eq!(drawn, [("Question", Tone::Attention)]);
    }

    #[test]
    fn opens_a_store_with_the_kinds_the_core_raised_until_the_layer_took_them() {
        let dir = TempDir::try_new("work-kinds").unwrap();
        let opened = Store::open_layered(&dir.path().join("a.db"), &[segment()]);
        assert!(opened.is_ok(), "{:?}", opened.err().map(|e| e.to_string()));
    }
}
