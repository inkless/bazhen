//! Codex's shell environment policy, as `config/read` reports it, and what a thread Bazhen loads is
//! given so that its commands keep `BAZHEN_SOCKET`. Codex applies `include_only`, and include
//! filters, after `set`, so a list that doesn't name the socket drops the one the thread sets. A
//! list or filters the user's own layers set are widened to take it; where any part of them is an
//! administrator's, or of a layer Codex doesn't name, they are left as they are, and doctor
//! reports it.

use super::threads::Setting;
use crate::ChannelPort;
use bazhen_protocol::daemon::CommandSocket;
use serde_json::{Map, Value, json};
use std::time::Duration;

const SOCKET: &str = "BAZHEN_SOCKET";
const POLICY: &str = "shell_environment_policy";

/// How long Codex has to answer a read of its config. It reads files it has open already, so a
/// server slower than this is stalled, and a pickup or doctor waiting on it would stall too.
const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// What Codex's effective policy means for `BAZHEN_SOCKET`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Admission {
    /// What a thread is given so that its commands keep the socket: the user's own `include_only`,
    /// which a thread's list replaces whole, and whether the user's own filters take one for it.
    Widen {
        list: Option<Vec<String>>,
        filter: bool,
    },
    /// A policy Bazhen leaves as it is: an administrator's, one whose layer Codex didn't name, or
    /// none Codex would say.
    Withheld(CommandSocket),
}

impl Admission {
    /// A policy that keeps nothing a thread sets from its commands.
    pub(super) const OPEN: Self = Self::Widen {
        list: None,
        filter: false,
    };

    /// What a thread is given so that its commands keep the socket; nothing where they already do,
    /// or where Bazhen doesn't widen the policy.
    pub(super) fn config(&self) -> Vec<(&'static str, Setting)> {
        let Self::Widen { list, filter } = self else {
            return Vec::new();
        };
        let list = list.iter().map(|list| {
            let mut list = list.clone();
            list.push(SOCKET.to_owned());
            ("shell_environment_policy.include_only", Setting::List(list))
        });
        let filter = filter.then(|| {
            (
                "shell_environment_policy.filters.BAZHEN_SOCKET",
                Setting::Text("include".to_owned()),
            )
        });
        list.chain(filter).collect()
    }

    /// Doctor's reading of it.
    pub(super) fn socket(&self) -> CommandSocket {
        match self {
            Self::Widen { .. } => CommandSocket::Passes,
            Self::Withheld(why) => *why,
        }
    }
}

/// Codex's effective policy for a thread in `cwd`, or for one in no project, and whether its config
/// is known to set no `tui.theme`.
pub(super) async fn read(channel: &dyn ChannelPort, cwd: Option<&str>) -> (Admission, bool) {
    let params = json!({ "cwd": cwd, "includeLayers": false });
    match channel
        .request_within("config/read", params, READ_TIMEOUT)
        .await
    {
        Ok(answer) => {
            let theme = answer.pointer("/config/tui/theme");
            (admission(&answer), theme.is_none_or(Value::is_null))
        }
        Err(_) => (Admission::Withheld(CommandSocket::Unread), false),
    }
}

/// A `config/read` answer's policy, in both forms Codex writes it, and whose each part is.
pub(super) fn admission(answer: &Value) -> Admission {
    let unread = Admission::Withheld(CommandSocket::Unread);
    let Some(config) = answer.get("config").filter(|c| c.is_object()) else {
        return unread;
    };
    let origins = answer.get("origins");
    let policy = match config.get(POLICY) {
        None | Some(Value::Null) => return Admission::OPEN,
        Some(policy @ Value::Object(_)) => policy,
        Some(_) => return unread,
    };
    let list = match policy.get("include_only") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => {
            let Some(names) = items
                .iter()
                .map(|i| i.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
            else {
                return unread;
            };
            Some(names).filter(|n| !n.is_empty() && !n.iter().any(|n| admits(n)))
        }
        Some(_) => return unread,
    };
    if let Some(names) = &list {
        let paths = (0..names.len()).map(|i| format!("{POLICY}.include_only.{i}"));
        if let Some(layer) = owner(origins, paths) {
            return Admission::Withheld(layer);
        }
    }
    let filters = match policy.get("filters") {
        None | Some(Value::Null) => &Map::new(),
        Some(Value::Object(filters)) => filters,
        Some(_) => return unread,
    };
    let with = |how: &'static str| {
        filters
            .iter()
            .filter(move |(_, h)| h.as_str() == Some(how))
            .map(|(pattern, _)| pattern.as_str())
    };
    // Include filters that don't take the socket would drop it, and an exclude filter that names
    // it may: the thread's own include filter is given only where every one of them is the user's.
    let mut involved: Vec<&str> = Vec::new();
    if with("include").next().is_some() && !with("include").any(admits) {
        involved.extend(with("include"));
    }
    involved.extend(with("exclude").filter(|p| admits(p)));
    let paths = involved.iter().map(|p| format!("{POLICY}.filters.{p}"));
    if let Some(layer) = owner(origins, paths) {
        return Admission::Withheld(layer);
    }
    Admission::Widen {
        list,
        filter: !involved.is_empty(),
    }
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
