//! The `computers` view: each other computer the human connected, or that connects to this one by
//! itself, as it stands now.

use std::collections::HashMap;

use bazhen_protocol::ids::HostId;
use bazhen_protocol::mail::AwayHeld;
use bazhen_protocol::views::{
    COMPUTER_TEXT_MAX_BYTES, ComputerRow, ComputerState, ComputersFields, ComputersLists,
    ComputersView, JsonObject, ViewBody,
};
use bazhen_store::{ComputerLink, Computers, OtherComputer, Reads, ViewerClass};

use super::{BuildError, Inputs, body_of};
use crate::away::{Connected, Lines};

pub(super) fn build(
    reads: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    viewer: ViewerClass,
) -> Result<ViewBody, BuildError> {
    // Read before the store, as a wait reads it: a line that stands is of a computer it knows.
    let known = Known {
        name: reads.computer_name()?,
        host: &inputs.host,
        connected: inputs.lines.connected(),
        lines: &inputs.lines,
        computers: reads.computers_named(&inputs.host)?,
        waits: reads.away_waits()?,
    };
    body_of(&view(&known, viewer))
}

/// What is known of this computer and the others.
struct Known<'a> {
    /// What the person calls this one.
    name: Option<String>,
    host: &'a str,
    connected: Connected,
    lines: &'a Lines,
    computers: Computers,
    waits: HashMap<HostId, u64>,
}

fn view(known: &Known<'_>, viewer: ViewerClass) -> ComputersView {
    let Computers {
        links, known: all, ..
    } = &known.computers;
    let is_linked = |computer: &&OtherComputer| links.iter().any(|link| link.id == computer.id);
    let by_themselves = all.iter().filter(|computer| !is_linked(computer));
    let rows = links.iter().map(|link| known.linked(link));
    let rows = rows.chain(by_themselves.map(|computer| known.by_itself(computer)));
    ComputersView {
        fields: ComputersFields {
            may_act: viewer == ViewerClass::Device,
            name: known.name.clone(),
            host: shown(known.host),
            called_there: known.computers.here.clone(),
        },
        lists: ComputersLists {
            computers: rows.collect(),
            turned_away: known.lines.turned_away(),
        },
    }
}

/// `text`, which another computer, this one's host or ssh wrote, as the page shows it.
fn shown(text: &str) -> String {
    bazhen_store::row_text(text, COMPUTER_TEXT_MAX_BYTES)
}

impl Known<'_> {
    fn waiting(&self, computer: &HostId) -> u32 {
        self.waits
            .get(computer)
            .map_or(0, |count| u32::try_from(*count).unwrap_or(u32::MAX))
    }

    /// The row of one the human connected.
    fn linked(&self, link: &ComputerLink) -> ComputerRow {
        let computer = self.computers.known.iter().find(|c| c.id == link.id);
        let dialled = self.lines.shown(&link.id);
        let (state, held) = match dialled.as_ref().map(|dialled| dialled.held) {
            _ if self.connected.has(&link.id) => (ComputerState::Connected, None),
            // One the dialler hasn't seen yet is about to be tried.
            None | Some(AwayHeld::Connecting) => (ComputerState::Connecting, None),
            held => (ComputerState::Away, held),
        };
        let dialled = dialled.filter(|_| state == ComputerState::Away);
        let called = computer.and_then(|computer| self.computers.called(computer).ok());
        ComputerRow {
            id: link.id.clone(),
            name: Some(link.name.as_str().to_owned()),
            called: called.filter(|called| !called.is(&link.name)),
            ssh: Some(link.destination.clone()),
            state,
            host: computer.map(|computer| shown(&computer.host)),
            held,
            said: dialled
                .as_ref()
                .and_then(|dialled| dialled.said.as_deref().map(shown)),
            since: dialled.and_then(|dialled| dialled.since),
            waiting: self.waiting(&link.id),
        }
    }

    /// The row of one that connects to this computer by itself.
    fn by_itself(&self, computer: &OtherComputer) -> ComputerRow {
        let is_up = self.connected.has(&computer.id);
        let called = self.computers.called(computer).ok();
        ComputerRow {
            id: computer.id.clone(),
            name: called.map(|called| called.as_str().to_owned()),
            called: None,
            ssh: None,
            state: if is_up {
                ComputerState::Connected
            } else {
                ComputerState::Away
            },
            host: Some(shown(&computer.host)),
            held: None,
            said: None,
            since: None,
            waiting: self.waiting(&computer.id),
        }
    }
}

#[cfg(test)]
mod tests;
