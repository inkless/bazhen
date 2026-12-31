//! The daemon whose agents mail each other, as the tests of what is served over them drive it, each
//! failure a panic.

use std::sync::Arc;

use bazhen_harness::{Delivery, Pushed};
use bazhen_protocol::ids::AgentId;
use serde_json::{Value, json};

use super::{Daemon, StubHarness, taking};
use crate::mail::{Queued, Sending, queue};

/// The daemon, its two agents on `stub`.
pub(crate) fn fixture(stub: StubHarness) -> Daemon {
    fixture_on(stub, &[])
}

/// The same, its store opened with `segments`.
pub(crate) fn fixture_on(stub: StubHarness, segments: &[bazhen_store::Segment]) -> Daemon {
    Daemon::try_with(stub, 100, segments).unwrap()
}

/// A stub whose agents take their mail by push, answering each as `answers` says.
pub(crate) fn push(answers: impl IntoIterator<Item = Pushed>) -> StubHarness {
    StubHarness::new(taking(Delivery::Push)).pushing(answers)
}

impl Daemon {
    /// Sends `body` to `to` under `key`, as `caller`, and waits for any push it starts.
    pub(crate) fn send(
        &self,
        caller: Option<&AgentId>,
        to: &AgentId,
        key: &str,
        body: &str,
    ) -> (u16, Value) {
        self.try_send(caller, to, key, body).unwrap()
    }

    /// Delivers what the agents' writes have handed over so far, and waits for the pushes that
    /// starts; answers what it delivered.
    pub(crate) fn hand_over(&self) -> Vec<Queued> {
        let handed = self.deliver_handed();
        self.settle();
        handed
    }

    /// The bodies of the mail handed to the stub to push, in order.
    pub(crate) fn pushed(&self) -> Vec<String> {
        let pushes = self.stub.pushes.lock().unwrap();
        pushes.iter().map(|push| push.body.clone()).collect()
    }

    /// Commits mail without handing it over, as if the daemon stopped after the write.
    pub(crate) fn queue_only(&self, agent: &AgentId, body: &'static str) -> Queued {
        let agent = agent.clone();
        let agents = Arc::clone(self.shared.agents.as_ref().unwrap());
        let queued = self.shared.store.run(move |store| {
            store.write(|w| {
                let mail = bazhen_store::NewMail::human(body);
                let mut fresh = Vec::new();
                queue(w, agents.harnesses(), &agent, mail, &mut fresh)?;
                Ok::<_, Sending>(fresh.pop().unwrap())
            })
        });
        self.runtime.block_on(queued).unwrap().unwrap()
    }

    /// Sets an agent's state as its row records it.
    pub(crate) fn set_state(&self, agent: &AgentId, state: &'static str) {
        self.try_set_state(agent, state).unwrap();
    }

    /// Each mail event's type and payload, in order.
    pub(crate) fn mail(&self) -> Vec<(String, Value)> {
        self.try_mail().unwrap()
    }

    pub(crate) fn queued(&self, body: &str) -> (String, Value) {
        (
            "mailbox.queued".to_owned(),
            json!({ "agentId": self.to.as_str(), "body": body, "composed": false }),
        )
    }
}
