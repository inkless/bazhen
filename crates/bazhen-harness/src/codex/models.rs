//! The models Codex's app-server offers (`model/list`).

use super::wire::{field, string};
use crate::js::Js;
use crate::models::{ASKED_WITHIN, MODELS_MAX, Offered, listed};
use crate::{ChannelPort, LaunchError, Model};
use serde_json::json;

/// The most pages of its list the server is asked for, so one that always names another ends.
const PAGES_MAX: usize = 5;

/// The models it doesn't hide, across its list's pages.
pub(super) async fn list(channel: &dyn ChannelPort) -> Result<Vec<Model>, LaunchError> {
    let failed =
        |why: &str| LaunchError::Unavailable(format!("Codex didn't list its models: {why}"));
    let mut pages = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..PAGES_MAX {
        let params = json!({ "cursor": cursor, "limit": MODELS_MAX, "includeHidden": false });
        let answer = channel
            .request_within("model/list", params, ASKED_WITHIN)
            .await
            .map_err(|err| failed(&err.message))?;
        let page = Js::parse(answer.to_string().as_bytes())
            .filter(|page| matches!(field(page, "data"), Some(Js::Array(_))))
            .ok_or_else(|| failed("its answer can't be read"))?;
        cursor = string(&page, "nextCursor").map(str::to_owned);
        pages.push(page);
        if cursor.is_none() {
            return Ok(listed(pages.iter().flat_map(offered)));
        }
    }
    Err(failed("its list doesn't end"))
}

/// The models of one page of the list that it doesn't hide.
fn offered(page: &Js) -> impl Iterator<Item = Offered<'_>> {
    let models = match field(page, "data") {
        Some(Js::Array(models)) => models.as_slice(),
        _ => &[],
    };
    models
        .iter()
        .filter(|model| !matches!(field(model, "hidden"), Some(Js::Bool(true))))
        .filter_map(|model| {
            Some(Offered {
                id: string(model, "model")?,
                name: string(model, "displayName"),
                description: string(model, "description"),
                efforts: match field(model, "supportedReasoningEfforts") {
                    Some(Js::Array(efforts)) => efforts
                        .iter()
                        .filter_map(|effort| string(effort, "reasoningEffort"))
                        .collect(),
                    _ => Vec::new(),
                },
            })
        })
}
