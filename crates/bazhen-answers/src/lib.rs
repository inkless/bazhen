//! How a request is answered that is refused or fails: the protocol's error body. And what a route reads
//! of a request before it answers: a header, and the id in its path.
//!
//! It never knows who calls or what is asked: no caller, no route and no database. `CRATE_DEPS` in
//! `standards/crates.toml` holds it to that.

use axum::extract::rejection::RawPathParamsRejection;
use axum::extract::{FromRequestParts, RawPathParams};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use bazhen_protocol::daemon::{ErrorCode, ErrorResponse, FieldRefused};

/// The protocol's error shape, made in this one place.
pub fn fail(status: StatusCode, error: ErrorCode, message: &str) -> Response {
    let body = ErrorResponse {
        error,
        message: message.to_owned(),
        busy: None,
        fields: None,
        closing: None,
    };
    (status, axum::Json(body)).into_response()
}

/// [`fail`] for each of `fields` that is wrong.
pub fn fail_fields(status: StatusCode, error: ErrorCode, fields: Vec<FieldRefused>) -> Response {
    let each: Vec<String> = fields
        .iter()
        .map(|FieldRefused { field, message }| format!("{field}: {message}"))
        .collect();
    let body = ErrorResponse {
        error,
        message: each.join("; "),
        busy: None,
        fields: Some(fields),
        closing: None,
    };
    (status, axum::Json(body)).into_response()
}

/// A 503 that asks the caller to try again in a second, for `reason`: its process changed while it
/// was read, or wasn't read in time, or its agent's start isn't recorded yet, and soon it may be.
pub fn retry_soon(reason: &str) -> Response {
    let mut response = fail(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::Unavailable,
        reason,
    );
    response
        .headers_mut()
        .insert("retry-after", axum::http::HeaderValue::from_static("1"));
    response
}

/// What a failure no route expects answers: the error is logged, and the client told nothing of
/// it, as Hono answers one.
pub fn internal(err: &dyn std::fmt::Display) -> Response {
    tracing::error!("bazhen: {err}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response()
}

/// A header as Node gave it to the TypeScript daemon: every line of it joined with ", ", each
/// byte read as latin1. A value that isn't ASCII is still there, and a line ahead of a proxy's
/// doesn't hide it.
pub fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    let mut lines = headers.get_all(name).iter().peekable();
    lines.peek()?;
    let latin1 = lines.map(|line| {
        line.as_bytes()
            .iter()
            .map(|&b| char::from(b))
            .collect::<String>()
    });
    Some(latin1.collect::<Vec<_>>().join(", "))
}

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

/// Why a request that only a paired device may make is refused: it came from none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("only a paired device can do this: pair this browser first")]
pub struct NotPaired;

impl IntoResponse for NotPaired {
    fn into_response(self) -> Response {
        fail(
            StatusCode::FORBIDDEN,
            ErrorCode::Forbidden,
            &self.to_string(),
        )
    }
}
