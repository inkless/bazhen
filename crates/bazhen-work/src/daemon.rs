//! The daemon's `testing` parts, as this layer's tests take them: the socket's router, a layer's
//! routes mounted through it, serves them under `/v1` to the human.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use bazhen_daemon::layer::Routes;
use bazhen_daemon::testing::{Core, try_runtime};
use tower::ServiceExt as _;

#[test]
fn the_socket_router_serves_a_route_a_layer_mounts_through_it() {
    let core = Core::try_new("work-router").unwrap();
    let router =
        core.socket_router(Routes::default().both("/work/echo", get(|| async { "mounted" })));
    let runtime = try_runtime().unwrap();
    let request = Request::get("/v1/work/echo").body(Body::empty()).unwrap();
    let response = runtime.block_on(router.oneshot(request)).unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = runtime
        .block_on(axum::body::to_bytes(response.into_body(), 64))
        .unwrap();
    assert_eq!(&body[..], b"mounted");
}
