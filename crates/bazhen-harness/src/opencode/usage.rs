//! How full the session on opencode's screen is, as the starter last saw it.

use bazhen_protocol::agents::Usage;
use bazhen_protocol::names::Effort;

use crate::Observed;
use crate::js::Js;
use crate::text::{count, whole};

pub(super) fn observed(state: &Js) -> Vec<Observed> {
    let Some(report) = state.field("usage") else {
        return Vec::new();
    };
    let summary = report
        .field("summary")
        .and_then(Js::as_str)
        .filter(|id| id.is_empty() || bazhen_opencode::is_id(id));
    let mut facts = Vec::new();
    if let Some(id) = summary {
        facts.push(Observed::LastSummary {
            id: id.to_owned(),
            sign: bazhen_protocol::agent_events::CompactedSign::OpencodeMessage,
        });
    }
    if let Some(usage) = usage(report) {
        let filled = usage.context_used_tokens.map(|tokens| Observed::Filled {
            tokens,
            window: usage.context_window_tokens,
            share: None,
        });
        facts.push(Observed::Usage { usage, spent: None });
        if summary.is_some() {
            facts.extend(filled);
        }
    }
    facts
}

fn usage(report: &Js) -> Option<Usage> {
    let model = report.field("model")?.as_str().filter(|s| !s.is_empty())?;
    let effort = report
        .field("effort")
        .and_then(Js::as_str)
        .and_then(Effort::parse);
    let number = |key| {
        let n = report.field(key)?.as_number()?;
        (n > 0.0 && n.fract() == 0.0 && count(n).is_some()).then_some(n)
    };
    let used = number("used");
    let window = number("window");
    Some(Usage {
        model: Some(whole(model, 200).to_owned()),
        effort,
        context_used_tokens: used.and_then(count),
        context_window_tokens: window.and_then(count),
        context_used_percent: used
            .zip(window)
            .map(|(held, size)| (held / size * 100.0).round().min(100.0)),
        limits: None,
    })
}
