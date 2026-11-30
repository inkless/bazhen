//! Codex's shell environment policy, as `config/read` reports it, and what a thread Bazhen loads is
//! given so that its commands keep `BAZHEN_SOCKET`. Codex applies `include_only` after `set`, so a
//! list that doesn't name the socket drops the one the thread sets. A list the user owns is widened
//! to take it; an administrator's is left as it is, and doctor reports it.

use super::threads::Setting;
use crate::ChannelPort;
use bazhen_protocol::daemon::CommandSocket;
use serde_json::{Value, json};

const SOCKET: &str = "BAZHEN_SOCKET";
const POLICY: &str = "shell_environment_policy";

/// What Codex's effective `include_only` means for `BAZHEN_SOCKET`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Admission {
    /// No `include_only`: everything the thread sets reaches its commands.
    Open,
    /// The user's own `include_only` list, which a thread's list replaces whole.
    List(Vec<String>),
    /// The user's own include filters, which a thread's filter joins.
    Filters,
    /// A list Bazhen leaves as it is: an administrator's, one whose layer Codex didn't name, or
    /// none Codex would say.
    Withheld(CommandSocket),
}

impl Admission {
    /// What a thread is given so that its commands keep the socket; nothing where they already do,
    /// or where Bazhen doesn't widen the list.
    pub(super) fn config(&self) -> Vec<(&'static str, Setting)> {
        match self {
            Self::List(list) => {
                let mut list = list.clone();
                list.push(SOCKET.to_owned());
                vec![("shell_environment_policy.include_only", Setting::List(list))]
            }
            Self::Filters => vec![(
                "shell_environment_policy.filters.BAZHEN_SOCKET",
                Setting::Text("include".to_owned()),
            )],
            Self::Open | Self::Withheld(_) => Vec::new(),
        }
    }

    /// Doctor's reading of it.
    pub(super) fn socket(&self) -> CommandSocket {
        match self {
            Self::Open | Self::List(_) | Self::Filters => CommandSocket::Passes,
            Self::Withheld(why) => *why,
        }
    }
}

/// Codex's effective policy for a thread in `cwd`, or for none.
pub(super) async fn ask(channel: &dyn ChannelPort, cwd: Option<&str>) -> Admission {
    let params = json!({ "cwd": cwd, "includeLayers": false });
    match channel.request("config/read", params).await {
        Ok(answer) => admission(&answer),
        Err(_) => Admission::Withheld(CommandSocket::Unread),
    }
}

/// A `config/read` answer's `include_only`, in either form Codex writes it, and whose it is.
pub(super) fn admission(answer: &Value) -> Admission {
    let Some(config) = answer.get("config").filter(|c| c.is_object()) else {
        return Admission::Withheld(CommandSocket::Unread);
    };
    let origins = answer.get("origins");
    let policy = match config.get(POLICY) {
        None | Some(Value::Null) => return Admission::Open,
        Some(policy @ Value::Object(_)) => policy,
        Some(_) => return Admission::Withheld(CommandSocket::Unread),
    };
    if let Some(list) = policy.get("include_only").filter(|l| !l.is_null()) {
        let Some(items) = list.as_array() else {
            return Admission::Withheld(CommandSocket::Unread);
        };
        let Some(names) = items
            .iter()
            .map(|i| i.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
        else {
            return Admission::Withheld(CommandSocket::Unread);
        };
        if names.is_empty() || names.iter().any(|n| admits(n)) {
            return Admission::Open;
        }
        let paths = (0..names.len()).map(|i| format!("{POLICY}.include_only.{i}"));
        return match owner(origins, paths) {
            None => Admission::List(names),
            Some(layer) => Admission::Withheld(layer),
        };
    }
    if let Some(filters) = policy.get("filters").filter(|f| !f.is_null()) {
        let Some(filters) = filters.as_object() else {
            return Admission::Withheld(CommandSocket::Unread);
        };
        let included: Vec<&String> = filters
            .iter()
            .filter(|(_, how)| how.as_str() == Some("include"))
            .map(|(pattern, _)| pattern)
            .collect();
        if included.is_empty() || included.iter().any(|p| admits(p)) {
            return Admission::Open;
        }
        let paths = included.iter().map(|p| format!("{POLICY}.filters.{p}"));
        return match owner(origins, paths) {
            None => Admission::Filters,
            Some(layer) => Admission::Withheld(layer),
        };
    }
    Admission::Open
}

/// Whether `pattern` names `BAZHEN_SOCKET` as Codex matches one: `*` any run, `?` any one
/// character, letters in either case.
fn admits(pattern: &str) -> bool {
    let name = SOCKET.as_bytes();
    // Whether the pattern so far matches the name's first n bytes, for each n.
    let mut reach: Vec<bool> = std::iter::once(true)
        .chain(name.iter().map(|_| false))
        .collect();
    for p in pattern.bytes() {
        reach = if p == b'*' {
            reach
                .iter()
                .scan(false, |seen, &r| {
                    *seen |= r;
                    Some(*seen)
                })
                .collect()
        } else {
            let step = reach
                .iter()
                .zip(name)
                .map(|(&r, &c)| r && (p == b'?' || p.eq_ignore_ascii_case(&c)));
            std::iter::once(false).chain(step).collect()
        };
    }
    reach.last().copied().unwrap_or(false)
}

/// The administrator's layer among those that set `paths`, or none when the user's own layers set
/// every one. A path Codex names no layer for is taken as an administrator's.
fn owner(origins: Option<&Value>, paths: impl Iterator<Item = String>) -> Option<CommandSocket> {
    for path in paths {
        let kind = origins
            .and_then(|o| o.get(&path))
            .and_then(|o| o.get("name"))
            .and_then(|n| n.get("type"))
            .and_then(Value::as_str);
        match kind {
            Some("user" | "project" | "sessionFlags") => {}
            Some("enterpriseManaged") => return Some(CommandSocket::Enterprise),
            Some("mdm") => return Some(CommandSocket::Mdm),
            Some("system") => return Some(CommandSocket::System),
            Some("legacyManagedConfigTomlFromFile" | "legacyManagedConfigTomlFromMdm") => {
                return Some(CommandSocket::ManagedConfig);
            }
            Some(_) | None => return Some(CommandSocket::Unknown),
        }
    }
    None
}
