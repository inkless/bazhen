//! Prints the JSON Schema of the work layer's views and of the requests it defines: each view's
//! args and body, and each request and answer, with each type they name, under `$defs`, and their
//! names under `x-bazhen-messages`. `cargo xtask schema` publishes them beside what
//! bazhen-protocol's example `emit_schema` prints for the protocol, refusing a name the two both define.

use std::io::Write;
use std::process::ExitCode;

use bazhen_work::{
    AgentNotesFolder, AnswerPageRequest, AnswerPageResponse, AskMadePageRequest, AskedPagesArgs,
    AskedPagesView, AssignmentsArgs, AssignmentsView, ChangeProjectFolderRequest,
    ChooseProjectPrefixRequest, CreateProjectRequest, ForgetProjectRequest, LinkTaskRequest,
    LinksScriptAnswer, MadePage, MoveProjectRequest, Notebook, NotebookFile, NotebookFolder,
    NotebookLevel, NotebookOpened, OpenNotebookRequest, OpenNotebookResponse, PageDecisions,
    PinNotebookRequest, PinNotebookResponse, PrefixArgs, PrefixView, ProjectCommandResponse,
    ProjectsArgs, ProjectsView, ReopenTaskRequest, ReopenTaskResponse, Search,
    SetAgentNotesFolderRequest, SetProjectRequest, SetProjectWorktreesRequest, SetTaskRequest,
    Spending, StartTaskRequest, TaskArgs, TaskList, TaskPage, TasksArgs, TasksView,
};
use serde_json::{Value, json};

fn schema() -> Result<Value, String> {
    let mut generator = bazhen_protocol::schema::generator();
    let messages = [
        generator.subschema_for::<AssignmentsArgs>(),
        generator.subschema_for::<AssignmentsView>(),
        generator.subschema_for::<TaskArgs>(),
        generator.subschema_for::<TaskList>(),
        generator.subschema_for::<TaskPage>(),
        generator.subschema_for::<TasksArgs>(),
        generator.subschema_for::<TasksView>(),
        generator.subschema_for::<ProjectsArgs>(),
        generator.subschema_for::<ProjectsView>(),
        generator.subschema_for::<CreateProjectRequest>(),
        generator.subschema_for::<ChangeProjectFolderRequest>(),
        generator.subschema_for::<ChooseProjectPrefixRequest>(),
        generator.subschema_for::<SetProjectWorktreesRequest>(),
        generator.subschema_for::<SetProjectRequest>(),
        generator.subschema_for::<MoveProjectRequest>(),
        generator.subschema_for::<ForgetProjectRequest>(),
        generator.subschema_for::<ProjectCommandResponse>(),
        generator.subschema_for::<ReopenTaskRequest>(),
        generator.subschema_for::<ReopenTaskResponse>(),
        generator.subschema_for::<SetTaskRequest>(),
        generator.subschema_for::<StartTaskRequest>(),
        generator.subschema_for::<LinkTaskRequest>(),
        generator.subschema_for::<LinksScriptAnswer>(),
        generator.subschema_for::<PrefixArgs>(),
        generator.subschema_for::<PrefixView>(),
        generator.subschema_for::<AskedPagesArgs>(),
        generator.subschema_for::<AskedPagesView>(),
        generator.subschema_for::<Notebook>(),
        generator.subschema_for::<NotebookFile>(),
        generator.subschema_for::<NotebookFolder>(),
        generator.subschema_for::<NotebookLevel>(),
        generator.subschema_for::<NotebookOpened>(),
        generator.subschema_for::<OpenNotebookRequest>(),
        generator.subschema_for::<OpenNotebookResponse>(),
        generator.subschema_for::<PinNotebookRequest>(),
        generator.subschema_for::<PinNotebookResponse>(),
        generator.subschema_for::<PageDecisions>(),
        generator.subschema_for::<MadePage>(),
        generator.subschema_for::<AskMadePageRequest>(),
        generator.subschema_for::<AnswerPageRequest>(),
        generator.subschema_for::<AnswerPageResponse>(),
        generator.subschema_for::<Search>(),
        generator.subschema_for::<Spending>(),
        generator.subschema_for::<AgentNotesFolder>(),
        generator.subschema_for::<SetAgentNotesFolderRequest>(),
    ]
    .iter()
    .map(|schema| {
        schema
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|reference| reference.strip_prefix("#/$defs/"))
            .map(str::to_owned)
            .ok_or_else(|| format!("a view's schema isn't named: {}", schema.as_value()))
    })
    .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({
        "$defs": generator.take_definitions(true),
        "x-bazhen-messages": messages,
    }))
}

fn main() -> ExitCode {
    let written = schema()
        .and_then(|value| serde_json::to_string_pretty(&value).map_err(|err| err.to_string()))
        .and_then(|text| {
            std::io::stdout()
                .lock()
                .write_all((text + "\n").as_bytes())
                .map_err(|err| err.to_string())
        });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "emit_work_schema: {error}");
            ExitCode::FAILURE
        }
    }
}
