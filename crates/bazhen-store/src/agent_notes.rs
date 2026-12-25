//! What each agent last wrote of its work, which a layer files with the core beside its own record
//! of it: an agent's headline is its latest note.

use bazhen_protocol::ids::AgentId;
use rusqlite::OptionalExtension;

use crate::events::{Reads, int};
use crate::{AppendError, Owner, Writer, id_shaped};

/// A note an agent wrote before its layer filed each one with the core, as the layer kept it. Its
/// `Debug` shows its text by its length alone.
#[derive(Clone, PartialEq, Eq)]
pub struct EarlierNote {
    /// The event it was written with, which may since have gone.
    pub event_id: u64,
    pub agent: String,
    /// The id of what it is about, as the layer names it.
    pub about: String,
    pub text: String,
    /// When it was written, as the layer kept it.
    pub at: String,
}

impl std::fmt::Debug for EarlierNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EarlierNote")
            .field("event_id", &self.event_id)
            .field("agent", &self.agent)
            .field("about", &self.about)
            .field("text", &self.text.len())
            .field("at", &self.at)
            .finish()
    }
}

impl Writer<'_> {
    /// Files `text` as a note `agent` wrote about `about`, an id of the layer's, with the event
    /// `noted` the layer appended in this transaction for it, at that event's time.
    ///
    /// # Errors
    ///
    /// [`AppendError::Refused`] for an event that isn't one of the layer's types or has a note
    /// already, an agent the store doesn't have, or an `about` that isn't an id; `SQLite`'s.
    pub fn note_agent(
        &self,
        owner: Owner,
        noted: u64,
        agent: &AgentId,
        about: &str,
        text: &str,
    ) -> Result<(), AppendError> {
        let refused = |reason: &str| AppendError::Refused {
            event: "agent note",
            reason: reason.to_owned(),
        };
        let event = int(noted)?;
        let found: Option<(String, String)> = self
            .tx
            .query_row("SELECT type, ts FROM events WHERE id = ?", [event], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let Some((_, at)) = found.filter(|(kind, _)| layers(owner, kind)) else {
            return Err(refused("its event isn't one of the layer's"));
        };
        if self.filed(event)? {
            return Err(refused("its event has a note already"));
        }
        if !self.has_agent(agent.as_str())? {
            return Err(refused("the store has no such agent"));
        }
        if !id_shaped(about) {
            return Err(refused("what it is about isn't an id"));
        }
        self.insert_note(event, agent.as_str(), about, text, &at)
    }

    /// Files each of `notes`, written before the layer filed each note with the core, at the time
    /// it was kept with. A note is passed over when its event is there and isn't one of the
    /// layer's types, when its event has a note already, when the store no longer has its agent,
    /// and when what it is about isn't an id. Answers how many it filed.
    ///
    /// # Errors
    ///
    /// [`AppendError::Refused`], filing none, for a note on an event after the store's latest,
    /// which no note was written with; `SQLite`'s.
    pub fn file_earlier_notes(
        &self,
        owner: Owner,
        notes: &[EarlierNote],
    ) -> Result<usize, AppendError> {
        let latest = self.reads().latest_event_id()?;
        if notes.iter().any(|note| note.event_id > latest) {
            return Err(AppendError::Refused {
                event: "agent note",
                reason: "its event is after the store's latest".to_owned(),
            });
        }
        let mut filed = 0;
        for note in notes {
            let event = int(note.event_id)?;
            let kind: Option<String> = self
                .tx
                .query_row("SELECT type FROM events WHERE id = ?", [event], |row| {
                    row.get(0)
                })
                .optional()?;
            if kind.is_some_and(|kind| !layers(owner, &kind))
                || self.filed(event)?
                || !self.has_agent(&note.agent)?
                || !id_shaped(&note.about)
            {
                continue;
            }
            self.insert_note(event, &note.agent, &note.about, &note.text, &note.at)?;
            filed += 1;
        }
        Ok(filed)
    }

    fn filed(&self, event: i64) -> rusqlite::Result<bool> {
        self.tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM agent_notes WHERE event_id = ?)",
            [event],
            |row| row.get(0),
        )
    }

    fn has_agent(&self, agent: &str) -> rusqlite::Result<bool> {
        self.tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM agent_sessions WHERE id = ?)",
            [agent],
            |row| row.get(0),
        )
    }

    fn insert_note(
        &self,
        event: i64,
        agent: &str,
        about: &str,
        text: &str,
        at: &str,
    ) -> Result<(), AppendError> {
        self.tx.execute(
            "INSERT INTO agent_notes (event_id, agent_session_id, about, text, at)
             VALUES (?, ?, ?, ?, ?)",
            (event, agent, about, text, at),
        )?;
        Ok(())
    }
}

impl Reads<'_> {
    /// The text of `agent`'s latest note.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn last_note(self, agent: &AgentId) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row(
                "SELECT text FROM agent_notes WHERE agent_session_id = ?
                 ORDER BY event_id DESC LIMIT 1",
                [agent.as_str()],
                |row| row.get(0),
            )
            .optional()
    }
}

/// Whether events of type `kind` are the layer's.
fn layers(owner: Owner, kind: &str) -> bool {
    owner.events.iter().any(|own| own.name == kind)
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::ids::AgentId;

    use super::EarlierNote;
    use crate::testing::{FIXTURE_TASKS, TempDir};
    use crate::{AppendError, Store};

    const AGENT: &str = "agent_0190000000007000800000000000000a";
    const STRANGER: &str = "agent_0190000000007000800000000000000c";
    const TASK: &str = "task_0190000000007000800000000000000b";

    /// A store with the layer, an agent, and events 1 to 4 and 10: 1 the core's, the rest the
    /// layer's, each at its second; 5 to 9 retired.
    fn store(dir: &TempDir) -> Store {
        let store = Store::open_layered(&dir.db("a.db"), &[FIXTURE_TASKS]).unwrap();
        store
            .db
            .execute_batch(&format!(
                "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
                 SELECT n, id, '2026-11-01T00:00:' || printf('%02d', n) || '.000Z', type, 'x',
                   'x', 'system', '{{}}'
                 FROM host, (SELECT 1 AS n, 'agent.launched' AS type
                   UNION ALL SELECT 2, 'task.noted' UNION ALL SELECT 3, 'task.noted'
                   UNION ALL SELECT 4, 'task.noted' UNION ALL SELECT 10, 'task.noted');
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
                 INSERT INTO agent_sessions
                   (id, environment_id, harness, project, cwd, state, created_event_id,
                    updated_event_id)
                 VALUES ('{AGENT}', 'env_1', 'codex', 'p', '/', 'running', 1, 1);"
            ))
            .unwrap();
        store
    }

    /// Each note filed: its event, agent, what it is about, its text and its time.
    fn filed(store: &Store) -> Vec<(i64, String, String, String, String)> {
        store
            .db
            .prepare(
                "SELECT event_id, agent_session_id, about, text, at FROM agent_notes
                 ORDER BY event_id",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn row(event: i64, text: &str, at: &str) -> (i64, String, String, String, String) {
        (
            event,
            AGENT.to_owned(),
            TASK.to_owned(),
            text.to_owned(),
            at.to_owned(),
        )
    }

    #[test]
    fn files_a_note_with_a_layer_s_event_at_its_time_of_an_agent_it_has_about_an_id_once() {
        let dir = TempDir::new("agent-notes");
        let mut store = store(&dir);
        let owner = store.owner(FIXTURE_TASKS.name).unwrap();
        let agent = AgentId::parse(AGENT).unwrap();
        let stranger = AgentId::parse(STRANGER).unwrap();
        let mut note = |noted: u64, agent: &AgentId, about: &str| {
            store
                .write(|w| w.note_agent(owner, noted, agent, about, "done"))
                .map_err(|e| match e {
                    AppendError::Refused { reason, .. } => reason,
                    other => format!("{other:?}"),
                })
        };
        let got = [
            note(1, &agent, TASK),
            note(9, &agent, TASK),
            note(2, &stranger, TASK),
            note(2, &agent, "a task"),
            note(2, &agent, TASK),
            note(2, &agent, TASK),
        ];
        let refused = |reason: &str| Err(reason.to_owned());
        assert_eq!(
            (got, filed(&store)),
            (
                [
                    refused("its event isn't one of the layer's"),
                    refused("its event isn't one of the layer's"),
                    refused("the store has no such agent"),
                    refused("what it is about isn't an id"),
                    Ok(()),
                    refused("its event has a note already"),
                ],
                vec![row(2, "done", "2026-11-01T00:00:02.000Z")],
            )
        );
    }

    #[test]
    fn files_an_earlier_note_at_its_kept_time_its_event_gone_or_the_layer_s_and_passes_the_rest_over()
     {
        let dir = TempDir::new("earlier-notes");
        let mut store = store(&dir);
        let owner = store.owner(FIXTURE_TASKS.name).unwrap();
        let agent = AgentId::parse(AGENT).unwrap();
        store
            .write(|w| w.note_agent(owner, 2, &agent, TASK, "filed"))
            .unwrap();
        let earlier = |event_id: u64, agent: &str, about: &str, text: &str| EarlierNote {
            event_id,
            agent: agent.to_owned(),
            about: about.to_owned(),
            text: text.to_owned(),
            at: "2026-10-01T00:00:00.000Z".to_owned(),
        };
        let notes = [
            earlier(9, AGENT, TASK, "its event gone"),
            earlier(1, AGENT, TASK, "on a core event"),
            earlier(2, AGENT, TASK, "filed again"),
            earlier(3, STRANGER, TASK, "a stranger's"),
            earlier(3, AGENT, "a task", "about no id"),
            earlier(4, AGENT, TASK, "on the layer's event"),
        ];
        let count = store
            .write(|w| w.file_earlier_notes(owner, &notes))
            .map_err(|e| format!("{e:?}"));
        assert_eq!(
            (count, filed(&store)),
            (
                Ok(2),
                vec![
                    row(2, "filed", "2026-11-01T00:00:02.000Z"),
                    row(4, "on the layer's event", "2026-10-01T00:00:00.000Z"),
                    row(9, "its event gone", "2026-10-01T00:00:00.000Z"),
                ]
            )
        );
    }

    #[test]
    fn refuses_earlier_notes_with_one_on_an_event_after_the_store_s_latest_filing_none() {
        let dir = TempDir::new("earlier-notes-ahead");
        let mut store = store(&dir);
        let owner = store.owner(FIXTURE_TASKS.name).unwrap();
        let earlier = |event_id: u64| EarlierNote {
            event_id,
            agent: AGENT.to_owned(),
            about: TASK.to_owned(),
            text: "noted".to_owned(),
            at: "2026-10-01T00:00:00.000Z".to_owned(),
        };
        let refused = store
            .write(|w| w.file_earlier_notes(owner, &[earlier(4), earlier(11)]))
            .map_err(|e| match e {
                AppendError::Refused { reason, .. } => reason,
                other => format!("{other:?}"),
            });
        assert_eq!(
            (refused, filed(&store)),
            (
                Err("its event is after the store's latest".to_owned()),
                vec![]
            )
        );
    }
}
