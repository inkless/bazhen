//! What agents spent over the last days, for a person: one read of the daemon, which refuses an
//! agent it. The message is the work layer's, which this client can't build, so it is written here
//! as it comes on the wire.

use bazhen_protocol::agents::{AgentState, HarnessId};
use serde::{Deserialize, Serialize};

use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::fmt::{encode_uri_component, printable};
use crate::lifecycle::{answer, pretty};
use crate::out::Out;
use crate::tasks::{Step, Stop, usage};
use crate::{Exit, SPENDING_USAGE};

/// How many agents are listed, and how many `--json` gives at most, all the daemon does.
const LISTED: u32 = 50;
const LISTED_AS_JSON: u32 = 500;

/// Said after the daemon's words to a caller it refuses.
const FOR_THE_PERSON: &str = "What agents spend is for the person to see. Ask them.";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spending {
    total: Amount,
    days: Vec<Day>,
    projects: Vec<Project>,
    agents: Vec<Agent>,
    agent_count: u32,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Amount {
    usd_micros: u64,
    input_tokens: u64,
    cached_input_tokens: u64,
    output_tokens: u64,
}

#[derive(Serialize, Deserialize)]
struct Day {
    day: String,
    spent: Amount,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Project {
    #[serde(rename = "project")]
    name: Option<String>,
    spent: Amount,
    agents: u32,
    unknown: u32,
    spent_nothing: u32,
}

#[derive(Serialize, Deserialize)]
struct Agent {
    id: String,
    name: Option<String>,
    project: Option<String>,
    harness: HarnessId,
    state: Option<AgentState>,
    spent: Option<Amount>,
}

/// Runs `bazhen spending`, and says how it went.
pub(crate) fn run(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    answer(spending(p, daemon), SPENDING_USAGE, out)
}

fn spending(p: &Parsed, daemon: &Daemon) -> Step<String> {
    const TAKES: [&str; 5] = ["days", "project", "json", "home", "port"];
    if let Some(other) = p.given().find(|o| !TAKES.contains(o)) {
        return usage(format!("spending takes no --{other}"));
    }
    if let Some(extra) = p.word(1) {
        return usage(format!("spending takes no {extra}"));
    }
    let days = p.value("days").unwrap_or("7");
    if !["1", "7", "30"].contains(&days) {
        return usage(format!("--days is 1, 7 or 30, not {}", printable(days)));
    }
    let limit = if p.has("json") {
        LISTED_AS_JSON
    } else {
        LISTED
    };
    let mut path = format!("/v1/spending?days={days}&limit={limit}");
    if let Some(project) = p.value("project") {
        path.push_str("&project=");
        path.push_str(&encode_uri_component(project));
    }
    let spending: Spending = daemon.get(&path, CALL).map_err(refused)?;
    if p.has("json") {
        return pretty(&spending);
    }
    Ok(shown(&spending))
}

/// A refusal of the caller itself, with what an agent is to do instead.
fn refused(failed: Failed) -> Stop {
    if let Failed::Rejected(rejection) = &failed
        && rejection.status == 403
        && let Some(said) = rejection.said()
    {
        return Stop::Refused(format!("{said}\n{FOR_THE_PERSON}"));
    }
    failed.into()
}

fn shown(spending: &Spending) -> String {
    let last = match spending.days.as_slice() {
        [_] => "today".to_owned(),
        days => format!("in the last {} days", days.len()),
    };
    let mut parts = vec![format!(
        "{} {last}. Dollars are an estimate at list price, not your bill.",
        spending.total.said()
    )];
    if spending.days.len() > 1 {
        let days = spending.days.iter();
        parts.push(table(days.map(|d| [printable(&d.day), d.spent.said()])));
    }
    let projects = spending.projects.iter();
    parts.push(table(
        projects.map(|p| [project(p.name.as_deref()), p.spent.said(), p.agents()]),
    ));
    let agents = spending.agents.iter();
    parts.push(table(agents.map(|a| {
        let name = a.name.as_ref().map_or(a.id.as_str(), |name| name);
        let spent = a.spent.map_or_else(|| "not known".to_owned(), Amount::said);
        [
            format!("@{}", printable(name)),
            spent,
            project(a.project.as_deref()),
        ]
    })));
    let more = usize::try_from(spending.agent_count)
        .unwrap_or(usize::MAX)
        .saturating_sub(spending.agents.len());
    parts.retain(|part| !part.is_empty());
    let all = parts.join("\n\n");
    match more {
        0 => all,
        more => format!("{all}\nand {more} more"),
    }
}

/// A project by its name, or which agents are in none that is known.
fn project(name: Option<&str>) -> String {
    match name {
        None => "project not known".to_owned(),
        Some("") => "no project".to_owned(),
        Some(name) => printable(name),
    }
}

/// `rows`, each column but the last as wide as its widest cell.
fn table<const N: usize>(rows: impl Iterator<Item = [String; N]>) -> String {
    let rows: Vec<_> = rows.collect();
    let wide = |at: usize| {
        let cells = rows.iter().filter_map(|row| row.get(at));
        cells.map(|cell| cell.chars().count()).max().unwrap_or(0)
    };
    let widths: Vec<_> = (0..N).map(wide).collect();
    let line = |row: &[String; N]| {
        let cells = row.iter().zip(&widths);
        let cells: Vec<_> = cells.map(|(cell, wide)| format!("{cell:<wide$}")).collect();
        cells.join("  ").trim_end().to_owned()
    };
    rows.iter().map(line).collect::<Vec<_>>().join("\n")
}

impl Project {
    fn agents(&self) -> String {
        let agents = match self.agents {
            1 => "1 agent".to_owned(),
            n => format!("{n} agents"),
        };
        let unknown = (self.unknown > 0).then(|| format!("{} of them not known", self.unknown));
        let nothing =
            (self.spent_nothing > 0).then(|| format!("{} more spent nothing", self.spent_nothing));
        let said: Vec<_> = [Some(agents), unknown, nothing]
            .into_iter()
            .flatten()
            .collect();
        said.join(", ")
    }
}

impl Amount {
    fn said(self) -> String {
        let tokens = self.input_tokens.saturating_add(self.output_tokens);
        match (self.usd_micros, tokens) {
            (0, 0) => "nothing".to_owned(),
            (0, tokens) => format!("{} tokens", short(tokens)),
            (usd, 0) => dollars(usd),
            (usd, tokens) => format!("{} and {} tokens", dollars(usd), short(tokens)),
        }
    }
}

/// `usd_micros` in cents, or from $100 in whole dollars.
fn dollars(usd_micros: u64) -> String {
    let cents = usd_micros.saturating_add(5_000) / 10_000;
    if cents == 0 {
        return "under $0.01".to_owned();
    }
    if cents < 10_000 {
        return format!("${}.{:02}", cents / 100, cents % 100);
    }
    let whole = (usd_micros.saturating_add(500_000) / 1_000_000).to_string();
    let mut said = String::from("$");
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at).is_multiple_of(3) {
            said.push(',');
        }
        said.push(digit);
    }
    said
}

/// `tokens` as `900`, `12.3K` or `4.5M`, cut and not rounded.
fn short(tokens: u64) -> String {
    let tenths = |unit: u64, name: &str| {
        let tenths = tokens / (unit / 10);
        format!("{}.{}{name}", tenths / 10, tenths % 10)
    };
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..1_000_000 => tenths(1_000, "K"),
        _ => tenths(1_000_000, "M"),
    }
}
