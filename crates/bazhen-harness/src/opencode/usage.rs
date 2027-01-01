//! How full the session on opencode's screen is, as the starter last saw it.

use bazhen_protocol::agents::Usage;
use bazhen_protocol::names::Effort;

use crate::Observed;
use crate::js::Js;
use crate::text::{count, whole};

pub(super) fn observed(state: &Js) -> Option<Observed> {
    let report = state.field("usage")?;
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
    let usage = Usage {
        model: Some(whole(model, 200).to_owned()),
        effort,
        context_used_tokens: used.and_then(count),
        context_window_tokens: window.and_then(count),
        context_used_percent: used
            .zip(window)
            .map(|(held, size)| (held / size * 100.0).round().min(100.0)),
        limits: None,
    };
    Some(Observed::Usage { usage, spent: None })
}
