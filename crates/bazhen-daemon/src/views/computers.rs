//! The `computers` view: each other computer `config.toml` names, or that connects to this one by
//! itself, as it stands now.

use std::collections::HashMap;

use bazhen_protocol::away::computer_name;
use bazhen_protocol::ids::HostId;
use bazhen_protocol::mail::AwayHeld;
use bazhen_protocol::views::{
    COMPUTER_TEXT_MAX_BYTES, ComputerInstead, ComputerRow, ComputerState, ComputersFields,
    ComputersLists, ComputersView, JsonObject, ViewBody,
};
use bazhen_store::{ComputerLink, Computers, OtherComputer, Reads, ViewerClass};

use super::{BuildError, Inputs, body_of, row_text};
use crate::away::{Connected, Lines};
use crate::config::NamedComputer;
use crate::in_force::InForce;

pub(super) fn build(
    reads: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    viewer: ViewerClass,
) -> Result<ViewBody, BuildError> {
    // Read before the store, as a wait reads it: a line that stands is of a computer it knows.
    let known = Known {
        connected: inputs.lines.connected(),
        lines: &inputs.lines,
        computers: reads.computers()?,
        waits: reads.away_waits()?,
    };
    body_of(&view(&known, &inputs.live.now(), &inputs.host, viewer))
}

/// What is known of the other computers.
struct Known<'a> {
    connected: Connected,
    lines: &'a Lines,
    computers: Computers,
    waits: HashMap<HostId, u64>,
}

fn view(known: &Known<'_>, now: &InForce, host: &str, viewer: ViewerClass) -> ComputersView {
    let named = &now.computers.named;
    let mut rows: Vec<ComputerRow> = named
        .iter()
        .map(|(key, entry)| known.named(key, entry.as_ref().map_err(String::as_str)))
        .collect();
    // One the human connected and whose entry can't be found, where that may be a mistake in the
    // file: one that was taken out is disconnected.
    let is_named = |link: &ComputerLink| named.keys().any(|key| is(key, link));
    let unread = known.computers.links.iter().filter(|link| !is_named(link));
    let why = "config.toml doesn't name it any more, or can't be read";
    rows.extend(unread.map(|link| known.named(link.name.as_str(), Err(why))));
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    let by_themselves = known.computers.known.iter().filter(|computer| {
        let mut links = known.computers.links.iter();
        !links.any(|link| link.computer.as_ref() == Some(&computer.id))
    });
    rows.extend(by_themselves.map(|computer| known.by_itself(computer)));
    ComputersView {
        fields: ComputersFields {
            problem: now.computers.problem.clone(),
            may_act: viewer == ViewerClass::Device,
            called_there: now
                .computer_name
                .as_deref()
                .and_then(computer_name)
                .or_else(|| computer_name(host.split('.').next().unwrap_or_default())),
        },
        lists: ComputersLists {
            computers: rows,
            turned_away: known.lines.turned_away(),
        },
    }
}

fn is(key: &str, link: &ComputerLink) -> bool {
    key.eq_ignore_ascii_case(link.name.as_str())
}

/// `text`, which another computer or ssh wrote, as a row shows it.
fn shown(text: &str) -> String {
    row_text(text, COMPUTER_TEXT_MAX_BYTES)
}

impl Known<'_> {
    fn waiting(&self, computer: Option<&HostId>) -> u32 {
        let waiting = computer.and_then(|id| self.waits.get(id));
        waiting.map_or(0, |count| u32::try_from(*count).unwrap_or(u32::MAX))
    }

    /// The row of the computer `key` names in `config.toml`, with its entry or why that can't be
    /// used.
    fn named(&self, key: &str, entry: Result<&NamedComputer, &str>) -> ComputerRow {
        let link = self.computers.links.iter().find(|link| is(key, link));
        let id = link.and_then(|link| link.computer.as_ref());
        let computer = self.computers.known.iter().find(|c| Some(&c.id) == id);
        let dialled = link.and_then(|link| self.lines.shown(&link.name));
        let (state, held) = match (entry, link) {
            (Err(_), _) => (ComputerState::Unusable, None),
            (Ok(_), None) => (ComputerState::Unconfirmed, None),
            (Ok(entry), Some(link)) if entry.name != link.name || entry.ssh != link.destination => {
                (ComputerState::Changed, None)
            }
            _ if id.is_some_and(|id| self.connected.has(id)) => (ComputerState::Connected, None),
            // One the dialler hasn't seen yet is about to be tried.
            _ => match dialled.as_ref().map(|dialled| dialled.held) {
                None | Some(AwayHeld::Connecting) => (ComputerState::Connecting, None),
                held => (ComputerState::Away, held),
            },
        };
        let dialled = dialled.filter(|_| state == ComputerState::Away);
        let called = computer.and_then(|computer| self.computers.called(computer).ok());
        ComputerRow {
            id: format!("entry:{key}"),
            name: Some(key.to_owned()),
            called: called.filter(|called| !called.as_str().eq_ignore_ascii_case(key)),
            ssh: entry.ok().map(|entry| entry.ssh.clone()),
            state,
            problem: entry.err().map(str::to_owned),
            is_connected_to: link.is_some(),
            computer_id: id.cloned(),
            host: computer.map(|computer| shown(&computer.host)),
            held,
            said: dialled
                .as_ref()
                .and_then(|dialled| dialled.said.as_deref().map(shown)),
            since: dialled.and_then(|dialled| dialled.since),
            waiting: self.waiting(id),
            instead: link
                .and_then(|link| link.instead.as_ref())
                .map(|instead| ComputerInstead {
                    id: instead.id.clone(),
                    name: instead.name.as_deref().map(shown),
                    host: shown(&instead.host),
                }),
        }
    }

    /// The row of one that connects to this computer by itself.
    fn by_itself(&self, computer: &OtherComputer) -> ComputerRow {
        let is_up = self.connected.has(&computer.id);
        let called = self.computers.called(computer).ok();
        ComputerRow {
            id: computer.id.to_string(),
            name: called.map(|called| called.as_str().to_owned()),
            called: None,
            ssh: None,
            state: if is_up {
                ComputerState::Connected
            } else {
                ComputerState::Away
            },
            problem: None,
            is_connected_to: false,
            computer_id: Some(computer.id.clone()),
            host: Some(shown(&computer.host)),
            held: None,
            said: None,
            since: None,
            waiting: self.waiting(Some(&computer.id)),
            instead: None,
        }
    }
}

#[cfg(test)]
mod tests;
