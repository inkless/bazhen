//! The other computers this Bazhen exchanges its agents' messages with, as it shows them to people
//! and agents here.

use serde::{Deserialize, Serialize};

use crate::ids::{AgentId, HostId};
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

/// `POST /v1/computers/:name/connect`, from a paired device: `ssh` is the entry's as the human read
/// it, and anything changed since is a conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConnectComputerRequest")]
pub struct ConnectComputerRequest {
    #[cfg_attr(
        feature = "schema",
        schemars(regex(pattern = crate::remote::DESTINATION_PATTERN))
    )]
    pub ssh: String,
    /// The Bazhen the human was shown that answers there in the place of the one connected, which
    /// they accept.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::nullable::optional"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "HostId"))]
    pub accepts: Option<HostId>,
}

crate::object::objects!(
    ComputersResponse,
    Computer,
    ComputerAgent,
    ConnectComputerRequest,
);
