//! The last measured step of the session on screen. The session's own tokens add up every step.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::api::encoded;
use crate::joined::is_folder;
use crate::plain::is_plain;

/// Shared by event and mail reads. Keep only the small report and model limits, never message text.
#[derive(Default)]
pub(crate) struct UsageCache {
    last: Option<(String, u64, Option<Value>)>,
    windows: Option<(String, HashMap<String, u64>)>,
}

impl UsageCache {
    /// A failure costs only this reading. Even then, don't ask again at the same revision.
    pub(crate) fn report(
        &mut self,
        session: &str,
        root: &Value,
        mut get: impl FnMut(&str) -> Option<Value>,
    ) -> Option<Value> {
        let revision = root.pointer("/time/updated")?.as_u64()?;
        if let Some((id, at, report)) = &self.last
            && id == session
            && *at == revision
        {
            return report.clone();
        }
        let report = self.measure(session, root, &mut get);
        self.last = Some((session.to_owned(), revision, report.clone()));
        report
    }

    fn measure(
        &mut self,
        session: &str,
        root: &Value,
        get: &mut impl FnMut(&str) -> Option<Value>,
    ) -> Option<Value> {
        let path = format!("/api/session/{session}/message?order=desc&limit=16");
        let messages = get(&path);
        let step = messages.as_ref().and_then(|page| last_step(root, page));
        let model = root.get("model").or_else(|| step?.get("model"))?;
        let name = name_of(model)?;
        let effort = model
            .get("variant")
            .and_then(Value::as_str)
            // opencode's session API supplies "default" when no effort was selected.
            .filter(|e| *e != "default" && is_plain(e, 200));
        let used = step
            .filter(|s| s.get("model").and_then(name_of).as_ref() == Some(&name))
            .and_then(tokens);
        let window = root
            .pointer("/location/directory")
            .and_then(Value::as_str)
            .filter(|dir| is_folder(dir))
            .and_then(|dir| self.window(dir, &name, get));
        Some(json!({"model":name,"effort":effort,"used":used,"window":window}))
    }

    /// Plugins may still be loading at the first reading. Only reuse a listing that
    /// answers this session's question in its current folder.
    fn window(
        &mut self,
        dir: &str,
        name: &str,
        get: &mut impl FnMut(&str) -> Option<Value>,
    ) -> Option<u64> {
        if let Some((folder, windows)) = &self.windows
            && folder == dir
            && let Some(limit) = windows.get(name)
        {
            return Some(*limit);
        }
        let path = format!("/api/model?location[directory]={}", encoded(dir));
        let windows = limits(get(&path).as_ref());
        let limit = windows.get(name).copied();
        self.windows = (!windows.is_empty()).then(|| (dir.to_owned(), windows));
        limit
    }
}

fn name_of(model: &Value) -> Option<String> {
    let provider = model.get("providerID")?.as_str()?;
    let id = model.get("id")?.as_str()?;
    let name = format!("{provider}/{id}");
    (!provider.is_empty() && !provider.contains('/') && !id.is_empty() && is_plain(&name, 200))
        .then_some(name)
}

fn limits(reply: Option<&Value>) -> HashMap<String, u64> {
    let models = reply.and_then(|r| r.get("data")?.as_array());
    models
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let limit = model
                .pointer("/limit/context")?
                .as_u64()
                .filter(|n| *n > 0)?;
            Some((name_of(model)?, limit))
        })
        .collect()
}

/// Match opencode's lastAssistantWithUsage, walking backwards from the undo boundary.
/// If the page doesn't reach that boundary or the measured step, there is no reading.
fn last_step<'a>(root: &Value, page: &'a Value) -> Option<&'a Value> {
    let mut messages = page.get("data")?.as_array()?.iter();
    if let Some(revert) = root.get("revert").filter(|v| !v.is_null()) {
        let boundary = revert.get("messageID")?.as_str()?;
        messages.find(|m| m.get("id").and_then(Value::as_str) == Some(boundary))?;
    }
    for message in messages {
        match message.get("type")?.as_str()? {
            "compaction" if message.get("status")?.as_str()? == "completed" => return None,
            "assistant" if message.get("tokens").is_some() => return Some(message),
            _ => {}
        }
    }
    None
}

fn tokens(step: &Value) -> Option<u64> {
    let usage = step.get("tokens")?;
    let fields = [
        "/input",
        "/output",
        "/reasoning",
        "/cache/read",
        "/cache/write",
    ];
    let total = fields.into_iter().try_fold(0_u64, |sum, field| {
        sum.checked_add(usage.pointer(field)?.as_u64()?)
    })?;
    (total > 0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_last_measured_step_once_per_revision_and_models_once() {
        let model = json!({"providerID":"fake","id":"one","variant":"high"});
        let mut root = json!({"model":model,"time":{"updated":1},"location":{"directory":"/a b"}});
        let step = json!({"type":"assistant","id":"m1","model":model,"content":"private",
            "tokens":{"input":10,"output":5,"reasoning":1,"cache":{"read":20,"write":3}}});
        let mut cache = UsageCache::default();
        let offered = json!({"providerID":"fake","id":"one","limit":{"context":100_000}});
        let mut paths = Vec::new();
        let mut read = |root: &Value, messages: Value| {
            cache.report("ses_one", root, |path| {
                paths.push(path.to_owned());
                if path == "/api/model?location[directory]=/a%20b" {
                    return Some(json!({"data":[offered]}));
                }
                assert!(path.starts_with("/api/session/ses_one/message?order=desc&limit="));
                Some(json!({"data":messages}))
            })
        };
        let expected = json!({"model":"fake/one","effort":"high","window":100_000,"used":39});
        let compact = json!({"type":"compaction","status":"completed","id":"m2"});
        assert_eq!(
            read(&root, json!([{"type":"assistant"},step,compact])),
            Some(expected.clone())
        );
        assert_eq!(read(&root, json!([])), Some(expected.clone()));
        root["time"]["updated"] = json!(2);
        let after = read(&root, json!([compact, step])).unwrap();
        assert!(after["used"].is_null());
        root["time"]["updated"] = json!(3);
        root["revert"] = json!({"messageID":"m2"});
        assert_eq!(read(&root, json!([compact, step])), Some(expected));
        root["time"]["updated"] = json!(4);
        assert!(read(&root, json!([step])).unwrap()["used"].is_null());
        root["time"]["updated"] = json!(5);
        root["revert"] = Value::Null;
        root["model"]["id"] = json!("two");
        let switched = read(&root, json!([step])).unwrap();
        assert_eq!(switched["model"], "fake/two");
        assert!(switched["used"].is_null() && switched["window"].is_null());
        assert_eq!(paths.len(), 7);

        let mut fresh = UsageCache::default();
        let partial = fresh.report("ses_one", &root, |_| None).unwrap();
        assert_eq!(partial, switched);
        assert_eq!(
            fresh.report("ses_one", &root, |_| panic!("asked again")),
            Some(partial)
        );
    }

    fn session(at: u64, folder: &str) -> Value {
        json!({"time":{"updated":at},"location":{"directory":folder},
            "model":{"providerID":"fake","id":"one","variant":"default"}})
    }

    fn models(id: &str, window: u64) -> Value {
        json!({"data":[{"providerID":"fake","id":id,"limit":{"context":window}}]})
    }

    #[test]
    fn the_session_default_is_no_effort_in_details() {
        let mut cache = UsageCache::default();
        let reading = cache
            .report("ses_one", &session(1, "/app"), |_| None)
            .unwrap();
        assert_eq!(reading["effort"], Value::Null);
    }

    fn window_after(mut first: Option<Value>, next: &str) -> Value {
        let mut cache = UsageCache::default();
        let root = session(1, "/app");
        let report = cache.report("ses_one", &root, |path| {
            if path.starts_with("/api/model?") {
                first.take()
            } else {
                None
            }
        });
        assert_eq!(
            cache.report("ses_one", &root, |_| panic!("same revision")),
            report
        );
        let mut asked = Vec::new();
        let reading = cache
            .report("ses_one", &session(2, next), |path| {
                asked.push(path.to_owned());
                (path == format!("/api/model?location[directory]={next}"))
                    .then(|| models("one", 100_000))
            })
            .unwrap();
        assert!(asked.len() <= 2);
        reading["window"].clone()
    }

    #[test]
    fn recovers_the_window_after_a_failed_listing() {
        assert_eq!(window_after(None, "/app"), 100_000);
    }

    #[test]
    fn recovers_the_window_after_an_empty_listing() {
        assert_eq!(window_after(Some(json!({"data":[]})), "/app"), 100_000);
    }

    #[test]
    fn recovers_the_window_after_a_listing_without_the_model() {
        assert_eq!(window_after(Some(models("two", 200_000)), "/app"), 100_000);
    }

    #[test]
    fn recovers_the_window_after_a_move_to_another_folder() {
        assert_eq!(
            window_after(Some(models("one", 200_000)), "/other"),
            100_000
        );
    }
}
