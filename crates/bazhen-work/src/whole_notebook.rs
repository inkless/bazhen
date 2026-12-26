//! Every folder of the notebook, for a person who looks for a file in it.

use serde::{Deserialize, Serialize};

use crate::notebook_file::NotebookFolder;

/// `GET /v1/notebook`: every folder of the notebook that holds a file, as it is now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Notebook {
    /// In no order to show them in.
    pub folders: Vec<NotebookFolder>,
    /// Whether there may be folders beyond those here. One that is here says itself whether it may
    /// hold more files.
    pub more: bool,
}
