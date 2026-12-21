//! The kinds of item the layer raises for the human, drawn and offered as the core drew and
//! offered them while it raised them.

use bazhen_daemon::layer::{AttentionAction, AttentionKindSpec};
use bazhen_protocol::views::Tone;

/// An agent asks the human for help, or a subtask fell to the human.
pub(crate) const ESCALATION: &str = "escalation";

/// A task the human gave finished.
pub(crate) const TASK_DONE: &str = "task_done";

/// Each kind the layer raises: it tells the human something whether or not its agent is still
/// there, so it stays open until the human dismisses it.
pub(crate) const KINDS: &[AttentionKindSpec] = &[
    AttentionKindSpec {
        name: ESCALATION,
        label: "Escalation",
        tone: Tone::Neutral,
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

#[cfg(test)]
mod tests {
    use bazhen_daemon::testing::TempDir;
    use bazhen_store::Store;

    use crate::testing::segment;

    #[test]
    fn opens_a_store_with_the_kinds_the_core_raised_until_the_layer_took_them() {
        let dir = TempDir::try_new("work-kinds").unwrap();
        let opened = Store::open_layered(&dir.path().join("a.db"), &[segment()]);
        assert!(opened.is_ok(), "{:?}", opened.err().map(|e| e.to_string()));
    }
}
