//! `POST /v1/tasks`'s body held to `CreateTaskRequest`'s rules, so the store makes only a task the
//! TypeScript daemon would have. Each field is held to the edge's rule for it, and every
//! rule broken is named, as zod names every issue.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use bazhen_daemon::layer::{Caller, RouteCore, fail};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{
    BRIEF_RULE, KEY_RULE, OBJECT_RULE, PARENT_RULE, TITLE_RULE, is_key, new_brief_broken,
    task_title,
};
use bazhen_protocol::short_ids::Named;
use bazhen_protocol::tasks::Grant;
use serde_json::Value;

use crate::store::tasks::NewTask;

/// `POST /v1/tasks`: a task for its caller, made once per idempotency key, with the role the body
/// asks to grant on it, granted in the same write.
pub(crate) async fn create_task(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    body: Bytes,
) -> Response {
    let (task, assign) = match asked(&body) {
        Ok(asked) => asked,
        Err(Refused::Invalid(message)) => {
            return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &message);
        }
    };
    let task = NewTask {
        caller: caller.agent().cloned(),
        ..task
    };
    crate::task_verbs::create(&core, &caller, task, assign).await
}

/// Why a body makes no task.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// It breaks the schema's rules, which the message names.
    Invalid(String),
}

/// The task `body` asks for, and the role it asks to grant on it, if any. Every rule is checked,
/// and each one broken named, as the schema parses the whole body before the route sees it. Keys
/// the schema doesn't know are dropped, as it drops them.
///
/// # Errors
///
/// [`Refused`], saying why.
pub(crate) fn asked(body: &[u8]) -> Result<(NewTask, Option<Grant>), Refused> {
    let Ok(Value::Object(body)) = bazhen_json::from_slice(body) else {
        return Err(Refused::Invalid(OBJECT_RULE.to_owned()));
    };
    let text = |key: &str| match body.get(key) {
        Some(Value::String(text)) => Some(text.as_str()),
        _ => None,
    };
    let key = text("idempotencyKey").filter(|key| is_key(key));
    let title = text("title").and_then(task_title);
    let brief_broken = text("brief").map_or(Some(BRIEF_RULE), new_brief_broken);
    let brief = text("brief").filter(|_| brief_broken.is_none());
    let parent = match body.get("parentTaskId") {
        None => Some(None),
        Some(Value::String(id)) => Named::parse(id).map(Some),
        Some(_) => None,
    };
    let assign = match body.get("assign") {
        None => Some(None),
        Some(grant) => serde_json::from_value::<Grant>(grant.clone())
            .ok()
            .map(Some),
    };
    let broken: Vec<&str> = [
        (key.is_none(), KEY_RULE),
        (title.is_none(), TITLE_RULE),
        (brief.is_none(), brief_broken.unwrap_or(BRIEF_RULE)),
        (parent.is_none(), PARENT_RULE),
        (assign.is_none(), "assign is an agent and a role"),
    ]
    .into_iter()
    .filter_map(|(broken, rule)| broken.then_some(rule))
    .collect();
    match (key, title, brief, parent, assign) {
        (Some(key), Some(title), Some(brief), Some(parent), Some(assign)) => Ok((
            NewTask {
                caller: None,
                key: key.to_owned(),
                title: title.to_owned(),
                brief: brief.to_owned(),
                parent,
            },
            assign,
        )),
        _ => Err(Refused::Invalid(broken.join("; "))),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn fixture() -> Value {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/protocol/fixtures/store/events.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn body(value: &Value) -> Vec<u8> {
        serde_json::to_vec(value).unwrap()
    }

    fn valid() -> Value {
        json!({ "idempotencyKey": "k", "title": "T", "brief": "b" })
    }

    fn with(key: &str, value: Value) -> Vec<u8> {
        let mut request = valid();
        request[key] = value;
        body(&request)
    }

    #[test]
    fn keeps_each_request_the_typescript_daemon_recorded_as_it_recorded_it() {
        let log = &fixture()["log"];
        for (request, row) in log["requests"]
            .as_array()
            .unwrap()
            .iter()
            .zip(log["tables"]["idempotency_keys"].as_array().unwrap())
        {
            let (task, _) = asked(&body(request)).unwrap();
            assert_eq!(task.key, row["key"].as_str().unwrap());
            let kept: Value = serde_json::from_str(row["response"].as_str().unwrap()).unwrap();
            assert_eq!(
                task.request_text_assigning(None).unwrap(),
                kept["request"].as_str().unwrap()
            );
        }
    }

    #[test]
    fn takes_a_title_trimmed_a_parent_by_id_and_drops_keys_it_doesnt_know() {
        let parent = "task_01900000000070008000000000000002";
        let mut request = valid();
        request["title"] = json!("\u{feff} Ship\u{a0}it \n");
        request["parentTaskId"] = json!(parent);
        request["extra"] = json!(1);
        let (task, assign) = asked(&body(&request)).unwrap();
        assert_eq!((task.title.as_str(), assign), ("Ship\u{a0}it", None));
        assert_eq!(task.parent.unwrap().to_string(), parent);
    }

    #[test]
    fn refuses_a_body_that_breaks_a_rule_naming_each_one_broken() {
        let long = |n: usize| json!("x".repeat(n));
        let refused = [
            (b"not json".to_vec(), "the body is not a JSON object"),
            (body(&json!(["k"])), "the body is not a JSON object"),
            (body(&json!({})), "idempotencyKey"),
            (with("idempotencyKey", json!("")), "idempotencyKey"),
            (with("idempotencyKey", long(201)), "idempotencyKey"),
            (with("title", json!("  ")), "title"),
            (with("title", long(201)), "title"),
            (with("title", json!("a\u{1b}[2J")), "title"),
            (with("title", json!("a\u{202e}b")), "title"),
            (with("title", json!("a\u{200b}b")), "title"),
            (with("title", json!("a\u{e0041}b")), "title"),
            (with("title", json!(7)), "title"),
            (with("brief", json!("")), "brief"),
            (with("brief", long(20_001)), "brief"),
            (with("brief", json!("a\u{1b}[2J")), "a brief can't"),
            (with("brief", json!("a\rb")), "a brief can't"),
            (with("brief", json!("a\u{202e}b")), "a brief can't"),
            (with("brief", json!("a\u{e0041}b")), "a brief can't"),
            (with("parentTaskId", json!(null)), "parentTaskId"),
            (with("parentTaskId", json!("task_1")), "parentTaskId"),
            (
                with("assign", json!({ "agentId": "agent_x", "role": "Worker!" })),
                "assign",
            ),
        ];
        for (request, rule) in refused {
            let answer = asked(&request);
            assert!(
                matches!(&answer, Err(Refused::Invalid(message)) if message.contains(rule)),
                "{}: {answer:?}",
                String::from_utf8_lossy(&request)
            );
        }
        assert!(asked(&with("title", long(200))).is_ok());
        assert!(asked(&with("brief", long(20_000))).is_ok());
        let both = body(&json!({ "idempotencyKey": "", "title": "", "brief": "b" }));
        assert!(
            matches!(asked(&both), Err(Refused::Invalid(m)) if m.contains("idempotencyKey") && m.contains("title"))
        );
    }

    #[test]
    fn counts_each_bound_in_code_points_so_astral_text_at_it_is_taken_and_one_past_refused() {
        let emoji = |n: usize| json!("\u{1f600}".repeat(n));
        for (key, max) in [("idempotencyKey", 200), ("title", 200), ("brief", 20_000)] {
            assert!(asked(&with(key, emoji(max))).is_ok(), "{key} at {max}");
            let past = asked(&with(key, emoji(max + 1)));
            assert!(
                matches!(&past, Err(Refused::Invalid(m)) if m.starts_with(key)),
                "{key} past {max}: {past:?}"
            );
        }
    }

    #[test]
    fn takes_the_role_a_valid_body_asks_to_grant_with_the_task() {
        let grant = json!({ "agentId": "reviewer-1", "role": "worker" });
        let (_, assign) = asked(&with("assign", grant.clone())).unwrap();
        assert_eq!(
            assign.map(|a| (a.agent_id.as_str().to_owned(), a.role.as_str().to_owned())),
            Some(("reviewer-1".to_owned(), "worker".to_owned()))
        );
        let mut request = valid();
        request["assign"] = grant;
        request["brief"] = json!("");
        assert!(
            matches!(asked(&body(&request)), Err(Refused::Invalid(m)) if m.starts_with("brief"))
        );
    }

    #[test]
    fn makes_no_task_whose_assign_is_its_agent_and_role_in_an_array() {
        let refused = asked(&with("assign", json!(["reviewer-1", "worker"])));
        assert_eq!(
            refused.map(drop),
            Err(Refused::Invalid("assign is an agent and a role".to_owned()))
        );
    }

    #[test]
    fn makes_no_task_of_one_wrapped_in_a_key_named_like_serde_json_raw_value() {
        let token = "$serde_json::private::RawValue";
        assert!(asked(&body(&valid())).is_ok());
        let wrapped = json!({ token: valid().to_string() });
        assert!(asked(&body(&wrapped)).is_err(), "{wrapped}");
        let grant = json!({ "agentId": "reviewer-1", "role": "worker" });
        let assign = with("assign", json!({ token: grant.to_string() }));
        assert!(asked(&assign).is_err());
    }
}
