//! What holds over any sequence of events.

use bazhen_core::agent::{self, AgentEvent};
use bazhen_core::mail::{self, MailboxEvent};
use bazhen_protocol::agents::AgentState;
use bazhen_protocol::mail::MailboxState;
use proptest::prelude::*;

fn agent_events() -> impl Strategy<Value = Vec<AgentEvent>> {
    prop::collection::vec(prop::sample::select(AgentEvent::ALL.to_vec()), 0..40)
}

fn mail_events() -> impl Strategy<Value = Vec<MailboxEvent>> {
    prop::collection::vec(prop::sample::select(MailboxEvent::ALL.to_vec()), 0..30)
}

/// Each state a walk from starting passes through, with the event that led to it.
fn walk(events: &[AgentEvent]) -> Vec<(AgentEvent, AgentState, AgentState)> {
    let mut state = AgentState::Starting;
    let mut steps = Vec::new();
    for &event in events {
        if let Ok(to) = agent::next(state, event) {
            steps.push((event, state, to));
            state = to;
        }
    }
    steps
}

proptest! {
    #[test]
    fn an_agent_takes_no_event_once_closed_or_failed(events in agent_events()) {
        for (_, from, _) in walk(&events) {
            prop_assert!(!from.ended());
        }
        for state in [AgentState::Closed, AgentState::Failed] {
            prop_assert!(agent::is_final(state));
        }
    }

    #[test]
    fn an_agent_is_lost_only_when_its_target_is_absent_or_a_relaunch_fails(
        events in agent_events(),
    ) {
        for (event, from, to) in walk(&events) {
            if to == AgentState::Lost && from != AgentState::Lost {
                prop_assert!(matches!(event, AgentEvent::TargetAbsent | AgentEvent::RelaunchRejected));
            }
        }
    }

    #[test]
    fn an_agent_runs_only_once_its_harness_has_shown_a_sign_since_it_last_started(
        events in agent_events(),
    ) {
        let mut signed = false;
        for (event, _, to) in walk(&events) {
            if to == AgentState::Starting {
                signed = false;
            }
            if event == AgentEvent::HarnessReady {
                signed = true;
            }
            prop_assert!(to != AgentState::Running || signed);
            prop_assert!(to != AgentState::Unknown || signed);
        }
    }

    #[test]
    fn an_agent_starts_again_only_when_asked_or_on_a_process_replaced_from_outside(
        events in agent_events(),
    ) {
        for (event, from, to) in walk(&events) {
            if to == AgentState::Starting && from != AgentState::Starting {
                prop_assert!(matches!(
                    event,
                    AgentEvent::RespawnRequested
                        | AgentEvent::RelaunchRequested
                        | AgentEvent::ProcessAdopted
                ));
            }
        }
    }

    #[test]
    fn a_message_is_delivered_only_on_a_confirm_given_up_only_by_cap_or_close_and_final_then(
        events in mail_events(),
    ) {
        let mut state = MailboxState::Queued;
        for event in events {
            let Ok(to) = mail::next(state, event) else { continue };
            prop_assert!(!mail::is_final(state));
            prop_assert!(to != MailboxState::Delivered || event == MailboxEvent::Confirm);
            prop_assert!(
                to != MailboxState::Undeliverable
                    || matches!(event, MailboxEvent::GiveUp | MailboxEvent::AgentClosed)
            );
            state = to;
        }
    }
}
