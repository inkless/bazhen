//! Filing the notes kept aside, as the daemon starts.

use crate::store::task_reads::tests::{agent, holding, task};
use crate::testing::on_store;

#[test]
fn files_at_start_each_note_kept_aside_at_its_kept_time_its_event_gone_and_keeps_none_aside() {
    let held = holding(&[]);
    let gone = "agent_0190a1b2c3d47abc8def0123456789ff";
    let rows = [
        (998, gone, "a gone agent's"),
        (999, agent(1).as_str(), "its event gone"),
    ]
    .map(|(event, agent, text)| (event, agent.to_owned(), task(1).to_string(), text));
    on_store(&held.daemon, move |store| {
        store
            .write(|w| {
                // A later event, so the notes' events read as retired.
                w.connection().execute(
                    "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor,
                       payload)
                     SELECT 1000, id, '2026-11-21T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}'
                     FROM host",
                    [],
                )?;
                for (event, agent, about, text) in &rows {
                    w.connection().execute(
                        "INSERT INTO agent_notes_to_file (event_id, agent_session_id, task_id,
                           text, at) VALUES (?, ?, ?, ?, '2026-10-01T00:00:00.000Z')",
                        (event, agent, about, text),
                    )?;
                }
                Ok::<_, rusqlite::Error>(())
            })
            .unwrap();
    });
    held.daemon.try_start_hooks(&[crate::layer()]).unwrap();
    let (filed, aside) = on_store(&held.daemon, |store| {
        store
            .write(|w| {
                let filed: Vec<(i64, String, String, String, String)> = w
                    .connection()
                    .prepare("SELECT event_id, agent_session_id, about, text, at FROM agent_notes")?
                    .query_map([], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                let aside: i64 = w.connection().query_row(
                    "SELECT count(*) FROM agent_notes_to_file",
                    [],
                    |r| r.get(0),
                )?;
                Ok::<_, rusqlite::Error>((filed, aside))
            })
            .unwrap()
    });
    assert_eq!(
        (filed, aside),
        (
            vec![(
                999,
                agent(1).to_string(),
                task(1).to_string(),
                "its event gone".to_owned(),
                "2026-10-01T00:00:00.000Z".to_owned()
            )],
            0
        )
    );
}
