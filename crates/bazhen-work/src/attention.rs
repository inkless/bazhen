//! The kinds of item the layer raises for the human, drawn and offered as the core drew and
//! offered them while it raised them; and what an agent is told when the human dismisses its
//! question.

use bazhen_daemon::layer::{
    AttentionAction, AttentionItem, AttentionKindSpec, AttentionTurn, HookError, LayerTx,
};
use bazhen_protocol::views::Tone;
use rusqlite::OptionalExtension as _;

use crate::questions::known_as;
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

/// Tells the agent that asked the human `item` that they dismissed it, or opened it again, as
/// event `event` recorded: an agent may have stopped to wait for the answer. A subtask that fell to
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
    let fell = tx
        .query_row(
            "SELECT fell FROM escalations WHERE attention_id = ?",
            [item.id.as_str()],
            |row| row.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false);
    if fell || item.kind.as_str() != ESCALATION {
        return Ok(Vec::new());
    }
    let id = known_as(tx, &item.id)?;
    let body = match turn {
        AttentionTurn::Dismissed => dismissed_mail(&id),
        AttentionTurn::Reopened => reopened_mail(&id),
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
