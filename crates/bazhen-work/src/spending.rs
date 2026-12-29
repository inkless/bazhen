//! What agents spent, by day, project and agent. The core counts it by agent and day; which project
//! an agent is in is this layer's to say. Dollars are a harness's own estimate at list price, and
//! tokens stand for a harness that gives no price, so the two are never added up.

use std::cmp::Reverse;
use std::collections::HashMap;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_core::cost::Spend;
use bazhen_daemon::layer::{RouteCore, fail, internal};
use bazhen_protocol::agents::{AgentState, HarnessId};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::ids::AgentId;
use bazhen_store::AgentCosts;
use jiff::civil::Date;
use jiff::{Span, Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use crate::store::projects::name_key;

/// How many agents are listed unless more are asked for.
pub const SPENDING_AGENTS: u32 = 50;

/// The most agents listed.
pub const SPENDING_AGENTS_MAX: u32 = 500;

/// `GET /v1/spending?days=<1, 7 or 30>&project=<name>&limit=<agents>`: what agents spent on the
/// last days of this computer, today the last of them. With `project`, in any case, only what the
/// agents in it spent, and with an empty one those in none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Spending {
    pub total: SpendingAmount,
    /// Every day asked for, the oldest first.
    pub days: Vec<SpendingDay>,
    /// The one that spent the most first.
    pub projects: Vec<SpendingProject>,
    /// Those that spent something, the most first, then those of which it isn't known.
    pub agents: Vec<SpendingAgent>,
    /// How many agents there are to list, those beyond `limit` too.
    pub agent_count: u32,
}

/// Dollars from a harness that estimates them, and tokens from one that gives no price.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SpendingAmount {
    /// Millionths of a US dollar.
    #[cfg_attr(feature = "schema", schemars(range(min = 0)))]
    pub usd_micros: u64,
    /// Input tokens, the cached ones among them.
    #[cfg_attr(feature = "schema", schemars(range(min = 0)))]
    pub input_tokens: u64,
    #[cfg_attr(feature = "schema", schemars(range(min = 0)))]
    pub cached_input_tokens: u64,
    #[cfg_attr(feature = "schema", schemars(range(min = 0)))]
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SpendingDay {
    /// As `2026-12-28`.
    pub day: String,
    pub spent: SpendingAmount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SpendingProject {
    /// Its name; empty for the agents in none, and null for those removed since, whose project isn't
    /// known any more.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub project: Option<String>,
    pub spent: SpendingAmount,
    /// How many of its agents are listed: those that spent something, and `unknown`.
    pub agents: u32,
    /// How many of those it isn't known of what they spent.
    pub unknown: u32,
    /// How many more of its agents were there and spent nothing.
    pub spent_nothing: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SpendingAgent {
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub id: AgentId,
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub name: Option<String>,
    /// As [`SpendingProject::project`].
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub project: Option<String>,
    #[cfg_attr(feature = "schema", schemars(schema_with = "harness_schema"))]
    pub harness: HarnessId,
    /// Null for an agent removed since, which has no page.
    #[cfg_attr(feature = "schema", schemars(schema_with = "state_schema"))]
    pub state: Option<AgentState>,
    /// Null where it worked and its harness never said what it spent.
    #[cfg_attr(feature = "schema", schemars(schema_with = "amount_schema"))]
    pub spent: Option<SpendingAmount>,
}

#[cfg(feature = "schema")]
fn text_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

/// The protocol's own words: it has their type in a schema of its own.
#[cfg(feature = "schema")]
fn harness_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "enum": HarnessId::ALL.map(HarnessId::as_str) })
}

#[cfg(feature = "schema")]
fn state_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let states = AgentState::ALL.map(AgentState::as_str);
    schemars::json_schema!({
        "anyOf": [{ "type": "string", "enum": states }, { "type": "null" }],
    })
}

#[cfg(feature = "schema")]
fn amount_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [generator.subschema_for::<SpendingAmount>(), { "type": "null" }],
    })
}

impl SpendingAmount {
    fn add(&mut self, spent: Self) {
        for (sum, more) in [
            (&mut self.usd_micros, spent.usd_micros),
            (&mut self.input_tokens, spent.input_tokens),
            (&mut self.cached_input_tokens, spent.cached_input_tokens),
            (&mut self.output_tokens, spent.output_tokens),
        ] {
            *sum = sum.saturating_add(more);
        }
    }

    /// What the most is by: dollars, then tokens, as no price says how the two compare.
    fn size(self) -> (u64, u64) {
        let tokens = self.input_tokens.saturating_add(self.output_tokens);
        (self.usd_micros, tokens)
    }
}

impl From<Spend> for SpendingAmount {
    fn from(spend: Spend) -> Self {
        Self {
            usd_micros: spend.usd_micros,
            input_tokens: spend.input_tokens,
            cached_input_tokens: spend.cached_input_tokens,
            output_tokens: spend.output_tokens,
        }
    }
}

/// Why a query is refused.
const REFUSED: &str = "what agents spent is asked for as ?days=<1, 7 or 30>, with \
     &project=<name> for one project and &limit=<1 to 500> for how many agents to list";

/// What the query asks for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    days: u32,
    project: Option<String>,
    limit: Option<u32>,
}

impl Asked {
    fn checked(self) -> Option<Self> {
        let limit = self.limit.unwrap_or(SPENDING_AGENTS);
        let takes = matches!(self.days, 1 | 7 | 30) && (1..=SPENDING_AGENTS_MAX).contains(&limit);
        takes.then_some(self)
    }
}

/// The last `days` days at `now`, the oldest first, and when the oldest began.
fn last_days(days: u32, now: &Zoned) -> Result<(Vec<Date>, Timestamp), jiff::Error> {
    let today = now.date();
    let days = (0..i64::from(days))
        .rev()
        .map(|ago| today.checked_sub(Span::new().try_days(ago)?))
        .collect::<Result<Vec<_>, _>>()?;
    let first = days.first().copied().unwrap_or(today);
    let since = first.to_zoned(now.time_zone().clone())?.timestamp();
    Ok((days, since))
}

/// What `agents`, each with its project, spent on `days`, as `asked`.
fn summed(agents: Vec<(AgentCosts, Option<String>)>, days: &[Date], asked: &Asked) -> Spending {
    let mut by_day: Vec<SpendingDay> = days
        .iter()
        .map(|day| SpendingDay {
            day: day.to_string(),
            spent: SpendingAmount::default(),
        })
        .collect();
    let mut total = SpendingAmount::default();
    let mut projects: HashMap<Option<String>, SpendingProject> = HashMap::new();
    let mut listed = Vec::new();
    let wanted = asked.project.as_deref().map(name_key);
    for (agent, project) in agents {
        if wanted.is_some() && project.as_deref().map(name_key) != wanted {
            continue;
        }
        let mut spent = SpendingAmount::default();
        for (day, cost) in &agent.days {
            let cost = SpendingAmount::from(*cost);
            spent.add(cost);
            if let Some(at) = days.iter().position(|of| of == day)
                && let Some(sum) = by_day.get_mut(at)
            {
                sum.spent.add(cost);
            }
        }
        total.add(spent);
        let of = projects
            .entry(project.clone())
            .or_insert_with(|| SpendingProject {
                project: project.clone(),
                spent: SpendingAmount::default(),
                agents: 0,
                unknown: 0,
                spent_nothing: 0,
            });
        of.spent.add(spent);
        let known = !agent.untold;
        if known && agent.days.is_empty() {
            of.spent_nothing += 1;
            continue;
        }
        of.agents += 1;
        of.unknown += u32::from(!known);
        listed.push(SpendingAgent {
            id: agent.id,
            name: agent.name,
            project,
            harness: agent.harness,
            state: agent.state,
            spent: known.then_some(spent),
        });
    }
    // One whose agents all spent nothing has nothing to show.
    let mut projects: Vec<_> = projects.into_values().filter(|of| of.agents > 0).collect();
    projects.sort_by_key(|of| (Reverse(of.spent.size()), of.project.clone()));
    listed.sort_by_key(|agent| Reverse(agent.spent.map(SpendingAmount::size)));
    let agent_count = u32::try_from(listed.len()).unwrap_or(u32::MAX);
    listed.truncate(asked.limit.unwrap_or(SPENDING_AGENTS) as usize);
    Spending {
        total,
        days: by_day,
        projects,
        agents: listed,
        agent_count,
    }
}

/// `GET /v1/spending`, to the human: the layer opens it to no agent.
pub(crate) async fn spending(
    State(core): State<RouteCore>,
    query: Result<Query<Asked>, QueryRejection>,
) -> Response {
    let Some(asked) = query.ok().and_then(|Query(asked)| asked.checked()) else {
        return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, REFUSED);
    };
    let (days, since) = match last_days(asked.days, &Zoned::now()) {
        Ok(days) => days,
        Err(err) => return internal(&err),
    };
    let read = core
        .read(move |gated| {
            let (Some(first), Some(last)) = (days.first(), days.last()) else {
                return Ok(summed(Vec::new(), &days, &asked));
            };
            let reads = gated.reads();
            let agents = reads
                .costs(since, *first, *last)?
                .into_iter()
                .map(|agent| {
                    let project = reads.agent_project(agent.id.as_str())?;
                    Ok((agent, project))
                })
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok::<_, rusqlite::Error>(summed(agents, &days, &asked))
        })
        .await;
    match read {
        Ok(Ok(spending)) => axum::Json(spending).into_response(),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

#[cfg(test)]
mod tests {
    use bazhen_core::cost::Spend;
    use bazhen_protocol::agents::{AgentState, HarnessId};
    use bazhen_protocol::ids::AgentId;
    use bazhen_store::AgentCosts;
    use jiff::civil::{Date, date};

    use super::{Asked, Spending, last_days, summed};

    const DAYS: [Date; 2] = [date(2026, 12, 27), date(2026, 12, 28)];

    fn agent(n: u32, days: &[(Date, u64, u64)]) -> AgentCosts {
        let spent = |usd_micros, input_tokens| Spend {
            usd_micros,
            input_tokens,
            ..Spend::default()
        };
        AgentCosts {
            id: AgentId::parse(&format!("agent_019000000000700080000000000000{n:02x}")).unwrap(),
            name: Some(format!("a-{n}")),
            harness: HarnessId::Codex,
            state: Some(AgentState::Running),
            days: days
                .iter()
                .map(|&(day, usd, input)| (day, spent(usd, input)))
                .collect(),
            untold: false,
        }
    }

    fn asked(project: Option<&str>, limit: Option<u32>) -> Asked {
        Asked {
            days: 1,
            project: project.map(str::to_owned),
            limit,
        }
    }

    /// Two agents in `lark`, one of them untold, and one that spent nothing; one in `wren`, one in no
    /// project, and one whose project isn't known.
    fn agents() -> Vec<(AgentCosts, Option<String>)> {
        let of = |agent, project: Option<&str>| (agent, project.map(str::to_owned));
        let untold = AgentCosts {
            untold: true,
            ..agent(2, &[])
        };
        vec![
            of(
                agent(1, &[(DAYS[0], 10, 0), (DAYS[1], 20, 0)]),
                Some("lark"),
            ),
            of(untold, Some("lark")),
            of(agent(3, &[]), Some("lark")),
            of(agent(4, &[(DAYS[1], 0, 900)]), Some("wren")),
            of(agent(5, &[(DAYS[1], 0, 7)]), Some("")),
            of(agent(6, &[(DAYS[0], 50, 0)]), None),
        ]
    }

    /// Each day's dollars and input tokens.
    fn days(spending: &Spending) -> Vec<(&str, u64, u64)> {
        let days = spending.days.iter();
        days.map(|d| (d.day.as_str(), d.spent.usd_micros, d.spent.input_tokens))
            .collect()
    }

    /// Each project with its dollars and tokens, and how many agents it lists, of how many of them
    /// it isn't known what they spent, and how many spent nothing.
    fn projects(spending: &Spending) -> Vec<(Option<&str>, [u64; 2], [u32; 3])> {
        let projects = spending.projects.iter();
        projects
            .map(|p| {
                let spent = [p.spent.usd_micros, p.spent.input_tokens];
                (
                    p.project.as_deref(),
                    spent,
                    [p.agents, p.unknown, p.spent_nothing],
                )
            })
            .collect()
    }

    /// Each agent's name, and its dollars and input tokens where they are known.
    fn listed(spending: &Spending) -> Vec<(&str, Option<[u64; 2]>)> {
        let agents = spending.agents.iter();
        agents
            .map(|a| {
                (
                    a.name.as_deref().unwrap(),
                    a.spent.map(|s| [s.usd_micros, s.input_tokens]),
                )
            })
            .collect()
    }

    #[test]
    fn sums_dollars_and_tokens_apart_by_day_project_and_agent_the_most_first() {
        let spending = summed(agents(), &DAYS, &asked(None, None));
        assert_eq!(
            (spending.total.usd_micros, spending.total.input_tokens),
            (80, 907)
        );
        assert_eq!(
            days(&spending),
            [("2026-12-27", 60, 0), ("2026-12-28", 20, 907)]
        );
        assert_eq!(
            projects(&spending),
            [
                (None, [50, 0], [1, 0, 0]),
                (Some("lark"), [30, 0], [2, 1, 1]),
                (Some("wren"), [0, 900], [1, 0, 0]),
                (Some(""), [0, 7], [1, 0, 0]),
            ]
        );
        assert_eq!(
            listed(&spending),
            [
                ("a-6", Some([50, 0])),
                ("a-1", Some([30, 0])),
                ("a-4", Some([0, 900])),
                ("a-5", Some([0, 7])),
                ("a-2", None),
            ]
        );
    }

    #[test]
    fn narrows_all_of_it_to_one_project_in_any_case_or_to_the_agents_in_none() {
        let lark = summed(agents(), &DAYS, &asked(Some("LARK"), None));
        assert_eq!(days(&lark), [("2026-12-27", 10, 0), ("2026-12-28", 20, 0)]);
        assert_eq!(projects(&lark), [(Some("lark"), [30, 0], [2, 1, 1])]);
        assert_eq!(listed(&lark), [("a-1", Some([30, 0])), ("a-2", None)]);
        let none = summed(agents(), &DAYS, &asked(Some(""), None));
        assert_eq!(listed(&none), [("a-5", Some([0, 7]))]);
    }

    #[test]
    fn lists_as_many_agents_as_asked_and_says_how_many_there_are() {
        let spending = summed(agents(), &DAYS, &asked(None, Some(2)));
        assert_eq!(
            (listed(&spending), spending.agent_count),
            (vec![("a-6", Some([50, 0])), ("a-1", Some([30, 0]))], 5)
        );
    }

    #[test]
    fn takes_the_days_of_the_computers_own_clock_from_when_the_first_began() {
        // At 00:30 in Berlin it is still the day before in UTC.
        let now = "2026-12-28T00:30[Europe/Berlin]".parse().unwrap();
        let (days, since) = last_days(7, &now).unwrap();
        let days: Vec<_> = days.iter().map(Date::to_string).collect();
        assert_eq!(
            (
                days.len(),
                days.first().unwrap().as_str(),
                days.last().unwrap().as_str()
            ),
            (7, "2026-12-22", "2026-12-28")
        );
        assert_eq!(since.to_string(), "2026-12-21T23:00:00Z");
    }
}
