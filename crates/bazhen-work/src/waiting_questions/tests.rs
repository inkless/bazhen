//! Asking the human what waited for another agent, as the daemon starts.

use crate::store::task_reads::tests::{agent, holding, task};
use crate::testing::on_store;

#[test]
fn asks_the_human_once_each_question_still_waiting_whose_asker_is_there() {
    let held = holding(&[]);
    held.execute(&format!(
        "UPDATE agent_sessions SET state = 'closed' WHERE id = '{gone}';
         INSERT INTO questions (id, agent_id, task_id, text, asked_at, attention_id, ended_at)
           VALUES ('attn_2', '{asker}', NULL, 'Which port?', 't', NULL, NULL),
                  ('attn_1', '{asker}', '{task}', 'Pin it?

- yes', 't', NULL, NULL),
                  ('attn_3', '{gone}', NULL, 'Anyone?', 't', NULL, NULL),
                  ('attn_4', '{asker}', NULL, 'The human has it?', 't', 'attn_4', NULL),
                  ('attn_5', '{asker}', NULL, 'Answered?', 't', NULL, 't');",
        asker = agent(1),
        gone = agent(2),
        task = task(1),
    ));
    let asked = || {
        held.daemon.try_start_hooks(&[crate::layer()]).unwrap();
        on_store(&held.daemon, |store| {
            store
                .write(|w| {
                    let db = w.connection();
                    let open: Vec<(String, String)> = db
                        .prepare(
                            "SELECT agent_session_id, summary FROM attention_items
                             WHERE state = 'open' ORDER BY rowid",
                        )?
                        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect::<rusqlite::Result<_>>()?;
                    Ok::<_, rusqlite::Error>(open)
                })
                .unwrap()
        })
    };
    let once = asked();
    let of = |text: &str| (agent(1).to_string(), text.to_owned());
    assert_eq!(once, [of("Pin it?\n\n- yes"), of("Which port?")]);
    assert_eq!(asked(), once);
}
