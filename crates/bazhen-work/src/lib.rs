//! The work layer: the AI workflow the daemon's core doesn't know, joined to the daemon in its
//! binary through `bazhen_daemon::layer`. It brings nothing yet; its tables, events, routes and
//! work move here from the core a step at a time.

mod agent_end;
mod agent_files;
mod alerts;
mod asked_pages;
mod attention;
#[cfg(test)]
mod commute;
mod config;
#[cfg(test)]
mod daemon;
mod earlier_notes;
mod events;
pub mod fuzzed;
mod going_back;
mod link_script;
mod made_page;
mod mail;
mod migrations;
mod names_made;
mod notebook;
mod notebook_file;
mod notebook_level;
mod notebook_opened;
mod notebook_pins;
mod notes_folder;
mod page_answers;
mod page_decisions;
mod plugin_parts;
mod presets;
mod projects;
mod reminders;
mod search;
mod skills;
mod spending;
mod starts_in;
mod state;
mod store;
mod tables;
mod task_mail;
mod task_verbs;
mod task_wait;
mod tasks;
mod telling;
#[cfg(test)]
mod testing;
mod views;
mod waiting_questions;
mod whole_notebook;

pub use bazhen_protocol::agents::NOTES_FOLDER_MAX_CHARS;
pub use going_back::{CARRIED, NewTask, tasks_since};
pub use link_script::{LinksScriptAnswer, check_links};
pub use made_page::{AskMadePageRequest, MadePage, MadePageRun, MadePageRunEnd};
pub use notebook_file::{FolderTask, NotebookFile, NotebookFolder};
pub use notebook_level::{NotebookLevel, NotebookRow, NotebookRowFile, NotebookRowKind};
pub use notebook_opened::{
    NOTEBOOK_ADDRESS_MAX_CHARS, NotebookOpened, OpenNotebookRequest, OpenNotebookResponse,
    OpenedFile,
};
pub use notebook_pins::{PinNotebookRequest, PinNotebookResponse};
pub use notes_folder::{AgentNotesFolder, SetAgentNotesFolderRequest};
pub use page_answers::{AnswerPageRequest, AnswerPageResponse, PageAnswer};
pub use page_decisions::{PageDecision, PageDecisions, PageMistake, PageOption, PageQuestion};
pub use projects::{
    ChangeProjectFolderRequest, ChooseProjectPrefixRequest, CreateProjectRequest,
    ForgetProjectRequest, MoveProjectRequest, PROJECT_FOLDER_MAX_BYTES, PROJECT_NAME_MAX_CHARS,
    Project, ProjectCommandResponse, ProjectId, SetProjectRequest, SetProjectWorktreesRequest,
};
pub use search::{
    FileKind, SEARCH_CALLED_MAX_CHARS, SEARCH_FILES_SHOWN, SEARCH_FIND_MAX_CHARS,
    SEARCH_LINE_MAX_CHARS, SEARCH_PAGE, Search, SearchCounts, SearchElsewhere, SearchFile,
    SearchHit, SearchName, SearchNamed, SearchPart, SearchResult, SearchStands, SearchTask,
};
pub use spending::{
    SPENDING_AGENTS, SPENDING_AGENTS_MAX, Spending, SpendingAgent, SpendingAmount, SpendingDay,
    SpendingProject,
};
pub use task_verbs::link::{
    LINK_ADDRESS_MAX_CHARS, LINK_LABELS_MAX, LINK_WORDS_MAX_CHARS, LINKS_MAX, LinkTaskRequest,
};
pub use task_verbs::reopen::{ReopenTaskRequest, ReopenTaskResponse};
pub use task_verbs::set::{SetTaskRequest, WAITS_ON_MAX};
pub use task_verbs::start::StartTaskRequest;
pub use views::{
    ASKED_DECISIONS_SHOWN, ASKED_PAGES, ASKED_PAGES_SHOWN, ASSIGNMENTS, ASSIGNMENTS_SHOWN,
    AVAILABLE_SHOWN, AskedDecisionRow, AskedPageRow, AskedPagesArgs, AskedPagesFields,
    AskedPagesLists, AskedPagesView, AssignmentsArgs, AssignmentsFields, AssignmentsLists,
    AssignmentsView, AvailableTaskRow, BRIEF_MAX_BYTES, FIND_MAX_CHARS, FINISH_NOTE_MAX_BYTES,
    FINISHED_SHOWN, FinishedTaskRow, HELD_SHOWN, HOLDERS_SHOWN, HeldTaskRow, LINK_LABELS_SHOWN,
    LINKS_SHOWN, LinkChip, ListedTask, NOTE_MAX_BYTES, OpenBelowRow, PREFIX, PROJECTS,
    PROJECTS_SHOWN, PUT_OFF_SHOWN, PrefixArgs, PrefixFields, PrefixLists, PrefixView, ProjectRow,
    ProjectsArgs, ProjectsFields, ProjectsLists, ProjectsView, SUBTASKS_SHOWN, SubtaskRow, TASK,
    TASK_ROWS_SHOWN, TASK_TITLE_MAX_BYTES, TASKS, TASKS_PAGE, TITLE_MAX_BYTES, TaskArgs,
    TaskAssignmentRow, TaskCard, TaskHolder, TaskHolderRow, TaskLinkRow, TaskList, TaskNoteRow,
    TaskPage, TaskPageFields, TaskPageLists, TaskPastRow, TaskStands, TaskWait, TasksArgs,
    TasksFields, TasksLists, TasksView, WAITS_SHOWN,
};
pub use whole_notebook::Notebook;

use bazhen_daemon::layer::Layer;

/// What the layer does as the daemon starts, before it takes any command: files the notes agents
/// wrote before it filed each with the core, makes a project of each name agents ran under before only
/// the human's were projects, asks the human what waited for another agent, gives No project its
/// place, gives each task without a short id one, then ends what agents that have ended still hold.
fn at_start(
    tx: &bazhen_daemon::layer::StartTx<'_, '_>,
) -> Result<(), bazhen_daemon::layer::HookError> {
    earlier_notes::file(tx)?;
    names_made::make(tx)?;
    waiting_questions::ask(tx)?;
    store::projects::place_no_project(tx)?;
    store::short_ids::number_tasks(tx)?;
    agent_end::at_start(tx)
}

/// What the layer does as an agent closes: ends what it held.
fn on_close(
    tx: &bazhen_daemon::layer::LayerTx<'_>,
    agent: &bazhen_daemon::layer::AgentId,
    ended: u64,
) -> Result<Vec<u64>, bazhen_daemon::layer::HookError> {
    agent_end::on_close(tx, agent, ended)
}

/// Starts what the layer does beside the daemon: it alerts the human, and asks their links script.
fn start(
    core: bazhen_daemon::layer::WorkCore,
    stop: tokio_util::sync::CancellationToken,
    tracker: &tokio_util::task::TaskTracker,
) {
    alerts::start(core.clone(), stop.clone(), tracker);
    link_script::start(core.clone(), stop.clone(), tracker);
    made_page::start(core, stop, tracker);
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
        finished: Some(store::short_ids::finished),
        on_attention: Some(attention::on_attention),
        at_start: Some(at_start),
        start,
        routes: task_verbs::routes,
        agent_open: task_verbs::AGENT_OPEN,
        told: Some(presets::told),
        also_told: Some(notes_folder::also_told),
        skills: Some(skills::given),
        mail: Some(mail::word),
        reminds: Some(reminders::reminds),
        folder: Some(notebook::folder),
        project: Some(starts_in::project),
        skips: Some(notebook::skips),
        waits: task_wait::WAITS,
        views: views::VIEWS,
        agent_views: &[views::PROJECTS],
        state: Some(state::STATE),
        plugin_parts: &plugin_parts::PARTS,
        ..Layer::named("work")
    }
}
