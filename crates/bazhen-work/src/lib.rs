//! The work layer: the AI workflow the daemon's core doesn't know, joined to the daemon in its
//! binary through `bazhen_daemon::layer`. It brings nothing yet; its tables, events, routes and
//! work move here from the core a step at a time.

mod attention;
#[cfg(test)]
mod commute;
mod config;
#[cfg(test)]
mod daemon;
mod earlier_notes;
mod events;
pub mod fuzzed;
mod link_script;
mod mail;
mod migrations;
mod names_made;
mod notebook;
mod projects;
mod questions;
mod reminders;
mod roles;
mod starts_in;
mod state;
mod store;
mod tables;
mod task_lift;
mod task_mail;
mod task_verbs;
mod task_wait;
mod tasks;
mod telling;
#[cfg(test)]
mod testing;
mod views;

pub use link_script::{LinksScriptAnswer, check_links};
pub use projects::{
    ChangeProjectFolderRequest, ChooseProjectPrefixRequest, CreateProjectRequest,
    ForgetProjectRequest, MoveProjectRequest, PROJECT_FOLDER_MAX_BYTES, PROJECT_NAME_MAX_CHARS,
    Project, ProjectCommandResponse, ProjectId, SetProjectWorktreesRequest,
};
pub use task_verbs::escalate::{AnswerEscalationRequest, PassEscalationRequest};
pub use task_verbs::link::{
    LINK_ADDRESS_MAX_CHARS, LINK_LABELS_MAX, LINK_WORDS_MAX_CHARS, LINKS_MAX, LinkTaskRequest,
};
pub use task_verbs::reopen::{ReopenTaskRequest, ReopenTaskResponse};
pub use task_verbs::set::{SetTaskRequest, WAITS_ON_MAX};
pub use task_verbs::start::StartTaskRequest;
pub use views::{
    ASSIGNMENTS, ASSIGNMENTS_SHOWN, AVAILABLE_SHOWN, AssignmentsArgs, AssignmentsFields,
    AssignmentsLists, AssignmentsView, AvailableTaskRow, BRIEF_MAX_BYTES, FINISH_NOTE_MAX_BYTES,
    FINISHED_SHOWN, FinishedTaskRow, HELD_SHOWN, HOLDERS_SHOWN, HeldTaskRow, LINKS_SHOWN, LinkChip,
    NOTE_MAX_BYTES, OpenBelowRow, PREFIX, PROJECTS, PROJECTS_SHOWN, PUT_OFF_SHOWN, PrefixArgs,
    PrefixFields, PrefixLists, PrefixView, ProjectRow, ProjectsArgs, ProjectsFields, ProjectsLists,
    ProjectsView, SubtaskRow, TASK, TASK_ROWS_SHOWN, TASK_TITLE_MAX_BYTES, TASKS, TITLE_MAX_BYTES,
    TaskArgs, TaskAssignmentRow, TaskCard, TaskHolder, TaskHolderRow, TaskLinkRow, TaskNoteRow,
    TaskPage, TaskPageFields, TaskPageLists, TaskPastRow, TaskStands, TaskWait, TasksArgs,
    TasksFields, TasksLists, TasksView, WAITS_SHOWN,
};

use bazhen_daemon::layer::Layer;

/// What the layer does as the daemon starts, before it takes any command: files the notes agents
/// wrote before it filed each with the core, makes a project of each name agents ran under before only
/// the human's were projects, gives No project its place, gives each task without a short id one,
/// then lifts what the store was left holding stranded.
fn at_start(
    tx: &bazhen_daemon::layer::StartTx<'_, '_>,
) -> Result<(), bazhen_daemon::layer::HookError> {
    earlier_notes::file(tx)?;
    names_made::make(tx)?;
    store::projects::place_no_project(tx)?;
    store::short_ids::number_tasks(tx)?;
    task_lift::at_start(tx)
}

/// What the layer does as an agent closes: ends what it held, then asks whoever is next what waited
/// for it to answer.
fn on_close(
    tx: &bazhen_daemon::layer::LayerTx<'_>,
    agent: &bazhen_daemon::layer::AgentId,
    ended: u64,
) -> Result<Vec<u64>, bazhen_daemon::layer::HookError> {
    let event_ids = task_lift::on_close(tx, agent, ended)?;
    questions::on_close(tx, agent)?;
    Ok(event_ids)
}

/// Starts what the layer does beside the daemon: it counts what is left to the agents asked a
/// question, and asks the human's links script.
fn start(
    core: bazhen_daemon::layer::WorkCore,
    stop: tokio_util::sync::CancellationToken,
    tracker: &tokio_util::task::TaskTracker,
) {
    questions::start(core.clone(), stop.clone(), tracker);
    link_script::start(core, stop, tracker);
}

/// The work layer, as the daemon's binary hands it to the core.
#[must_use]
pub const fn layer() -> Layer {
    Layer {
        owns: tables::OWNS,
        scratch: tables::SCRATCH,
        adopts: tables::ADOPTS,
        migrations: migrations::MIGRATIONS,
        events: events::EVENTS,
        attention: attention::KINDS,
        on_close: Some(on_close),
        on_attention: Some(attention::on_attention),
        at_start: Some(at_start),
        start,
        asked: Some(questions::LISTS),
        routes: task_verbs::routes,
        agent_open: task_verbs::AGENT_OPEN,
        told: Some(roles::told),
        mail: Some(mail::word),
        reminds: Some(reminders::reminds),
        folder: Some(notebook::folder),
        project: Some(starts_in::project),
        keep: &notebook::KEEP,
        waits: task_wait::WAITS,
        views: views::VIEWS,
        state: Some(state::STATE),
        ..Layer::named("work")
    }
}
