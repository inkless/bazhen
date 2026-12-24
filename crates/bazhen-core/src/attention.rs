//! An attention item's lifecycle: every close but a dismissal is final, so an answer that arrives
//! after any of them is refused rather than applied to a request that no longer exists. A
//! dismissal answered nothing, so the human may undo it.

use bazhen_protocol::mail::{AttentionCloseReason, AttentionState};

use crate::machine::InvalidTransition;

/// The state closing an item in `from` for `reason` leads to.
///
/// # Errors
///
/// [`InvalidTransition`] when the item is already closed.
pub fn next(
    from: AttentionState,
    reason: AttentionCloseReason,
) -> Result<AttentionState, InvalidTransition> {
    match from {
        AttentionState::Open => Ok(AttentionState::Closed),
        AttentionState::Closed => Err(InvalidTransition {
            machine: "attention item",
            from: from.as_str(),
            event: reason.as_str(),
        }),
    }
}

/// Whether `from` can still be closed.
pub fn accepts(from: AttentionState) -> bool {
    from == AttentionState::Open
}

/// The state opening again an item in `from`, closed for `reason`, leads to. Only a dismissal is
/// undone: every other close reached the agent, or was the daemon's own finding that the request
/// is gone.
///
/// # Errors
///
/// [`InvalidTransition`] when the item is open, or closed some other way.
pub fn reopen(
    from: AttentionState,
    reason: Option<AttentionCloseReason>,
) -> Result<AttentionState, InvalidTransition> {
    match (from, reason) {
        (AttentionState::Closed, Some(AttentionCloseReason::Dismissed)) => Ok(AttentionState::Open),
        _ => Err(InvalidTransition {
            machine: "attention item",
            from: from.as_str(),
            event: "reopen",
        }),
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::mail::{AttentionCloseReason, AttentionState};

    use super::reopen;

    #[test]
    fn opens_again_only_an_item_closed_as_dismissed() {
        let reopened: Vec<AttentionCloseReason> = AttentionCloseReason::ALL
            .into_iter()
            .filter(|reason| reopen(AttentionState::Closed, Some(*reason)).is_ok())
            .collect();
        assert_eq!(reopened, [AttentionCloseReason::Dismissed]);
        assert_eq!(
            reopen(
                AttentionState::Closed,
                Some(AttentionCloseReason::Dismissed)
            ),
            Ok(AttentionState::Open)
        );
        for reason in [None, Some(AttentionCloseReason::Dismissed)] {
            assert!(reopen(AttentionState::Open, reason).is_err(), "{reason:?}");
        }
        assert!(reopen(AttentionState::Closed, None).is_err());
    }
}
