//! The daemon's `testing` parts, as this layer's tests take them: the socket's router, a layer's
//! routes mounted through it, serves them under `/v1` to the human; and the daemon with two agents
//! running queues the human's mail for the agent it names.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use bazhen_daemon::config::LaunchLimits;
use bazhen_daemon::layer::Routes;
use bazhen_daemon::testing::{Core, Daemon, pull, try_runtime};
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

#[test]
fn the_daemon_queues_the_humans_mail_for_the_agent_it_names() {
    let daemon = Daemon::try_with(pull(), LaunchLimits::default(), 100, &[]).unwrap();
    let (status, _) = daemon.try_send(None, &daemon.to, "k", "hello").unwrap();
    let queued: Vec<_> = daemon
        .try_mail()
        .unwrap()
        .into_iter()
        .map(|(kind, payload)| {
            let field = |key: &str| payload[key].as_str().map(str::to_owned);
            (kind, field("agentId"), field("body"))
        })
        .collect();
    assert_eq!(
        (status, queued),
        (
            200,
            vec![(
                "mailbox.queued".to_owned(),
                Some(daemon.to.as_str().to_owned()),
                Some("hello".to_owned())
            )]
        )
    );
}
