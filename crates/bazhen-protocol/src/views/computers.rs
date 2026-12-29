//! `computers`: the other computers this Bazhen exchanges its agents' messages with, for the human
//! alone. It says what ssh is given and what it complained of, which no agent is told.

use serde::{Deserialize, Serialize};

use crate::ids::HostId;
use crate::mail::AwayHeld;
use crate::names::ComputerName;

/// The view of the other computers.
pub const COMPUTERS: &str = "computers";

/// How many computers the `computers` view shows of those that were let go lately.
pub const TURNED_AWAY_SHOWN: usize = 16;

/// The most bytes, as JSON writes them, of each text another computer or ssh wrote.
pub const COMPUTER_TEXT_MAX_BYTES: usize = 400;

/// The `computers` view's args: it takes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ComputersArgs")]
pub struct ComputersArgs {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ComputersView")]
pub struct ComputersView {
    pub fields: ComputersFields,
    pub lists: ComputersLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ComputersFields", rename_all = "camelCase")]
pub struct ComputersFields {
    /// Whether the viewer may turn messages with one on or off, as only a paired device may.
    pub may_act: bool,
    /// What the person calls this computer; null where they gave it no name.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub name: Option<String>,
    /// What this computer's host is called.
    pub host: String,
    /// What another computer calls this one; none where nothing it says of itself makes a name.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ComputerName>")
    )]
    pub called_there: Option<ComputerName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ComputersLists", rename_all = "camelCase")]
pub struct ComputersLists {
    /// Those the human connected, by name, then those that connect to this one by themselves.
    pub computers: Vec<ComputerRow>,
    /// Those that connected by themselves and weren't let in since the daemon started, the newest
    /// first.
    #[cfg_attr(feature = "schema", schemars(length(max = TURNED_AWAY_SHOWN)))]
    pub turned_away: Vec<TurnedAwayRow>,
}

/// How this computer stands with another: being connected to; connected; or not, for what `held`
/// says, where there is something to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ComputerState {
    Connecting,
    Connected,
    Away,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ComputerRow", rename_all = "camelCase")]
pub struct ComputerRow {
    /// That computer's own.
    pub id: HostId,
    /// What the human connected it as, or what one that connects by itself goes by here; none where
    /// such a one can't be told by a name any more.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub name: Option<String>,
    /// What agents write to it by, where that is another name than `name`.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ComputerName>")
    )]
    pub called: Option<ComputerName>,
    /// What stands for it after `ssh`; none for one that connects by itself.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub ssh: Option<String>,
    pub state: ComputerState,
    /// What that computer's host is called there; none until it has answered.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub host: Option<String>,
    /// Why no line stands, where its state is `away` and this computer connects to it.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AwayHeld>")
    )]
    pub held: Option<AwayHeld>,
    /// The last line `ssh` wrote as it failed.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub said: Option<String>,
    /// Since when each try went as the last did.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub since: Option<String>,
    /// How many messages wait here for it.
    pub waiting: u32,
}

/// Why a computer that connected by itself wasn't let in: another goes by its name here, or it says
/// none that a command could hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TurnedAway {
    NameTaken,
    NoName,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TurnedAwayRow")]
pub struct TurnedAwayRow {
    /// That computer's.
    pub id: HostId,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub name: Option<String>,
    pub host: String,
    pub why: TurnedAway,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
}

crate::object::objects!(
    ComputersArgs,
    ComputersView,
    ComputersFields,
    ComputersLists,
    ComputerRow,
    TurnedAwayRow,
);
