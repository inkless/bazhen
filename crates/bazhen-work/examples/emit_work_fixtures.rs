//! Prints what the work layer makes of each of its views' examples, as `{ "<file>": "<text>" }`,
//! for `cargo xtask schema` to write into `packages/protocol/fixtures/work/`: each example as it
//! arrives on the wire, and what this crate reads it as and writes back, unknown fields dropped.
//! bazhen-protocol's example `emit_api_fixtures` does the same for the API's messages.
//!
//! The inputs are `api_inputs/`, beside this file, written by hand and never generated: one file a
//! message, a list of `{ "name", "wire" }`. A message's examples must hold every place of its
//! schema, which `cargo xtask schema` checks.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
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
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// One message: its name, which is its file's, and how this crate reads an example of it.
struct Message {
    name: &'static str,
    read: fn(&Value) -> Result<Value, String>,
}

const MESSAGES: &[Message] = &[
    Message {
        name: "AssignmentsArgs",
        read: read::<AssignmentsArgs>,
    },
    Message {
        name: "AssignmentsView",
        read: read::<AssignmentsView>,
    },
    Message {
        name: "TaskArgs",
        read: read::<TaskArgs>,
    },
    Message {
        name: "TaskList",
        read: read::<TaskList>,
    },
    Message {
        name: "TaskPage",
        read: read::<TaskPage>,
    },
    Message {
        name: "TasksArgs",
        read: read::<TasksArgs>,
    },
    Message {
        name: "TasksView",
        read: read::<TasksView>,
    },
    Message {
        name: "ProjectsArgs",
        read: read::<ProjectsArgs>,
    },
    Message {
        name: "ProjectsView",
        read: read::<ProjectsView>,
    },
    Message {
        name: "CreateProjectRequest",
        read: read::<CreateProjectRequest>,
    },
    Message {
        name: "ChangeProjectFolderRequest",
        read: read::<ChangeProjectFolderRequest>,
    },
    Message {
        name: "ChooseProjectPrefixRequest",
        read: read::<ChooseProjectPrefixRequest>,
    },
    Message {
        name: "SetProjectWorktreesRequest",
        read: read::<SetProjectWorktreesRequest>,
    },
    Message {
        name: "SetProjectRequest",
        read: read::<SetProjectRequest>,
    },
    Message {
        name: "MoveProjectRequest",
        read: read::<MoveProjectRequest>,
    },
    Message {
        name: "ForgetProjectRequest",
        read: read::<ForgetProjectRequest>,
    },
    Message {
        name: "ProjectCommandResponse",
        read: read::<ProjectCommandResponse>,
    },
    Message {
        name: "ReopenTaskRequest",
        read: read::<ReopenTaskRequest>,
    },
    Message {
        name: "ReopenTaskResponse",
        read: read::<ReopenTaskResponse>,
    },
    Message {
        name: "SetTaskRequest",
        read: read::<SetTaskRequest>,
    },
    Message {
        name: "StartTaskRequest",
        read: read::<StartTaskRequest>,
    },
    Message {
        name: "LinkTaskRequest",
        read: read::<LinkTaskRequest>,
    },
    Message {
        name: "LinksScriptAnswer",
        read: read::<LinksScriptAnswer>,
    },
    Message {
        name: "PrefixArgs",
        read: read::<PrefixArgs>,
    },
    Message {
        name: "PrefixView",
        read: read::<PrefixView>,
    },
    Message {
        name: "AskedPagesArgs",
        read: read::<AskedPagesArgs>,
    },
    Message {
        name: "AskedPagesView",
        read: read::<AskedPagesView>,
    },
    Message {
        name: "Notebook",
        read: read::<Notebook>,
    },
    Message {
        name: "NotebookFile",
        read: read::<NotebookFile>,
    },
    Message {
        name: "NotebookFolder",
        read: read::<NotebookFolder>,
    },
    Message {
        name: "NotebookLevel",
        read: read::<NotebookLevel>,
    },
    Message {
        name: "NotebookOpened",
        read: read::<NotebookOpened>,
    },
    Message {
        name: "OpenNotebookRequest",
        read: read::<OpenNotebookRequest>,
    },
    Message {
        name: "OpenNotebookResponse",
        read: read::<OpenNotebookResponse>,
    },
    Message {
        name: "PinNotebookRequest",
        read: read::<PinNotebookRequest>,
    },
    Message {
        name: "PinNotebookResponse",
        read: read::<PinNotebookResponse>,
    },
    Message {
        name: "MadePage",
        read: read::<MadePage>,
    },
    Message {
        name: "AskMadePageRequest",
        read: read::<AskMadePageRequest>,
    },
    Message {
        name: "AgentNotesFolder",
        read: read::<AgentNotesFolder>,
    },
    Message {
        name: "SetAgentNotesFolderRequest",
        read: read::<SetAgentNotesFolderRequest>,
    },
    Message {
        name: "PageDecisions",
        read: read::<PageDecisions>,
    },
    Message {
        name: "AnswerPageRequest",
        read: read::<AnswerPageRequest>,
    },
    Message {
        name: "AnswerPageResponse",
        read: read::<AnswerPageResponse>,
    },
    Message {
        name: "Search",
        read: read::<Search>,
    },
    Message {
        name: "Spending",
        read: read::<Spending>,
    },
];

/// `wire` as this crate reads it and writes it back.
fn read<T: DeserializeOwned + Serialize>(wire: &Value) -> Result<Value, String> {
    let read: T = serde_json::from_value(wire.clone()).map_err(|e| e.to_string())?;
    serde_json::to_value(read).map_err(|e| e.to_string())
}

/// One example of a message, as `api_inputs/` holds it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    name: String,
    wire: Value,
}

fn inputs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/api_inputs")
}

/// The fixture file of `message`: each example, with what this crate makes of it.
fn fixture(message: &Message) -> Result<String, String> {
    let file = format!("{}.json", message.name);
    let text =
        fs::read_to_string(inputs().join(&file)).map_err(|e| format!("api_inputs/{file}: {e}"))?;
    let examples: Vec<Input> =
        serde_json::from_str(&text).map_err(|e| format!("api_inputs/{file}: {e}"))?;
    if examples.is_empty() {
        return Err(format!("api_inputs/{file} holds no example"));
    }
    let mut names = BTreeSet::new();
    let mut written = Vec::new();
    for Input { name, wire } in examples {
        if !names.insert(name.clone()) {
            return Err(format!("{}: two examples are named {name}", message.name));
        }
        let parsed = (message.read)(&wire).map_err(|e| format!("{}, {name}: {e}", message.name))?;
        written.push(serde_json::json!({ "name": name, "wire": wire, "parsed": parsed }));
    }
    serde_json::to_string_pretty(&written)
        .map(|text| text + "\n")
        .map_err(|e| e.to_string())
}

/// The files of `fixtures/work/`, by name, one a message. Every file of inputs is a message's.
fn files() -> Result<BTreeMap<String, String>, String> {
    let given: BTreeSet<String> = fs::read_dir(inputs())
        .map_err(|e| format!("api_inputs/: {e}"))?
        .map(|entry| {
            entry
                .map_err(|e| e.to_string())?
                .file_name()
                .into_string()
                .map_err(|name| format!("{} isn't UTF-8", name.display()))
        })
        .collect::<Result<_, _>>()?;
    let mut files = BTreeMap::new();
    for message in MESSAGES {
        files.insert(format!("{}.json", message.name), fixture(message)?);
    }
    let named: BTreeSet<String> = files.keys().cloned().collect();
    if let Some(stray) = given.difference(&named).next() {
        return Err(format!(
            "api_inputs/{stray} is no message this crate reads: add it to MESSAGES"
        ));
    }
    Ok(files)
}

fn main() -> ExitCode {
    let written = files()
        .and_then(|files| serde_json::to_string(&files).map_err(|e| e.to_string()))
        .and_then(|text| {
            io::stdout()
                .lock()
                .write_all((text + "\n").as_bytes())
                .map_err(|e| e.to_string())
        });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "emit_work_fixtures: {error}");
            ExitCode::FAILURE
        }
    }
}
