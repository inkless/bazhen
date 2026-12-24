//! `programs`: each program the human named or confirmed, whether it runs, and what was last
//! confirmed and stopped. It says where a program's file is, never what is in it.

use serde::{Deserialize, Serialize};

use crate::ids::DeviceId;

/// The view of the programs.
pub const PROGRAMS: &str = "programs";

/// How many confirmations and stops the `programs` view shows, the newest first.
pub const PROGRAM_CHANGES_SHOWN: u32 = 20;

/// The `programs` view's args: it takes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ProgramsArgs")]
pub struct ProgramsArgs {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ProgramsView")]
pub struct ProgramsView {
    pub fields: ProgramsFields,
    pub lists: ProgramsLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ProgramsFields", rename_all = "camelCase")]
pub struct ProgramsFields {
    /// What is wrong with `[programs]` itself, rather than with one of its entries.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub problem: Option<String>,
    /// Whether the viewer may confirm, stop and try a program, as only a paired device may.
    #[serde(default)]
    pub may_act: bool,
    /// Whom a permission request is asked of now, in words, with a list confirmed or with none.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub asked: Option<String>,
    /// Where the list that can change that is, or would be: `answers.toml`, whose row is among the
    /// programs once there is one.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub asked_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ProgramsLists")]
pub struct ProgramsLists {
    /// By name.
    pub programs: Vec<ProgramRow>,
    #[cfg_attr(feature = "schema", schemars(length(max = PROGRAM_CHANGES_SHOWN)))]
    pub changes: Vec<ProgramChangeRow>,
}

/// What `config.toml` and the file it names say of a program, beside what was confirmed: never
/// confirmed; as confirmed; changed in something, where what was confirmed runs until the change
/// is; unnamed, no longer in `config.toml`, where what was confirmed still runs; unusable, which
/// can't be confirmed as it is; or stopped since it was confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ProgramState {
    Unconfirmed,
    Confirmed,
    Changed,
    Unnamed,
    Unusable,
    Stopped,
}

/// A part of what a person confirms of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProgramPart {
    Text,
    Path,
    TimeLimit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ProgramRow", rename_all = "camelCase")]
pub struct ProgramRow {
    /// The program's name.
    pub id: String,
    pub state: ProgramState,
    /// What differs from what was confirmed, when its state is `changed`.
    #[serde(default)]
    pub changed: Vec<ProgramPart>,
    /// Why it can't be confirmed, when its state is `unusable`.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub problem: Option<String>,
    /// The file `config.toml` names, or for a program no longer in it, the one confirmed; none
    /// where its entry can't be read.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub file: Option<String>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u32>"))]
    pub time_limit_seconds: Option<u32>,
    /// The confirmation in force, whose copy runs under this name; none when nothing does.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ProgramConfirmation>")
    )]
    pub confirmation: Option<ProgramConfirmation>,
    /// Whether the text held as confirmed was changed in the daemon's database: it doesn't run
    /// until the program is confirmed again.
    #[serde(default)]
    pub altered: bool,
}

/// When a program was confirmed, and on which device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ProgramConfirmation", rename_all = "camelCase")]
pub struct ProgramConfirmation {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
    pub device_id: DeviceId,
    /// The device's name then.
    pub device_name: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub device_paired_at: String,
}

/// A confirmation, or a stop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ProgramChangeRow", rename_all = "camelCase")]
pub struct ProgramChangeRow {
    pub id: String,
    pub name: String,
    pub stopped: bool,
    pub file: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
    pub device_id: DeviceId,
    /// The device's name then.
    pub device_name: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub device_paired_at: String,
}

crate::object::objects!(
    ProgramsArgs,
    ProgramsView,
    ProgramsFields,
    ProgramsLists,
    ProgramRow,
    ProgramConfirmation,
    ProgramChangeRow,
);
