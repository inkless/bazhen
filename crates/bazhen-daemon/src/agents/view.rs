//! What the state's agents are described with that the store doesn't hold: each harness's answer,
//! asked of the harness served under the agent's id, so nothing here names one.

use std::sync::Arc;

use bazhen_harness::{Harness, Listen};
use bazhen_protocol::agents::ActivityValue;
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::names::Role;
use bazhen_protocol::shells::TuiTheme;
use bazhen_store::{AgentView, Evidence, Listener};

use super::Agents;
use super::prompts::{FLEET, compose};
use crate::roles::RolesNow;

/// What an agent waits on the human for, while mail sent to it waits on that too.
const BLOCKED: [ActivityValue; 2] = [ActivityValue::NeedsApproval, ActivityValue::WaitingInput];

/// The agents' harnesses, and the roles as they read when the state was asked for.
#[derive(Debug)]
pub(crate) struct AgentsView {
    agents: Arc<Agents>,
    roles: Arc<RolesNow>,
}

impl AgentsView {
    pub(super) fn new(agents: Arc<Agents>, roles: Arc<RolesNow>) -> Self {
        Self { agents, roles }
    }

    fn harness(&self, id: HarnessId) -> Option<&dyn Harness> {
        self.agents.harnesses().get(id)
    }
}

impl AgentView for AgentsView {
    /// A session resumes only once its harness has named it, and as the harness judges what it
    /// reported of the session; a harness this daemon doesn't serve resumes nothing.
    fn resumes(&self, evidence: &Evidence<'_>) -> bool {
        evidence.external_ref.is_some()
            && self.harness(evidence.harness).is_some_and(|harness| {
                harness.can_resume(&bazhen_harness::Evidence {
                    transcript: evidence.transcript,
                })
            })
    }

    fn themes(&self, harness: HarnessId) -> Vec<TuiTheme> {
        self.harness(harness)
            .map_or_else(Vec::new, |harness| harness.themes().to_vec())
    }

    /// Whether mail sent to a running agent reaches it now with nothing else happening. An agent
    /// waiting on an approval or an answer takes none until the human gives it, whatever else
    /// holds, its waiter included: a waiter stays held through a turn the human started. Otherwise
    /// its harness judges, from what of the agent's would take mail as its hooks last said,
    /// whether it is bound to a session its mail can go to, and whether its mail is held, as while
    /// its TUI moves between sessions or before its first follow since the daemon started.
    fn listening(&self, agent: &Listener<'_>) -> bool {
        if agent
            .activity
            .is_some_and(|activity| BLOCKED.contains(&activity))
        {
            return false;
        }
        let hooks = self.agents.hooks();
        self.harness(agent.harness).is_some_and(|harness| {
            harness.listening(&Listen {
                activity: agent.activity,
                hooks: hooks.mailbox.listening(agent.id),
                bound: agent.bound,
                held: hooks.follows.held(agent.id),
            })
        })
    }

    fn prompt_hash(&self, role: Option<&Role>) -> String {
        compose(FLEET, &self.roles.book, role).hash
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use bazhen_harness::Waiting;
    use bazhen_protocol::agents::{ExternalRef, ExternalRefKind};
    use bazhen_protocol::ids::{AgentId, EnvironmentId};
    use bazhen_store::SnapshotView;

    use super::*;
    use crate::agents::tests::{Fixture, Setup, request, setup_with, stubbed};
    use crate::testing::runtime;
    use crate::testing::stub_harness::{StubHarness, pull};

    fn session() -> ExternalRef {
        ExternalRef {
            environment_id: EnvironmentId::parse("env_0190a1b2c3d47abc8def0123456789a1").unwrap(),
            kind: ExternalRefKind::ClaudeSession,
            id: "s-1".to_owned(),
        }
    }

    fn evidence(harness: HarnessId, session: Option<&ExternalRef>) -> Evidence<'_> {
        Evidence {
            harness,
            external_ref: session,
            transcript: None,
        }
    }

    #[test]
    fn resumes_a_named_session_as_its_harness_says_and_nothing_on_a_harness_not_served() {
        let session = session();
        let resuming = stubbed(&StubHarness::new(pull()).resuming());
        let not = stubbed(&StubHarness::new(pull()));
        let [resuming, not] = [&resuming, &not].map(|f: &Fixture| f.agents.view());
        assert_eq!(
            [
                resuming.resumes(&evidence(HarnessId::ClaudeCode, Some(&session))),
                resuming.resumes(&evidence(HarnessId::ClaudeCode, None)),
                resuming.resumes(&evidence(HarnessId::Codex, Some(&session))),
                not.resumes(&evidence(HarnessId::ClaudeCode, Some(&session))),
            ],
            [true, false, false, false]
        );
    }

    #[test]
    fn gives_the_themes_of_the_harness_served_and_none_for_one_not_served() {
        let f = stubbed(&StubHarness::new(pull()));
        let view = f.agents.view();
        assert_eq!(
            [
                view.themes(HarnessId::ClaudeCode),
                view.themes(HarnessId::Codex)
            ],
            [vec![TuiTheme::Dark], vec![]]
        );
    }

    #[test]
    fn asks_the_harness_with_what_takes_the_agents_mail_and_never_while_it_waits_on_the_human() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        let view = f.agents.view();
        let id = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").unwrap();
        let ask = |harness, activity, bound| {
            view.listening(&Listener {
                id: &id,
                harness,
                activity,
                bound,
            })
        };
        let working = Some(ActivityValue::Working);
        ask(HarnessId::ClaudeCode, working, false);
        let hooks = f.agents.hooks();
        let _waiter = hooks.waiter(&id);
        hooks.follows.boot(&id);
        ask(HarnessId::ClaudeCode, None, true);
        // Waiting on the human: no mail reaches it, held waiter or not, and its harness isn't asked.
        for blocked in [ActivityValue::NeedsApproval, ActivityValue::WaitingInput] {
            assert!(!ask(HarnessId::ClaudeCode, Some(blocked), true));
        }
        // A harness this daemon doesn't serve is never asked, and says no.
        assert!(!ask(HarnessId::Codex, working, true));
        assert_eq!(
            *stub.listens.lock().unwrap(),
            [
                Listen {
                    activity: working,
                    hooks: Waiting::Nothing,
                    bound: false,
                    held: false,
                },
                Listen {
                    activity: None,
                    hooks: Waiting::Waiter,
                    bound: true,
                    held: true,
                },
            ]
        );
    }

    #[test]
    fn hashes_the_prompt_a_launch_in_the_role_would_start_with_now() {
        let f = stubbed(&StubHarness::new(pull()));
        let view = f.agents.view();
        let book = crate::roles::Roles::new(None).current().book.clone();
        let role = book.roles().first().map(|r| r.key.clone()).unwrap();
        assert_eq!(
            [view.prompt_hash(None), view.prompt_hash(Some(&role))],
            [
                compose(FLEET, &book, None).hash,
                compose(FLEET, &book, Some(&role)).hash
            ]
        );
        assert_ne!(view.prompt_hash(None), view.prompt_hash(Some(&role)));
    }

    /// The stub, served as each harness in turn, is described in the state as it says, whichever
    /// harness it is served as.
    #[test]
    fn describes_a_launched_agent_as_its_harness_says_whichever_harness_it_is_served_as() {
        let runs: Vec<_> = HarnessId::ALL
            .into_iter()
            .flat_map(|id| [false, true].map(move |resumes| (id, resumes)))
            .map(|(id, resumes)| {
                let stub = StubHarness::new(pull());
                let stub = if resumes { stub.resuming() } else { stub };
                let f = setup_with(Setup {
                    harnesses: stub.served_as(id),
                    ..Setup::default()
                });
                runtime()
                    .block_on(f.launch(bazhen_protocol::agents::LaunchAgentRequest {
                        harness: id,
                        ..request("k-1")
                    }))
                    .unwrap();
                let view = SnapshotView {
                    host: "host".to_owned(),
                    restart_holders: std::collections::HashMap::new(),
                    shells_report: false,
                    opening_give_up: None,
                };
                let snapshot = f
                    .store
                    .reader()
                    .unwrap()
                    .reads()
                    .snapshot_with_agents(&view, &f.agents.view(), None)
                    .unwrap();
                let [agent] = snapshot.agents.as_slice() else {
                    panic!("{:?}", snapshot.agents);
                };
                (resumes, agent.themes.clone(), agent.resumable)
            })
            .collect();
        for run in &runs {
            assert_eq!(*run, (run.0, vec![TuiTheme::Dark], run.0), "{runs:?}");
        }
    }

    #[test]
    fn says_no_prompt_changed_of_an_agent_on_a_prompt_the_core_didn_t_compose() {
        let f = stubbed(&StubHarness::new(pull()));
        let nothing = |_: &bazhen_store::Writer<'_>, _: &AgentId| Ok::<(), Infallible>(());
        let given = "Keep the notes short.".to_owned();
        runtime()
            .block_on(f.agents.launch_given(
                &request("k-1"),
                crate::agents::Given {
                    prompt: given,
                    labels: std::collections::BTreeMap::new(),
                },
                nothing,
            ))
            .unwrap();
        runtime().block_on(f.launch(request("k-2"))).unwrap();
        let view = SnapshotView {
            host: "host".to_owned(),
            restart_holders: std::collections::HashMap::new(),
            shells_report: false,
            opening_give_up: None,
        };
        let snapshot = f
            .store
            .reader()
            .unwrap()
            .reads()
            .snapshot_with_agents(&view, &f.agents.view(), None)
            .unwrap();
        let changed: Vec<_> = snapshot.agents.iter().map(|a| a.prompt_changed).collect();
        assert_eq!(changed, [false, false]);
    }
}
