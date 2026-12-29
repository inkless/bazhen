//! What an agent has in the background, as its starter names it beside each state.

use bazhen_protocol::agents::{BACKGROUND_MAX, BackgroundItem, BackgroundKind};

use crate::Observed;
use crate::js::Js;
use crate::text::background;

/// All that runs in the background, as `state` says it is now; none where it doesn't say, as a
/// starter from before it did.
pub(super) fn left(state: &Js) -> Option<Observed> {
    let Some(Js::Array(jobs)) = state.field("background") else {
        return None;
    };
    let items = jobs.iter().filter_map(item).take(BACKGROUND_MAX).collect();
    Some(Observed::Background { items, live: true })
}

fn item(job: &Js) -> Option<BackgroundItem> {
    let text = |name: &str| job.field(name).and_then(Js::as_str);
    let command = text("command").and_then(background);
    // opencode names a command by itself where it has no other name.
    let title = text("title").and_then(background);
    Some(BackgroundItem {
        id: text("id").filter(|id| !id.is_empty())?.to_owned(),
        kind: match text("kind")? {
            "shell" => BackgroundKind::Shell,
            "subagent" => BackgroundKind::Subagent,
            _ => BackgroundKind::Other,
        },
        title: title.filter(|title| Some(title) != command.as_ref()),
        command,
        next_at: None,
        repeats: false,
    })
}
