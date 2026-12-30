//! The text an agent was given at its launch, held to the one it would be given now
//! (`/v1/agents/:id/told`).

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::told::{AgentToldResponse, TodaysText, ToldOf, ToldPart};
use bazhen_store::Prompt;
use serde::Deserialize as _;
use serde::de::IntoDeserializer as _;

use super::prompts::Composed;
use super::{AgentError, Agents};
use crate::agent_routes::{agents_of, refusal};
use crate::routes::{PathId, Shared};
use bazhen_protocol::presets::FOLDER;

/// `GET /v1/agents/:id/told`.
pub(crate) async fn told(State(shared): State<Shared>, PathId(id): PathId) -> Response {
    let answer = match agents_of(&shared) {
        Ok(agents) => agents.told_at_launch(id).await,
        Err(err) => Err(err),
    };
    match answer {
        Ok(told) => axum::Json(told).into_response(),
        Err(err) => refusal(&err),
    }
}

impl Agents {
    async fn told_at_launch(&self, id: String) -> Result<AgentToldResponse, AgentError> {
        let asked = id.clone();
        let read = self
            .deps
            .store
            .run(move |store| {
                let reads = store.reads();
                let Some(launch) = reads.agent_launch(&asked)? else {
                    return Ok(None);
                };
                Ok::<_, rusqlite::Error>(Some((
                    launch,
                    reads.kept_prompt(&asked)?,
                    reads.told_words(&asked)?,
                    reads.launched_name(&asked)?,
                )))
            })
            .await??;
        let Some((launch, kept, told_words, name)) = read else {
            return Err(AgentError::Unknown(id));
        };
        let Some(kept) = kept else {
            return Ok(AgentToldResponse::Unkept);
        };
        let parts = parts_of(&kept);
        // A Plain agent launched before there were words for one was told none.
        let said = parts.iter().any(|part| match part.of {
            ToldOf::Worktree => false,
            ToldOf::Plain | ToldOf::Own => true,
            ToldOf::Whole | ToldOf::Shared | ToldOf::Preset | ToldOf::Folder => told_words,
        });
        if !said {
            let worktree = Some(kept.text().to_owned()).filter(|said| !said.is_empty());
            return Ok(AgentToldResponse::Nothing { worktree });
        }
        if !told_words {
            let now = self.told_plain().await?;
            return Ok(AgentToldResponse::Told {
                today: compared(&parts, now.text()),
                parts,
                plain: true,
            });
        }
        let now = self.told(launch.labels).await?;
        let today = if now.gone {
            TodaysText::Gone
        } else {
            let folder = self.folder_there(&launch.project).await?;
            if folder.is_none() && now.prompt.places(FOLDER) {
                TodaysText::NoFolder
            } else {
                let now = Composed::naming(&now.prompt, folder.as_deref());
                let now = now.named(name.as_deref().unwrap_or_default());
                compared(&parts, now.prompt.text())
            }
        };
        Ok(AgentToldResponse::Told {
            parts,
            today,
            plain: false,
        })
    }
}

/// `kept` in its parts, or in one where they aren't known or a later daemon named one.
fn parts_of(kept: &Prompt) -> Vec<ToldPart> {
    let known = |(of, text): (&str, &str)| {
        let of: Result<_, serde::de::value::Error> = ToldOf::deserialize(of.into_deserializer());
        Some(ToldPart {
            of: of.ok()?,
            text: text.to_owned(),
        })
    };
    let parts: Option<Vec<_>> = kept.parts().into_iter().map(known).collect();
    match parts {
        Some(parts) if !parts.is_empty() => parts,
        _ if kept.text().is_empty() => Vec::new(),
        _ => vec![ToldPart {
            of: ToldOf::Whole,
            text: kept.text().to_owned(),
        }],
    }
}

/// How `parts` compare with `now`, neither with the blank space it begins with, which what is told
/// of a worktree takes off.
fn compared(parts: &[ToldPart], now: &str) -> TodaysText {
    let whole = parts.iter().any(|part| part.of == ToldOf::Whole);
    let its_own = parts.iter().filter(|part| part.of != ToldOf::Worktree);
    let was: String = its_own.map(|part| part.text.as_str()).collect();
    match was.trim_start().strip_prefix(now.trim_start()) {
        Some("") => TodaysText::Same,
        // What follows may be what it was told of its worktree.
        Some(_) if whole => TodaysText::Unknown,
        _ => TodaysText::Different,
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::agents::{LaunchAgentRequest, LaunchInstructions};

    use super::*;
    use crate::agents::tests::{Setup, request, setup_with};
    use crate::testing::runtime;

    #[test]
    fn a_plain_agent_launched_before_there_were_words_for_one_is_still_one_told_nothing() {
        let f = setup_with(Setup {
            told: crate::promised::Told::new(|_| "the default".to_owned())
                .and_plain(|| "a few words".to_owned().into()),
            ..Setup::default()
        });
        let asked = LaunchAgentRequest {
            instructions: Some(LaunchInstructions::None),
            ..request("k-1")
        };
        let agent = runtime().block_on(f.launch(asked)).unwrap().agent_id;
        for kept in ["", "In a worktree."] {
            let changed = runtime().block_on(f.store.run(move |store| {
                store.write(|w| {
                    let as_before = "UPDATE agent_prompts SET text = ?, parts = NULL";
                    w.connection().execute(as_before, [kept])
                })
            }));
            assert_eq!(changed.unwrap().unwrap(), 1);
            let told = runtime().block_on(f.agents.told_at_launch(agent.as_str().to_owned()));
            let worktree = Some(kept.to_owned()).filter(|kept| !kept.is_empty());
            assert_eq!(told, Ok(AgentToldResponse::Nothing { worktree }));
        }
    }
}
