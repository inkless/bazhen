//! The `programs` view: each program as `config.toml` and its file are now, beside what a paired
//! device confirmed.

use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::views::{
    JsonObject, PROGRAM_CHANGES_SHOWN, ProgramChangeRow, ProgramConfirmation, ProgramPart,
    ProgramRow, ProgramState, ProgramsFields, ProgramsLists, ProgramsView, ViewBody,
};
use bazhen_store::{ProgramChange, Reads, ViewerClass};

use super::{BuildError, Inputs, body_of};
use crate::answers::ANSWERS_FILE;
use crate::config::NamedProgram;
use crate::programs::{Programs, asks_by, is_altered};

pub(super) fn build(
    reads: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    viewer: ViewerClass,
) -> Result<ViewBody, BuildError> {
    body_of(&view(reads, &inputs.programs, viewer)?)
}

fn view(
    reads: Reads<'_>,
    programs: &Programs,
    viewer: ViewerClass,
) -> Result<ProgramsView, BuildError> {
    let newest = reads.newest_program_changes()?;
    let of = |name: &str| newest.iter().find(|change| change.name == name);
    let entries = programs.entries();
    let named = entries
        .iter()
        .map(|(name, entry)| named_row(programs, name, entry, of(name)))
        .collect::<Result<Vec<_>, BuildError>>()?;
    let unnamed = newest
        .iter()
        .filter(|change| !change.stopped && !entries.contains_key(&change.name))
        .map(|change| {
            Ok(ProgramRow {
                id: change.name.clone(),
                state: ProgramState::Unnamed,
                changed: Vec::new(),
                problem: None,
                file: Some(change.file.clone()),
                time_limit_seconds: Some(change.time_limit_seconds),
                confirmation: in_force(Some(change))?,
                altered: false,
            })
        })
        .collect::<Result<Vec<_>, BuildError>>()?;
    let mut rows = [named, unnamed].concat();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    for row in &mut rows {
        let held = reads.program_in_force(&row.id)?;
        row.altered = held.as_ref().is_some_and(is_altered);
        if row.id == ANSWERS_FILE {
            row.time_limit_seconds = None;
        }
    }
    let changes = reads
        .latest_program_changes(PROGRAM_CHANGES_SHOWN)?
        .into_iter()
        .map(change_row)
        .collect::<Result<_, _>>()?;
    Ok(ProgramsView {
        fields: ProgramsFields {
            problem: programs.problem().cloned(),
            may_act: viewer == ViewerClass::Device,
            asked: Some(
                asks_by(
                    reads.program_in_force(ANSWERS_FILE)?.as_ref(),
                    programs.asked(),
                )
                .in_words(programs.asked()),
            ),
            asked_file: programs.list_file(),
        },
        lists: ProgramsLists {
            programs: rows,
            changes,
        },
    })
}

/// The row of a program `config.toml` names, whose newest confirmation or stop is `newest`.
fn named_row(
    programs: &Programs,
    name: &str,
    entry: &Result<NamedProgram, String>,
    newest: Option<&ProgramChange>,
) -> Result<ProgramRow, BuildError> {
    let now = entry
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|program| Ok((program, programs.sha256_now(name, program)?)));
    let changed = match (&now, newest) {
        (Ok((program, sha256)), Some(newest)) if !newest.stopped => {
            changed_parts(program, sha256, newest)
        }
        _ => Vec::new(),
    };
    let state = match (&now, newest) {
        (Err(_), _) => ProgramState::Unusable,
        (Ok(_), None) => ProgramState::Unconfirmed,
        (Ok(_), Some(newest)) if newest.stopped => ProgramState::Stopped,
        (Ok(_), Some(_)) if changed.is_empty() => ProgramState::Confirmed,
        (Ok(_), Some(_)) => ProgramState::Changed,
    };
    let entry = entry.as_ref().ok();
    Ok(ProgramRow {
        id: name.to_owned(),
        state,
        changed,
        problem: now.err(),
        file: entry.map(|program| program.file.clone()),
        time_limit_seconds: entry.map(|program| program.time_limit_seconds),
        confirmation: in_force(newest)?,
        altered: false,
    })
}

/// What of `program`, whose text hashes to `sha256`, isn't as `confirmed`.
fn changed_parts(
    program: &NamedProgram,
    sha256: &str,
    confirmed: &ProgramChange,
) -> Vec<ProgramPart> {
    [
        (confirmed.sha256 != sha256, ProgramPart::Text),
        (confirmed.file != program.file, ProgramPart::Path),
        (
            confirmed.time_limit_seconds != program.time_limit_seconds,
            ProgramPart::TimeLimit,
        ),
    ]
    .into_iter()
    .filter_map(|(differs, part)| differs.then_some(part))
    .collect()
}

/// The confirmation `newest` is, unless it is a stop.
fn in_force(newest: Option<&ProgramChange>) -> Result<Option<ProgramConfirmation>, BuildError> {
    newest
        .filter(|newest| !newest.stopped)
        .map(|confirmed| {
            Ok(ProgramConfirmation {
                at: confirmed.at.clone(),
                device_id: DeviceId::parse(&confirmed.device_id).ok_or(BuildError::Shape)?,
                device_name: confirmed.device_name.clone(),
                device_paired_at: confirmed.device_paired_at.clone(),
            })
        })
        .transpose()
}

fn change_row(change: ProgramChange) -> Result<ProgramChangeRow, BuildError> {
    Ok(ProgramChangeRow {
        id: change.id.to_string(),
        name: change.name,
        stopped: change.stopped,
        file: change.file,
        at: change.at,
        device_id: DeviceId::parse(&change.device_id).ok_or(BuildError::Shape)?,
        device_name: change.device_name,
        device_paired_at: change.device_paired_at,
    })
}

#[cfg(test)]
mod tests;
