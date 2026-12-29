//! The other computers this Bazhen exchanges its agents' messages with, as it shows them to people
//! and agents here.

use serde::{Deserialize, Serialize};

use crate::ids::AgentId;
use crate::names::{AgentName, ComputerName};

/// `GET /v1/computers`: every other computer that has a name to write to it by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ComputersResponse")]
pub struct ComputersResponse {
    pub computers: Vec<Computer>,
}

/// Another computer, and who is open there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Computer")]
pub struct Computer {
    /// What it goes by here.
    pub name: ComputerName,
    /// Whether messages go there and come from there now. Those written meanwhile wait.
    pub connected: bool,
    /// The agents open there; absent where it isn't connected, or hasn't said yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<ComputerAgent>"))]
    pub agents: Option<Vec<ComputerAgent>>,
}

/// An agent of another computer that can be written to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ComputerAgent")]
pub struct ComputerAgent {
    pub id: AgentId,
    /// Absent for an agent from before agents had names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AgentName"))]
    pub name: Option<AgentName>,
}

/// `POST /v1/computers/:id/connect`, from a paired device: has the agents of that computer and of
/// this one write to each other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConnectComputerRequest")]
pub struct ConnectComputerRequest {
    /// What the person types after `ssh` to get there.
    #[cfg_attr(
        feature = "schema",
        schemars(regex(pattern = crate::remote::DESTINATION_PATTERN))
    )]
    pub ssh: String,
    /// What the person calls it. Agents write to it by what is left of this in a command, where it
    /// says no name of its own.
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = crate::daemon::COMPUTER_NAME_MAX), extend("x-bazhen-check" = "nameInACommand")))]
    pub name: String,
}

/// `POST /v1/computers/:id/change`, from a paired device: changes how a computer messages are on with
/// is reached, or what it is called here, each where it is given. It turns nothing on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ChangeComputerRequest")]
pub struct ChangeComputerRequest {
    /// As [`ConnectComputerRequest`]'s.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::nullable::optional"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = crate::remote::DESTINATION_PATTERN))
    )]
    pub ssh: Option<String>,
    /// As [`ConnectComputerRequest`]'s.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::nullable::optional"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1, max = crate::daemon::COMPUTER_NAME_MAX), extend("x-bazhen-check" = "nameInACommand")))]
    pub name: Option<String>,
}

/// `POST /v1/computer/name`, from a paired device: what this computer is called on every page, in the
/// app and by other computers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NameComputerRequest")]
pub struct NameComputerRequest {
    /// Null to go by its host's name. Required, as [`crate::shells::RenameShellRequest`]'s is.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::OwnComputerName>")
    )]
    pub name: Option<String>,
}

crate::object::objects!(
    ComputersResponse,
    Computer,
    ComputerAgent,
    ChangeComputerRequest,
    ConnectComputerRequest,
    NameComputerRequest,
);
