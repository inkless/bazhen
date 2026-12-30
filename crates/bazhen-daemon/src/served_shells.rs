//! Tests of shells and their terminals that need what stands above them: the routes, the views, the
//! agents, or the daemon's socket.

mod integrated;

/// Shells on a fake runtime.
mod faked {
    use std::sync::Arc;

    use bazhen_protocol::ids::TerminalId;
    use bazhen_protocol::shells::TuiTheme::Light;

    use crate::agents::tests::{request, stubbed};
    use crate::stream::holder::recorded;
    use crate::testing::runtime;
    use crate::testing::shells::{choosing, integration, lost_shell, setup, setup_with};
    use crate::testing::stub_harness::{StubHarness, pull};

    const LINE: &str = r#"echo "$HOME" 'a  b' TOKEN=s3cret"#;

    /// What `response` answered, as JSON.
    async fn answered(response: axum::response::Response) -> serde_json::Value {
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    #[test]
    fn shows_a_lost_shell_s_line_to_the_human_and_never_to_an_agent_by_the_state_or_a_wait() {
        let h = setup_with(100, Some(integration()));
        runtime().block_on(async {
            let (lost, _) = lost_shell(&h, Some(LINE)).await;
            let mut shared = crate::routes::Shared::new(
                &"f".repeat(64),
                crate::routes::Stop::default(),
                h.store.clone(),
            );
            shared.shells = Some(Arc::clone(&h.shells));
            let agent =
                bazhen_protocol::ids::AgentId::parse("agent_01a2163cb40d7443b57a1c9332a0ea64");
            let caller = |agent: &Option<bazhen_protocol::ids::AgentId>| {
                Some(axum::Extension(crate::callers::Caller(agent.clone())))
            };
            let wait = serde_json::json!({
                "condition": { "on": "shell", "shellId": lost, "until": "ended" },
                "timeoutMs": 0,
            })
            .to_string();
            let mut seen = Vec::new();
            for asking in [None, agent] {
                let state =
                    crate::routes::state(axum::extract::State(shared.clone()), caller(&asking))
                        .await;
                seen.push(answered(state).await["shells"][0]["lastCommand"].clone());
                let waited = crate::waits::condition::wait(
                    axum::extract::State(shared.clone()),
                    axum::Extension(crate::waits::On::Socket),
                    caller(&asking),
                    None,
                    None,
                    axum::body::Bytes::from(wait.clone()),
                )
                .await;
                seen.push(answered(waited).await["shell"]["lastCommand"].clone());
            }
            let null = serde_json::Value::Null;
            assert_eq!(
                seen,
                [
                    serde_json::json!(LINE),
                    serde_json::json!(LINE),
                    null.clone(),
                    null
                ]
            );
        });
    }

    #[test]
    fn has_the_views_show_the_theme_chosen_with_no_shell_to_draw() {
        let nudge = crate::nudge::Nudge::default();
        let h = setup(100);
        let shells = Arc::new(h.again(None).nudging(nudge.clone()));
        runtime().block_on(async {
            shells.choose_theme(&choosing("t", Light)).await.unwrap();
            let reader = h.store.reader().unwrap();
            let inputs = crate::views::Inputs::bare(h.store.kinds());
            let shown = crate::views::built(&reader, "theme", &inputs, &serde_json::json!({}));
            let expected = serde_json::json!({
                "fields": { "theme": "light", "look": "light", "colours": "bazhen" }, "lists": {}
            });
            assert_eq!(serde_json::to_value(shown.unwrap()).unwrap(), expected);
            assert!(nudge.was_nudged());
        });
    }

    #[test]
    fn finds_an_agents_terminal_where_its_runtime_keeps_it_as_it_does_a_shells() {
        let f = stubbed(&StubHarness::new(pull()));
        let launched = runtime().block_on(f.launch(request("k-1"))).unwrap();
        let terminal = launched.terminal_id.clone().unwrap();
        let row = f
            .store
            .reader()
            .unwrap()
            .reads()
            .runtime_row(terminal.as_str())
            .unwrap()
            .unwrap();
        let missing = TerminalId::parse("term_0190a1b2c3d47abc8def0123456789a1").unwrap();
        assert_eq!(
            runtime().block_on(async {
                (
                    recorded(&f.store, &terminal).await.unwrap(),
                    recorded(&f.store, &missing).await.unwrap(),
                )
            }),
            (Some((row.runtime, row.locator.unwrap())), None)
        );
    }
}
