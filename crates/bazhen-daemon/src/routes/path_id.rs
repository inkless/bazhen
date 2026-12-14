//! A route's id from its path, and the protocol's error body when the path's bytes aren't text.

use axum::extract::rejection::RawPathParamsRejection;
use axum::extract::{FromRequestParts, RawPathParams};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::Response;
use bazhen_protocol::daemon::ErrorCode;

use super::{fail, internal};

/// The one path parameter of a route, decoded. A route reads its id through this and never
/// through axum's `Path`, whose rejection of a path that isn't UTF-8 (`%FF`) is a plain-text 400
/// where every other bad request is the protocol's JSON error.
#[derive(Debug)]
pub struct PathId(pub String);

impl<S: Send + Sync> FromRequestParts<S> for PathId {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let params = match RawPathParams::from_request_parts(parts, state).await {
            Ok(params) => params,
            Err(RawPathParamsRejection::InvalidUtf8InPathParam(_)) => {
                return Err(fail(
                    StatusCode::BAD_REQUEST,
                    ErrorCode::InvalidRequest,
                    "the id in the path isn't valid UTF-8",
                ));
            }
            Err(other) => return Err(internal(&other)),
        };
        let mut params = params.iter();
        match (params.next(), params.next()) {
            (Some((_, id)), None) => Ok(Self(id.to_owned())),
            _ => Err(internal(
                &"a route took PathId without exactly one path parameter",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::Method;
    use serde_json::Value;
    use tower::ServiceExt;

    use crate::routes::{Gate, Shared, Stop, guard, http_router, socket_router};

    const ROUTES: &str = include_str!("../routes.rs");
    const HOST: &str = "127.0.0.1:7900";
    const ORIGIN: &str = "http://127.0.0.1:7900";

    /// The path literals of the routers that take an id, as each listener serves them.
    fn id_routes() -> (Vec<String>, Vec<String>) {
        let routers = ROUTES.split("#[cfg(test)]\nmod edge;").next().unwrap();
        let mut socket = Vec::new();
        let mut http = Vec::new();
        for literal in routers.split('"').skip(1).step_by(2) {
            if !literal.starts_with('/') || !literal.contains("{id}") {
                continue;
            }
            match literal.strip_prefix("/v1") {
                Some(path) => socket.push(format!("/v1{path}")),
                None => http.push(format!("/v1{literal}")),
            }
        }
        (socket, http)
    }

    fn router(http: bool) -> Router {
        let shared = |writer| Shared::new("f".repeat(64).as_str(), Stop::default(), writer);
        if http {
            let gate = Gate {
                allow: guard::allowlists(7900, None, &[]),
                pairing_required: false,
            };
            crate::testing::on_an_empty_store(|writer| {
                crate::testing::connected(http_router(shared(writer), gate))
            })
        } else {
            crate::testing::on_an_empty_store(|writer| {
                crate::testing::connected(socket_router(shared(writer)))
            })
        }
    }

    /// How `path` answers with `%FF` for its id: the status and body, under the method that
    /// reaches the route (a wrong method is a bare 404).
    async fn answer(http: bool, path: &str) -> (u16, Value) {
        let mut found = (0, Value::Null);
        for method in [Method::GET, Method::POST] {
            let mut request = Request::builder()
                .method(method)
                .uri(path.replace("{id}", "%FF"))
                .header("content-type", "application/json");
            if http {
                request = request.header("host", HOST).header("origin", ORIGIN);
            }
            let response = router(http)
                .oneshot(request.body(Body::from("{}")).unwrap())
                .await
                .unwrap();
            let status = response.status().as_u16();
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            if status != 404 && status != 405 {
                return (status, body);
            }
            found = (status, body);
        }
        found
    }

    #[test]
    fn every_route_that_takes_an_id_answers_bad_utf8_in_it_with_the_json_error() {
        let (socket, http) = id_routes();
        assert!(socket.len() > 20 && http.len() > 20, "{socket:?} {http:?}");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut wrong = Vec::new();
        for (is_http, paths) in [(false, socket), (true, http)] {
            for path in paths {
                let (status, body) = runtime.block_on(answer(is_http, &path));
                if status != 400 || body["error"] != "invalid_request" {
                    wrong.push(format!("{path}: {status} {body}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn an_id_is_read_percent_decoded() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (status, body) = runtime.block_on(async {
            let request = Request::builder()
                .uri("/v1/tasks/task%5Fx")
                .body(Body::empty())
                .unwrap();
            let response = router(false).oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        });
        assert_eq!(
            (status, body["message"].as_str()),
            (404, Some("no task task_x"))
        );
    }
}
