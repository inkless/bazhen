//! A respawned TUI calls as it starts, which can be before its holder has answered the respawn,
//! and so before the store records its process: its waiter is told to ask again, and it is the
//! agent once the respawn is recorded. A respawn that is rejected leaves nothing to wait for.

use bazhen_harness::BoxFuture;
use bazhen_protocol::agents::RespawnAgentRequest;

use super::*;
use crate::agents::restart::tests::exited;
use crate::agents::tests::Fixture as Agented;
use crate::agents_shared::AgentsShared;
use crate::agents_testing::stub_harness::{STUB_SESSION, StubHarness, pull};
use crate::terminals::TerminalError;
use crate::terminals::fake::{FIRST_CHILD_PID, HOLDER_PID, Held};

/// An exited agent on a harness that resumes its session, its generation, and the daemon its
/// hooks reach.
fn exited_agent() -> (Agented, AgentId, u64, AgentsShared) {
    let (f, agent, generation) = exited(&StubHarness::new(pull()).resuming());
    let shared = crate::agents_testing::serving(f.store.clone(), Arc::clone(&f.agents));
    (f, agent, generation, shared)
}

/// The process the agent's terminal runs at `generation`, as the fake records it.
fn root_at(generation: u64) -> i32 {
    FIRST_CHILD_PID + i32::try_from(generation).unwrap()
}

/// The waiter's hook a TUI at `generation` runs as it resumes the agent's session.
fn resumed(agent: &AgentId, generation: u64) -> HookRequest {
    let body = json!({
        "protocolVersion": HOOK_PROTOCOL_VERSION, "agentId": agent.as_str(), "event": "wait",
        "pid": 77, "ppid": root_at(generation),
        "payload": session_start(STUB_SESSION, "resume"),
    });
    edge::<HookRequest>(body.to_string().as_bytes()).unwrap()
}

/// The TUI at `generation`, under its terminal's holder, as the caller of its hooks reads.
fn tui_at(generation: u64) -> PeerRead {
    let holder = i32::try_from(HOLDER_PID).unwrap();
    caller(&[(root_at(generation), "claude"), (holder, "bazhen-holder")])
}

fn respawning(generation: u64) -> RespawnAgentRequest {
    RespawnAgentRequest {
        idempotency_key: "r-1".to_owned(),
        generation,
        launcher_digest: None,
    }
}

fn replaced_now(_: AgentId) -> BoxFuture<'static, ()> {
    Box::pin(std::future::ready(()))
}

/// Who the TUI at `generation` is, as the agent's hooks identify it.
async fn who(shared: &AgentsShared, agent: &AgentId, generation: u64) -> Identity {
    let presented = Presented {
        token: None,
        said: Some(agent.as_str().to_owned()),
        thread: None,
        thread_agent: None,
    };
    identified(
        &shared.store,
        &shared.peers,
        Some(tui_at(generation)),
        presented,
    )
    .await
    .unwrap()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_a_waiter_its_respawn_started_before_answering_to_ask_again_and_takes_it_once_recorded() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (f, agent, generation, shared) = exited_agent();
    let gate = Held::shut();
    f.fake()
        .set(|state| state.hold_respawns = Some(gate.clone()));
    let (agents, id, req) = (Arc::clone(&f.agents), agent.clone(), respawning(generation));
    let rt = runtime();
    let respawn =
        rt.spawn(async move { agents.respawn(id.as_str(), &req, None, replaced_now).await });
    rt.block_on(gate.reached());
    let next = generation + 1;
    let early = rt.block_on(taken(
        &shared,
        resumed(&agent, next),
        None,
        Some(tui_at(next)),
        Connection::default(),
        Instant::now(),
    ));
    let early = (
        early.status().as_u16(),
        early.headers().get("retry-after").cloned(),
    );
    gate.go.add_permits(1);
    let respawned = rt.block_on(respawn).unwrap().is_ok();
    let later = rt.block_on(who(&shared, &agent, next));
    assert_eq!(
        (early, respawned, later),
        (
            (503, Some(axum::http::HeaderValue::from_static("1"))),
            true,
            Identity::Agent(agent)
        )
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_caller_under_the_holder_once_its_respawn_is_rejected() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (f, agent, generation, shared) = exited_agent();
    f.fake().set(|state| {
        state.respawns_refused = Some(TerminalError::ProcessState("refused".to_owned()));
    });
    let answered = runtime().block_on(f.agents.respawn(
        agent.as_str(),
        &respawning(generation),
        None,
        replaced_now,
    ));
    let next = generation + 1;
    let reply = runtime().block_on(taken(
        &shared,
        resumed(&agent, next),
        None,
        Some(tui_at(next)),
        Connection::default(),
        Instant::now(),
    ));
    let refused = Identity::Refused {
        reason: "the caller runs under Bazhen's runtime, in no terminal".to_owned(),
        retry: false,
    };
    assert_eq!(
        (
            answered.is_err(),
            reply_of(reply).0,
            runtime().block_on(who(&shared, &agent, next))
        ),
        (true, 200, refused)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_the_first_hooks_in_arrival_order_once_the_new_process_is_recorded() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = launched_as(
        DEADLINE,
        &LaunchAgentRequest {
            harness: HarnessId::Opencode,
            ..launch()
        },
    );
    let session = f.session().unwrap();
    let post = |event, mut payload: Value, token| {
        payload["session_id"] = json!(session);
        let hook = f.request(HOOK_PROTOCOL_VERSION, event, &payload);
        taken(
            &f.shared,
            hook,
            token,
            Some(tui_at(1)),
            Connection::default(),
            Instant::now(),
        )
    };
    runtime().block_on(async {
        f.starting().await;
        let mut start = Box::pin(post("SessionStart", json!({}), None));
        let mut work = Box::pin(post("State", json!({"active":[session]}), None));
        let mut idle = Box::pin(post("State", json!({"active":[]}), None));
        let mut invalid = Box::pin(post("State", json!({"active":[session]}), Some("wrong".to_owned())));
        let mut pending = f.shared.hooks.pending.subscribe();
        // Identification can finish in the opposite order to arrival.
        for (n, hook) in [&mut invalid, &mut idle, &mut work, &mut start]
            .into_iter()
            .enumerate()
        {
            tokio::select! {
                reply = hook => panic!("answered before the record with {}", reply.status()),
                result = tokio::time::timeout(DEADLINE, pending.wait_for(|all| all.len() > n)) => {
                    drop(result.unwrap().unwrap());
                }
            }
        }
        assert_eq!(f.shared.hooks.turn_claims(&f.agent), None);
        f.respawned_as(root_at(1)).await;
        let mut later = Box::pin(post("State", json!({"permissions":["per_1"]}), None));
        tokio::select! {
            _ = &mut later => panic!("the new state overtook the waiting hooks"),
            result = tokio::time::timeout(DEADLINE, pending.wait_for(|all| all.len() == 5)) => drop(result.unwrap().unwrap()),
        }
        tokio::time::timeout(DEADLINE, async {
            tokio::join!(biased; later, invalid, idle, work, start)
        })
        .await
        .unwrap();
    });
    let reports: Vec<_> = f
        .since_launch()
        .into_iter()
        .filter_map(|(kind, payload)| match kind.as_str() {
            "agent.ready" => Some(json!("ready")),
            "agent.activity" => Some(payload["value"].clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        json!(reports),
        json!(["ready", "working", "idle", "needs_approval"])
    );
}
