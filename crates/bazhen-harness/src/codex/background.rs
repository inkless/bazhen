//! What a thread runs in the background: the commands that outlive the turn that started them.
//! Codex says when each starts and when it ends, so what is still open as a turn ends is all of it;
//! a thread picked up again is asked, as its server ran on without the daemon.

use super::approvals::unwrapped;
use super::wire::{field, string};
use super::{Threads, on};
use crate::js::Js;
use crate::text::background;
use crate::{ChannelPort, Keyed, Observed};
use bazhen_protocol::agents::{BACKGROUND_MAX, BackgroundItem, BackgroundKind};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// The commands of each thread with an agent on it, on the current connection.
#[derive(Debug, Default)]
pub(super) struct Commands {
    /// Those that run, the oldest first.
    running: HashMap<String, Vec<BackgroundItem>>,
    /// Those the daemon was last told are in the background, by their ids.
    told: HashMap<String, Vec<String>>,
    /// Those that started or ended since a thread's list was asked for, which may not know it:
    /// Codex says that a command started before it lists it.
    since: HashMap<String, HashSet<String>>,
}

fn shell(id: &str, command: &str) -> BackgroundItem {
    BackgroundItem {
        id: id.to_owned(),
        kind: BackgroundKind::Shell,
        title: None,
        command: background(&unwrapped(command)),
        next_at: None,
        repeats: false,
    }
}

/// The command an `item/started` says runs, when it is one that may outlive its turn: it names its
/// process then, as one the person runs in the TUI doesn't.
pub(super) fn read_command(method: &str, params: &Js) -> Option<BackgroundItem> {
    if method != "item/started" {
        return None;
    }
    let item = field(params, "item")?;
    let runs = string(item, "type")? == "commandExecution" && string(item, "processId").is_some();
    runs.then(|| Some(shell(string(item, "id")?, string(item, "command")?)))?
}

/// The commands a `thread/backgroundTerminals/list` answers with; none for an answer it can't read.
fn read_list(result: &Js) -> Option<Vec<BackgroundItem>> {
    let Some(Js::Array(data)) = field(result, "data") else {
        return None;
    };
    let item = |of: &Js| Some(shell(string(of, "itemId")?, string(of, "command")?));
    Some(data.iter().filter_map(item).collect())
}

/// How long a server has to list a thread's commands: whoever picks the thread up waits for it.
const LISTED_WITHIN: Duration = Duration::from_secs(3);

/// All of `thread`'s commands, asked of its server; none where that doesn't say.
pub(super) async fn list(thread: &str, channel: &dyn ChannelPort) -> Option<Vec<BackgroundItem>> {
    let params = json!({ "threadId": thread });
    let answer = channel
        .request_within("thread/backgroundTerminals/list", params, LISTED_WITHIN)
        .await
        .ok()?;
    read_list(&Js::parse(answer.to_string().as_bytes())?)
}

impl Commands {
    pub(super) fn forget(&mut self, thread: &str) {
        self.running.remove(thread);
        self.told.remove(thread);
        self.since.remove(thread);
    }

    /// Its server is about to be asked for all `thread` runs.
    pub(super) fn asked(&mut self, thread: &str) {
        self.since.insert(thread.to_owned(), HashSet::new());
    }

    fn said(&mut self, thread: &str, id: &str) {
        if let Some(since) = self.since.get_mut(thread) {
            since.insert(id.to_owned());
        }
    }

    pub(super) fn started(&mut self, thread: &str, command: BackgroundItem) {
        self.said(thread, &command.id);
        self.runs(thread, command);
    }

    fn runs(&mut self, thread: &str, command: BackgroundItem) {
        let running = self.running.entry(thread.to_owned()).or_default();
        if !running.iter().any(|item| item.id == command.id) {
            running.push(command);
        }
    }

    /// The item `id` of `thread` ended: a fact where it was in the background.
    pub(super) fn ended(&mut self, thread: &str, id: &str) -> Option<Keyed> {
        self.said(thread, id);
        if let Some(running) = self.running.get_mut(thread) {
            running.retain(|item| item.id != id);
        }
        let told = self.told.get_mut(thread)?;
        let at = told.iter().position(|told| told == id)?;
        let over = Observed::BackgroundOver(vec![told.remove(at)]);
        Some(on(thread, over))
    }

    /// Its server says that `listed` is all `thread` runs, but for those it spoke `since` of.
    fn are(&mut self, thread: &str, listed: Vec<BackgroundItem>, since: &HashSet<String>) {
        if let Some(running) = self.running.get_mut(thread) {
            running.retain(|item| {
                since.contains(&item.id) || listed.iter().any(|listed| listed.id == item.id)
            });
        }
        for command in listed {
            if !since.contains(&command.id) {
                self.runs(thread, command);
            }
        }
    }

    /// What `thread` has in the background, where the daemon wasn't told just that: all it runs,
    /// or, while a turn goes on, which may wait for some of it, only what was there before.
    pub(super) fn left(&mut self, thread: &str, in_turn: bool) -> Option<Keyed> {
        let told = self.told.get(thread).map_or(&[][..], Vec::as_slice);
        let running = self.running.get(thread).map_or(&[][..], Vec::as_slice);
        let items: Vec<BackgroundItem> = running
            .iter()
            .filter(|item| !in_turn || told.contains(&item.id))
            .take(BACKGROUND_MAX)
            .cloned()
            .collect();
        if items.iter().map(|item| &item.id).eq(told) {
            return None;
        }
        let ids = items.iter().map(|item| item.id.clone()).collect();
        self.told.insert(thread.to_owned(), ids);
        Some(on(thread, Observed::Background { items, live: true }))
    }

    /// The server is gone, and all it ran with it.
    pub(super) fn gone(&mut self) -> Vec<Keyed> {
        self.running.clear();
        self.since.clear();
        self.told
            .drain()
            .filter(|(_, told)| !told.is_empty())
            .map(|(thread, _)| on(&thread, nothing()))
            .collect()
    }
}

fn nothing() -> Observed {
    Observed::Background {
        items: Vec::new(),
        live: true,
    }
}

impl Threads {
    /// What `thread`, picked up again, has in the background, as its server `listed` it. An agent
    /// that `moved` here from another thread has nothing of that one's any more.
    pub(super) fn picked_up(
        &mut self,
        thread: &str,
        listed: Option<Vec<BackgroundItem>>,
        moved: Option<&str>,
    ) -> Option<Keyed> {
        let had = moved.and_then(|from| self.commands.told.remove(from));
        let since = self.commands.since.remove(thread).unwrap_or_default();
        if let Some(listed) = listed {
            self.commands.are(thread, listed, &since);
        }
        let in_turn = self.activity.get(thread).copied();
        let left = self
            .commands
            .left(thread, in_turn.is_some_and(super::signals::busy));
        left.or_else(|| {
            had.filter(|had| !had.is_empty())
                .map(|_| on(thread, nothing()))
        })
    }
}
