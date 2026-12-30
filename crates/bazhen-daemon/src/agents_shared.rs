//! What the agents and all that serves them share: their hooks, channels, mail, titles and reminders,
//! what waits for the human, and the approver. It is all they are given of the daemon, so none of
//! them reaches what is the daemon's own, such as pairing, the views, the files or the plugins.

use std::sync::Arc;

use crate::in_force::Live;
use crate::peer::Peers;
use crate::stop::Stop;
use crate::writer::Writer;

#[derive(Debug, Clone)]
pub(crate) struct AgentsShared {
    pub(crate) store: Writer,
    pub(crate) stop: Stop,
    /// Who is at the other end of a socket connection.
    pub(crate) peers: Peers,
    /// The agents, where this daemon runs terminals.
    pub(crate) agents: Option<Arc<crate::agents::Agents>>,
    /// What the agents' hooks keep between requests.
    pub(crate) hooks: Arc<crate::hooks::Hooks>,
    /// What agents are reminded of as their memory fills up and is shortened, and when.
    pub(crate) reminders: Arc<crate::reminders::Reminders>,
    /// The settings that count as soon as the config file is applied.
    pub(crate) live: Live,
    /// What words one agent's message to another, as the layer that gives it words it.
    pub(crate) mail: crate::promised::WordMail,
    /// The layers' hooks on the items they raise.
    pub(crate) on_items: crate::promised::OnItems,
    /// The automatic approver; none on a daemon that runs no terminals.
    pub(crate) own: Option<Arc<crate::approver::Own>>,
    /// What a harness that takes mail by push is handed it through; with none, its mail stays
    /// queued. No harness this daemon serves takes mail by push yet.
    pub(crate) push: Option<crate::mail::PushTo>,
}

impl AgentsShared {
    pub(crate) fn new(stop: Stop, store: Writer) -> Self {
        Self {
            store,
            stop,
            peers: Peers::default(),
            agents: None,
            hooks: Arc::new(crate::hooks::Hooks::default()),
            reminders: Arc::default(),
            live: Live::default(),
            mail: crate::mail::unworded(),
            on_items: crate::promised::OnItems::default(),
            own: None,
            push: None,
        }
    }
}
