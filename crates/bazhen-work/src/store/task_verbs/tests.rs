//! The task verbs' writes, over rows laid down as the projections leave them.

use bazhen_core::task::Refusal;
use bazhen_protocol::task_events::AssignmentEndedReason;

use super::*;
use crate::store::task_reads::tests::{Held, Row, agent, asgn, holding, role, task};
use crate::testing::{hides_the_secret, on_store, system};

fn note(caller: Option<u8>, on: u8, key: &str, text: &str) -> NewNote {
    NewNote {
        caller: caller.map(agent),
        task: task(on),
        key: key.to_owned(),
        text: text.to_owned(),
        handoff: false,
    }
}

/// Task 1, open and owned by agent 1, with agent 2 its worker; task 2 done.
fn tasks() -> [Row; 3] {
    [
        Row::Task(1, "open", Some(1), None, None, 1),
        Row::Asgn(1, 1, 2, "worker", None, None, 2),
        Row::Task(2, "done", None, None, None, 3),
    ]
}

/// How the store refused the verb, or `None` when it didn't.
fn refusal<T>(done: Result<T, TaskVerbError>) -> Option<Refusal> {
    match done {
        Err(TaskVerbError::Refused(refused)) => Some(refused.refusal),
        _ => None,
    }
}

impl Held {
    fn note(&self, note: &NewNote) -> Result<TaskCommandResponse, TaskVerbError> {
        let caller = note.caller.clone();
        let acting = crate::testing::acting(&self.daemon, caller.as_ref());
        self.daemon
            .runtime
            .block_on(note_task(&acting, note.clone()))
    }

    /// What `job` answers, written as `caller`'s doing, the human's as `None`.
    fn writing<T: Send + 'static>(
        &self,
        caller: Option<u8>,
        job: impl FnOnce(&LayerTx<'_>) -> Result<T, AppendError> + Send + 'static,
    ) -> Result<T, AppendError> {
        self.daemon
            .runtime
            .block_on(self.acting(caller).write(job))
            .unwrap()
    }

    /// The kind and actor of event `event`.
    fn event(&self, event: u64) -> (String, String) {
        let id = i64::try_from(event).unwrap();
        on_store(&self.daemon, move |store| {
            store
                .write(|w| {
                    w.connection().query_row(
                        "SELECT type, actor FROM events WHERE id = ?",
                        [id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                })
                .unwrap()
        })
    }

    /// Each assignment's state and why it ended, in order of its id.
    fn ends(&self) -> Vec<(String, String)> {
        self.read(|reads| {
            reads
                .0
                .query_map(
                    "SELECT state, end_reason FROM assignments ORDER BY id",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap()
        })
    }
}

#[test]
fn notes_a_task_with_the_role_its_agent_holds_there_and_none_for_the_human_or_an_owner() {
    let store = holding(&tasks());
    let handoff = NewNote {
        handoff: true,
        ..note(Some(2), 1, "k1", "tests pass")
    };
    let answers = [
        store.note(&handoff).unwrap(),
        store.note(&note(None, 1, "k2", "looks good")).unwrap(),
        store.note(&note(Some(1), 1, "k3", "ship it")).unwrap(),
    ];
    let notes = store.reads().task_detail(&task(1)).unwrap().unwrap().notes;
    assert_eq!(
        notes
            .iter()
            .map(|n| (
                n.event_id,
                n.agent_id.clone(),
                n.role.clone(),
                n.text.as_str(),
                n.handoff
            ))
            .collect::<Vec<_>>(),
        [
            (
                answers[0].event_ids[0],
                Some(agent(2)),
                Some(role("worker")),
                "tests pass",
                true
            ),
            (answers[1].event_ids[0], None, None, "looks good", false),
            (
                answers[2].event_ids[0],
                Some(agent(1)),
                None,
                "ship it",
                false
            ),
        ]
    );
}

#[test]
fn files_each_note_an_agent_writes_with_the_core_as_its_headline_and_none_of_the_human_s() {
    let store = holding(&tasks());
    let answers = [
        store.note(&note(Some(2), 1, "k1", "tests pass")).unwrap(),
        store.note(&note(None, 1, "k2", "looks good")).unwrap(),
        store.note(&note(Some(1), 1, "k3", "ship it")).unwrap(),
    ];
    let filed: Vec<(i64, String, String, String)> = on_store(&store.daemon, |store| {
        store
            .write(|w| {
                w.connection()
                    .prepare(
                        "SELECT event_id, agent_session_id, about, text FROM agent_notes
                         ORDER BY event_id",
                    )?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                    .collect()
            })
            .unwrap()
    });
    let filing = |answer: &TaskCommandResponse, by: u8, text: &str| {
        (
            i64::try_from(answer.event_ids[0]).unwrap(),
            agent(by).to_string(),
            task(1).to_string(),
            text.to_owned(),
        )
    };
    assert_eq!(
        filed,
        [
            filing(&answers[0], 2, "tests pass"),
            filing(&answers[2], 1, "ship it"),
        ]
    );
}

#[test]
fn refuses_a_note_from_an_agent_off_the_task_or_on_a_finished_one_and_records_nothing() {
    let store = holding(&tasks());
    let refused = [
        store.note(&note(Some(3), 1, "k1", "x")),
        store.note(&note(None, 2, "k2", "x")),
    ]
    .map(refusal);
    assert_eq!(refused, [Some(Refusal::Forbidden), Some(Refusal::Conflict)]);
    assert_eq!(store.count("SELECT count(*) FROM task_notes"), 0);
}

#[test]
fn refuses_a_note_from_an_agent_that_cant_act_or_on_no_task() {
    let store = holding(&tasks());
    store.execute(&format!(
        "UPDATE agent_sessions SET state = 'closed' WHERE id = '{}';",
        agent(2)
    ));
    assert_eq!(
        [
            store.note(&note(Some(2), 1, "k1", "x")),
            store.note(&note(None, 9, "k2", "x")),
        ]
        .map(|done| done.err().map(|err| err.to_string())),
        [
            Some(format!("no agent {} that is open", agent(2))),
            Some(format!("no task {}", task(9))),
        ]
    );
}

#[test]
fn answers_a_key_used_again_with_its_first_answer_and_refuses_it_for_another_note() {
    let store = holding(&tasks());
    let first = store.note(&note(None, 1, "k1", "once")).unwrap();
    assert_eq!(store.note(&note(None, 1, "k1", "once")).unwrap(), first);
    assert!(matches!(
        store.note(&note(None, 1, "k1", "twice")),
        Err(TaskVerbError::Once(OnceError::Conflict(key))) if key == "k1"
    ));
    assert_eq!(
        store
            .reads()
            .task_detail(&task(1))
            .unwrap()
            .unwrap()
            .notes
            .len(),
        1
    );
}

#[test]
fn grants_a_role_under_the_assignment_given_and_counts_its_agent_as_having_held_it() {
    let store = holding(&tasks());
    let (granted, event) = store
        .writing(Some(2), |tx| {
            grant(
                tx,
                &NewGrant {
                    task: &task(1),
                    agent: &agent(3),
                    role: &role("reviewer"),
                    parent: Some(asgn(1)),
                },
            )
        })
        .unwrap();
    let view = store.reads().task_view(&task(1)).unwrap().unwrap();
    let held = view.active.iter().find(|a| a.id == granted).unwrap();
    assert_eq!(
        (
            &held.agent_id,
            held.role.as_str(),
            &held.parent_assignment_id
        ),
        (&agent(3), "reviewer", &Some(asgn(1)))
    );
    assert_eq!(store.reads().granters(&granted).unwrap(), [agent(2)]);
    assert_eq!(
        store.event(event),
        (
            "assignment.granted".to_owned(),
            agent(2).as_str().to_owned()
        )
    );
}

#[test]
fn says_an_agent_has_held_a_role_it_holds_or_held_on_any_task_and_no_other() {
    let store = holding(&[
        Row::Task(1, "open", None, None, None, 1),
        Row::Asgn(1, 1, 2, "worker", None, None, 2),
        Row::Asgn(2, 1, 3, "lead", None, Some("completed"), 3),
    ]);
    let held = |n, key: &'static str| {
        store.read(move |reads| reads.has_held(&agent(n), &role(key)).unwrap())
    };
    assert_eq!(
        [
            held(2, "worker"),
            held(3, "lead"),
            held(2, "lead"),
            held(4, "worker")
        ],
        [true, true, false, false]
    );
}

#[test]
fn ends_an_assignment_and_those_under_it_and_refuses_one_already_ended() {
    let store = holding(&[
        Row::Task(1, "open", None, None, None, 1),
        Row::Asgn(1, 1, 1, "lead", None, None, 2),
        Row::Asgn(2, 1, 2, "worker", Some(1), None, 3),
    ]);
    let event = store
        .writing(Some(3), |tx| {
            end_assignment(tx, &asgn(1), AssignmentEndedReason::Unassigned)
        })
        .unwrap();
    assert_eq!(
        (store.ends(), store.event(event).1),
        (
            vec![
                ("ended".to_owned(), "unassigned".to_owned()),
                ("ended".to_owned(), "parent_ended".to_owned()),
            ],
            agent(3).as_str().to_owned()
        )
    );
    let again = store.writing(None, |tx| {
        end_assignment(tx, &asgn(1), AssignmentEndedReason::Unassigned)
    });
    assert!(
        matches!(again, Err(AppendError::Refused { .. })),
        "{again:?}"
    );
}

#[test]
fn finishes_a_task_with_its_note_ending_those_on_it_and_under_them_and_refuses_it_finished() {
    let store = holding(&[
        Row::Task(1, "open", None, None, None, 1),
        Row::Asgn(1, 1, 1, "lead", None, None, 2),
        Row::Task(2, "open", Some(1), Some(1), Some(1), 3),
        Row::Asgn(2, 2, 2, "worker", Some(1), None, 4),
    ]);
    let event = store
        .writing(Some(1), |tx| {
            finish_task(tx, &task(1), TaskOutcome::Done, Some("shipped"))
        })
        .unwrap();
    let (state, note): (String, Option<String>) = store.read(|reads| {
        reads
            .0
            .query_row(
                "SELECT state, note FROM tasks WHERE id = ?",
                [task(1).as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    });
    assert_eq!(
        (store.ends(), state, note, store.event(event).1),
        (
            vec![
                ("ended".to_owned(), "task_finished".to_owned()),
                ("ended".to_owned(), "parent_ended".to_owned()),
            ],
            "done".to_owned(),
            Some("shipped".to_owned()),
            agent(1).as_str().to_owned()
        )
    );
    let again = store.writing(None, |tx| {
        finish_task(tx, &task(1), TaskOutcome::Cancelled, None)
    });
    assert!(
        matches!(again, Err(AppendError::Refused { .. })),
        "{again:?}"
    );
}

/// Task 1's state, note, whether it has a time it finished, owner and the assignment it was
/// delegated from.
type Standing = (String, Option<String>, bool, Option<String>, Option<String>);

fn standing(held: &Held) -> Standing {
    held.read(|reads| {
        reads
            .0
            .query_row(
                "SELECT state, note, finished_at IS NOT NULL, owner_agent_id, delegated_from
                 FROM tasks WHERE id = ?",
                [task(1).as_str()],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap()
    })
}

fn reopened(owner: Option<u8>, from: Option<u8>, note: Option<&str>) -> TaskReopened {
    TaskReopened {
        owner_agent_id: owner.map(agent),
        delegated_from: from.map(asgn),
        note: note.map(str::to_owned),
    }
}

#[test]
fn opens_a_done_and_a_cancelled_task_again_with_its_giver_and_no_end_and_refuses_an_open_one() {
    let store = holding(&[
        Row::Task(1, "open", Some(1), None, None, 1),
        Row::Asgn(1, 1, 2, "worker", None, None, 2),
    ]);
    let mut seen = Vec::new();
    for (outcome, to) in [
        (TaskOutcome::Done, reopened(Some(2), Some(1), None)),
        (TaskOutcome::Cancelled, reopened(None, None, Some("again"))),
    ] {
        store
            .writing(None, move |tx| {
                finish_task(tx, &task(1), outcome, Some("shipped"))
            })
            .unwrap();
        seen.push(standing(&store));
        store
            .writing(None, move |tx| reopen_task(tx, &task(1), None, to))
            .unwrap();
        seen.push(standing(&store));
    }
    let row = |state: &str, note: Option<&str>, owner: Option<u8>, from: Option<u8>| {
        (
            state.to_owned(),
            note.map(str::to_owned),
            note.is_some(),
            owner.map(|n| agent(n).to_string()),
            from.map(|n| asgn(n).to_string()),
        )
    };
    assert_eq!(
        seen,
        [
            row("done", Some("shipped"), Some(1), None),
            row("open", None, Some(2), Some(1)),
            row("cancelled", Some("shipped"), Some(2), Some(1)),
            row("open", None, None, None),
        ]
    );
    let again = store.writing(None, |tx| {
        reopen_task(tx, &task(1), None, reopened(Some(1), None, None))
    });
    assert!(
        matches!(again, Err(AppendError::Refused { .. })),
        "{again:?}"
    );
    assert_eq!(standing(&store), row("open", None, None, None));
}

#[test]
fn keeps_what_to_change_as_a_note_of_whoever_opened_the_task_and_no_agent_s_headline() {
    let store = holding(&[Row::Task(1, "done", Some(1), None, None, 1)]);
    let event = store
        .writing(Some(1), |tx| {
            reopen_task(
                tx,
                &task(1),
                Some(&agent(1)),
                reopened(Some(1), None, Some("use the new flag")),
            )
        })
        .unwrap();
    let notes = store.reads().task_detail(&task(1)).unwrap().unwrap().notes;
    assert_eq!(
        notes
            .iter()
            .map(|n| (
                n.event_id,
                n.agent_id.clone(),
                n.role.clone(),
                n.text.as_str(),
                n.handoff
            ))
            .collect::<Vec<_>>(),
        [(event, Some(agent(1)), None, "use the new flag", false)]
    );
    let headlines: i64 = on_store(&store.daemon, |store| {
        store
            .write(|w| {
                w.connection()
                    .query_row("SELECT count(*) FROM agent_notes", (), |row| row.get(0))
            })
            .unwrap()
    });
    assert_eq!(headlines, 0);
}

#[test]
fn moves_a_task_to_another_owner_as_the_doing_of_whoever_writes() {
    let store = holding(&tasks());
    let moved = |held: &Held| {
        held.read(|reads| {
            reads
                .0
                .query_row(
                    "SELECT owner_agent_id, delegated_from FROM tasks WHERE id = ?",
                    [task(1).as_str()],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .unwrap()
        })
    };
    let by_system = store
        .daemon
        .runtime
        .block_on(
            system(&store.daemon)
                .write(|tx| change_owner(tx, &task(1), Some(agent(3)), Some(asgn(1)))),
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        (moved(&store), store.event(by_system).1),
        (
            (agent(3).as_str().to_owned(), asgn(1).as_str().to_owned()),
            "system".to_owned()
        )
    );
    let by_caller = store
        .writing(Some(2), |tx| {
            change_owner(tx, &task(1), Some(agent(4)), Some(asgn(1)))
        })
        .unwrap();
    assert_eq!(store.event(by_caller).1, agent(2).as_str());
}

#[test]
fn a_new_note_shows_how_long_it_is_but_never_the_text() {
    let new = note(None, 1, "k1", "export TOKEN=s3cret");
    hides_the_secret(&new, &["text: 19", "\"k1\""]);
}
