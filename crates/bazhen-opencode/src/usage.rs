//! The last measured step of the session on screen. The session's own tokens add up every step.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::api::encoded;
use crate::joined::is_folder;
use crate::plain::is_plain;

/// Shared by event and mail reads. Keep only the small report and model limits, never message text.
#[derive(Default)]
pub(crate) struct UsageCache {
    last: Option<(String, Revision, Option<Value>)>,
    summary: String,
    windows: Option<(String, HashMap<String, u64>)>,
}

#[derive(PartialEq)]
struct Revision {
    updated: u64,
    idle: Option<u64>,
}

impl UsageCache {
    /// A new connection to the same remote session needs fresh models and messages.
    pub(crate) fn disconnected(&mut self) {
        self.last = None;
        self.windows = None;
    }

    /// A failure costs only this reading. Even then, don't ask again at the same revision.
    pub(crate) fn report(
        &mut self,
        session: &str,
        root: &Value,
        mut get: impl FnMut(&str) -> Option<Value>,
    ) -> Option<Value> {
        let revision = Revision {
            updated: root.pointer("/time/updated")?.as_u64()?,
            idle: root.pointer("/time/idle").and_then(Value::as_u64),
        };
        if self.last.as_ref().is_some_and(|(id, ..)| id != session) {
            self.summary.clear();
        }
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
        let page = messages.as_ref().and_then(|page| visible(root, page));
        let step = page.and_then(last_step);
        let summary = page.and_then(|messages| {
            // opencode assigns ascending message IDs. Keep the last completed boundary
            // even when it falls off the page. Older steps can still be shown after undo.
            let completed = messages.iter().find(|m| completed(m));
            if let Some(done) = completed {
                let id = done.get("id")?.as_str()?;
                if !crate::is_id(id) {
                    return None;
                }
                if id > self.summary.as_str() {
                    id.clone_into(&mut self.summary);
                }
            }
            if let Some(step) = step
                && step.get("id")?.as_str()? <= self.summary.as_str()
            {
                return None;
            }
            Some(self.summary.clone())
        });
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
        let mut report = json!({"model":name,"effort":effort,"used":used,"window":window});
        if let (Some(summary), Some(fields)) = (summary, report.as_object_mut()) {
            fields.insert("summary".to_owned(), Value::String(summary));
        }
        Some(report)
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
fn visible<'a>(root: &Value, page: &'a Value) -> Option<&'a [Value]> {
    let mut messages = page.get("data")?.as_array()?.iter();
    if let Some(revert) = root.get("revert").filter(|v| !v.is_null()) {
        let boundary = revert.get("messageID")?.as_str()?;
        messages.find(|m| m.get("id").and_then(Value::as_str) == Some(boundary))?;
    }
    Some(messages.as_slice())
}

fn completed(message: &Value) -> bool {
    message.get("type").and_then(Value::as_str) == Some("compaction")
        && message.get("status").and_then(Value::as_str) == Some("completed")
}

fn last_step(messages: &[Value]) -> Option<&Value> {
    for message in messages {
        match message.get("type")?.as_str()? {
            "compaction" if completed(message) => return None,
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
        let mut first = expected.clone();
        first["summary"] = json!("");
        assert_eq!(
            read(&root, json!([{"type":"assistant"},step])),
            Some(first.clone())
        );
        assert_eq!(read(&root, json!([])), Some(first));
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

    #[test]
    fn only_completed_summaries_advance_the_boundary_and_late_steps_cannot_fill_it() {
        let mut cache = UsageCache::default();
        let step = |id: &str, input: u64| {
            json!({"type":"assistant","id":id,
            "model":{"providerID":"fake","id":"one"},
            "tokens":{"input":input,"output":5,"reasoning":0,"cache":{"read":0,"write":0}}})
        };
        let old = step("msg_01", 90_000);
        let mut read = |idle: u64, messages: Value| {
            if idle == 5 {
                cache.disconnected();
            }
            let mut root = session(1, "/app");
            root["time"]["idle"] = json!(idle);
            cache
                .report("ses_one", &root, |path| {
                    path.contains("/message?").then(|| json!({"data":messages}))
                })
                .unwrap()
        };
        let summary = |status| json!({"type":"compaction","status":status,"id":"msg_02"});
        for (idle, status) in [(1, "failed"), (2, "running")] {
            let before = read(idle, json!([summary(status), old]));
            assert_eq!(before["used"], 90_005);
            assert_eq!(before["summary"], "");
        }
        let done = summary("completed");
        let after = read(3, json!([done, old]));
        assert_eq!(after["summary"], "msg_02");
        assert!(after["used"].is_null());
        let low = read(4, json!([step("msg_03", 1000), done]));
        assert_eq!(low["used"], 1005);
        let late = read(5, json!([old]));
        assert!(late["summary"].is_null());
        let full = read(6, json!([step("msg_04", 90_000)]));
        assert_eq!(full["summary"], "msg_02");
        assert_eq!(full["used"], 90_005);
    }
}
