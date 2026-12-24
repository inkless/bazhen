//! The `programs` view: each program as `config.toml` and its file are now, beside what a paired
//! device confirmed.

use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::views::{
    JsonObject, PROGRAM_CHANGES_SHOWN, ProgramChangeRow, ProgramRow, ProgramState, ProgramsFields,
    ProgramsLists, ProgramsView, ViewBody,
};
use bazhen_store::{ProgramChange, Reads, ViewerClass};

use super::{BuildError, Inputs, body_of};
use crate::config::NamedProgram;
use crate::programs::Programs;

pub(super) fn build(
    reads: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    body_of(&view(reads, &inputs.programs)?)
}

fn view(reads: Reads<'_>, programs: &Programs) -> Result<ProgramsView, BuildError> {
    let newest = reads.newest_program_changes()?;
    let of = |name: &str| newest.iter().find(|change| change.name == name);
    let named = programs
        .named()
        .named
        .iter()
        .map(|(name, entry)| named_row(programs, name, entry, of(name)));
    let unnamed = newest
        .iter()
        .filter(|change| !change.stopped && !programs.named().named.contains_key(&change.name))
        .map(|change| ProgramRow {
            id: change.name.clone(),
            state: ProgramState::Unnamed,
            problem: None,
            file: Some(change.file.clone()),
            time_limit_seconds: Some(change.time_limit_seconds),
            runs: true,
        });
    let mut rows: Vec<ProgramRow> = named.chain(unnamed).collect();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    let changes = reads
        .latest_program_changes(PROGRAM_CHANGES_SHOWN)?
        .into_iter()
        .map(change_row)
        .collect::<Result<_, _>>()?;
    Ok(ProgramsView {
        fields: ProgramsFields {
            problem: programs.named().problem.clone(),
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
) -> ProgramRow {
    let now = entry
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|program| Ok((program, programs.sha256_now(name, program)?)));
    let state = match (&now, newest) {
        (Err(_), _) => ProgramState::Unusable,
        (Ok(_), None) => ProgramState::Unconfirmed,
        (Ok(_), Some(newest)) if newest.stopped => ProgramState::Stopped,
        (Ok((program, sha256)), Some(newest))
            if newest.file == program.file
                && newest.time_limit_seconds == program.time_limit_seconds
                && newest.sha256 == *sha256 =>
        {
            ProgramState::Confirmed
        }
        (Ok(_), Some(_)) => ProgramState::Changed,
    };
    let entry = entry.as_ref().ok();
    ProgramRow {
        id: name.to_owned(),
        state,
        problem: now.err(),
        file: entry.map(|program| program.file.clone()),
        time_limit_seconds: entry.map(|program| program.time_limit_seconds),
        runs: newest.is_some_and(|newest| !newest.stopped),
    }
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
