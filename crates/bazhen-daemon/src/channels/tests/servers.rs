//! Two servers of one harness, its own and a launcher's: what one says or does, and what becomes of
//! it, is never taken for the other's.

use super::*;

/// The agent on Codex's own server, on `STUB_SESSION`, and another, bob, on the server of
/// [`gateway`], on the thread `t-bob`.
fn on_two_servers() -> (Fixture, AgentId) {
    on_two_servers_with(Hooks::default())
}

/// The same, with `hooks`.
fn on_two_servers_with(hooks: Hooks) -> (Fixture, AgentId) {
    let f = fixture_serving(hooks, None, None, true);
    let bob = f.launched("k-2", "bob");
    f.set_on(
        &bob,
        "launcher = 'gateway', external_ref = json_set(external_ref, '$.id', 't-bob')",
    );
    (f, bob)
}

/// Applies `event` as the channel to `server` tells it.
fn heard_by(f: &Fixture, server: ServerId, event: Event) {
    let clocks = super::super::Clocks::new(server, f.tracker.clone(), f.stop.clone());
    runtime()
        .block_on(super::super::heard(&f.shared, &Arc::new(clocks), event))
        .unwrap();
}

/// The open items of `agent`, oldest first.
fn items_of(f: &Fixture, agent: &AgentId) -> Vec<String> {
    let reader = f.shared.store.reader().unwrap();
    let open = reader.reads().open_attention(agent.as_str()).unwrap();
    open.into_iter()
        .map(|item| item.id.as_str().to_owned())
        .collect()
}

/// `server` asks to approve `call` on `thread`.
fn asks(f: &Fixture, server: &ServerId, (thread, agent): (&str, &AgentId), call: &str) {
    let session = SessionKey(thread.to_owned());
    let told = vec![on_thread(thread, asked(call))];
    let routed = Some((&session, Some(agent)));
    runtime()
        .block_on(
            f.shared
                .hooks
                .channel(&f.shared, server, told, routed, None),
        )
        .unwrap();
}

/// Codex's own server and the launcher's, each with its agent picked up over its own socket; and
/// the listener of the launcher's, kept so that its channel finds it there when it connects again.
async fn both_up(f: &Fixture) -> (Server, Server, UnixListener) {
    let socket = f
        .gateway_home
        .join("app-server-control/app-server-control.sock");
    let through = UnixListener::bind(socket).unwrap();
    let (own, _) = f.picked_up().await;
    let mut other = f.handshaken_on(&through, &f.gateway_home).await;
    let resume = heard(&mut other).await;
    assert_eq!(resume["params"]["threadId"], "t-bob", "{resume}");
    let thread = json!({ "id": "t-bob", "status": { "type": "idle" } });
    let resumed = json!({ "id": resume["id"], "result": { "thread": thread } });
    say(&mut other, resumed).await;
    (own, other, through)
}

/// The same, each asking to approve a call under its request 7.
async fn both_asking(f: &Fixture, bob: &AgentId) -> (Server, Server, UnixListener) {
    let (mut own, mut other, through) = both_up(f).await;
    say(&mut own, approval(7, "call-1")).await;
    offering(f, &[json!(["allow", "deny"])]).await;
    let mut asking = approval(7, "call-2");
    asking["params"]["threadId"] = json!("t-bob");
    say(&mut other, asking).await;
    until("the other server's request opened an item", || {
        items_of(f, bob).len() == 1
    })
    .await;
    (own, other, through)
}

/// The next answer `server` gets; null when none comes, for the test's own assertion to fail on.
async fn answer_to(server: &mut Server) -> Value {
    tokio::time::timeout(SETTLES, heard(server))
        .await
        .unwrap_or_default()
}

/// The servers number their requests each on its own, so both have a request 7: settling one's
/// leaves the other's, whose answer goes to the server that asked it.
#[test]
fn settles_and_answers_the_request_of_the_server_it_came_from_though_both_number_it_alike() {
    let (f, bob) = on_two_servers();
    let (settled, answered, sent) = runtime().block_on(async {
        let (mut own, mut other, _through) = both_asking(&f, &bob).await;
        let resolved = json!({ "threadId": STUB_SESSION, "requestId": 7 });
        say(&mut own, notification("serverRequest/resolved", &resolved)).await;
        within_wait(SETTLES, || !f.closed().is_empty()).await;
        let settled = (f.items().len(), items_of(&f, &bob).len());
        let answered = decide(&f, &items_of(&f, &bob)[0], "answer-1", "allow").await;
        (settled, answered, answer_to(&mut other).await)
    });
    assert_eq!(
        (settled, answered, sent),
        ((0, 1), 200, decided(7, "accept"))
    );
}

/// An agent of the harness's own server notices nothing of a launcher's server going away: its
/// request stays open, and the human's answer reaches it.
#[test]
fn answers_an_agent_of_its_own_server_while_a_launchers_server_is_gone() {
    let (f, bob) = on_two_servers();
    let (answered, sent) = runtime().block_on(async {
        let (mut own, other, _through) = both_asking(&f, &bob).await;
        drop(other);
        offering(&f, &[json!(["allow", "deny"]), json!([])]).await;
        let answered = decide(&f, &f.items()[0], "answer-1", "allow").await;
        (answered, answer_to(&mut own).await)
    });
    assert_eq!(
        (answered, sent, f.closed()),
        (200, decided(7, "accept"), vec![])
    );
}

/// Each server numbers its patches on its own too.
#[test]
fn names_the_files_a_launchers_agent_asks_to_change_and_refuses_it_unanswered_on_its_server() {
    let (f, bob) = on_two_servers();
    super::denials::deny_after_30_minutes(&f);
    let sent = runtime().block_on(async {
        let (mut own, mut other, _through) = both_up(&f).await;
        for (server, thread, file) in [
            (&mut other, "t-bob", "/w/bobs"),
            (&mut own, STUB_SESSION, "/w/another"),
        ] {
            let changes = json!([{ "path": file, "kind": { "type": "add" }, "diff": "" }]);
            let item = json!({ "type": "fileChange", "id": "call-1", "changes": changes });
            let patch = json!({ "threadId": thread, "turnId": "t1", "item": item });
            say(server, notification("item/started", &patch)).await;
        }
        applied_so_far(&f, &mut own).await;
        let mut asking = approval(7, "call-1");
        asking["method"] = json!("item/fileChange/requestApproval");
        asking["params"]["threadId"] = json!("t-bob");
        say(&mut other, asking).await;
        within_wait(SETTLES, || !items_of(&f, &bob).is_empty()).await;
        let opened = f.of("attention.opened");
        let files = opened.iter().map(|item| &item["detail"]["files"]["names"]);
        assert_eq!(files.collect::<Vec<_>>(), [&json!(["/w/bobs"])]);
        tokio::time::pause();
        tokio::time::advance(Duration::from_mins(30)).await;
        tokio::time::resume();
        answer_to(&mut other).await
    });
    assert_eq!(
        (sent, f.closed()),
        (decided(7, "decline"), vec![json!("timed_out")])
    );
}

#[test]
fn hands_an_agents_mail_to_the_server_it_is_on() {
    let (mut f, bob) = on_two_servers();
    let queues = Arc::new(Queues::default());
    f.shared.push = Some(crate::mail::PushTo(Arc::clone(&queues) as Arc<_>));
    runtime().block_on(async {
        let _up = both_up(&f).await;
        mailed(&f, &bob).await;
        within_wait(SETTLES, || !queues.0.lock().unwrap().is_empty()).await;
    });
    let home = f.gateway_home.to_string_lossy();
    let pushed = queues.0.lock().unwrap();
    let there = pushed
        .iter()
        .map(|argv| argv.iter().any(|arg| arg.contains(home.as_ref())));
    assert_eq!(there.collect::<Vec<_>>(), [true]);
}

#[test]
fn has_only_the_server_an_ended_agent_was_on_let_go_of_its_thread() {
    let mut hooks = Hooks::default();
    hooks.releases = Arc::new(super::super::release::Releases::timed(LET_GO_AGAIN));
    let (f, bob) = on_two_servers_with(hooks);
    let (asked, kept) = runtime().block_on(async {
        let (mut own, mut other, _through) = both_up(&f).await;
        events_followed(&f);
        applied_so_far(&f, &mut own).await;
        exits(&f, &bob).await;
        (told(&mut other).await, quiet(&mut own).await)
    });
    assert_eq!((asked_of(&asked), kept), (let_go_of("t-bob"), true));
}

/// Two launchers' commands may give Codex one home, where both channels are to one server and each is told of every thread: only the channel of the server an agent is on speaks for it.
#[test]
fn takes_what_a_server_says_of_a_thread_only_for_an_agent_on_that_server() {
    let (f, bob) = on_two_servers();
    let opened = [ServerId::own(HarnessId::Codex), gateway()].map(|server| {
        runtime().block_on(async {
            let (on, _inbox, _server, _dir) = connection(&f).await;
            let mut asking = approval(7, "call-1");
            asking["params"]["threadId"] = json!("t-bob");
            let message = Inbound::Request {
                id: RequestId::Number(7.into()),
                method: asking["method"].as_str().unwrap().to_owned(),
                params: Some(asking["params"].clone()),
            };
            let clocks = super::super::Clocks::new(server, f.tracker.clone(), f.stop.clone());
            super::super::inbound(&f.shared, &Arc::new(clocks), message, on)
                .await
                .unwrap();
        });
        items_of(&f, &bob).len()
    });
    assert_eq!(opened, [0, 1]);
}

/// Before anything is recorded of the start, or asked of the harness's own server.
#[test]
fn refuses_a_start_through_a_launcher_whose_server_isnt_served_naming_it() {
    let f = fixture();
    let refused = runtime().block_on(async {
        let _listener = f.started();
        let agents = f.shared.agents.as_ref().unwrap();
        agents.channel(&gateway()).map(|channel| channel.is_some())
    });
    assert_eq!(
        refused,
        Err(AgentError::Unsupported(
            "this environment cannot run codex through gateway".to_owned()
        ))
    );
}

#[test]
fn stales_only_what_the_server_that_went_had_asked() {
    let (f, bob) = on_two_servers();
    let own = ServerId::own(HarnessId::Codex);
    asks(&f, &own, (STUB_SESSION, &f.agent), "call-1");
    asks(&f, &gateway(), ("t-bob", &bob), "call-1");
    heard_by(&f, gateway(), Event::Disconnected(vec![]));
    heard_by(&f, own, Event::Connected(vec![]));
    let before = (f.items().len(), items_of(&f, &bob).len());
    heard_by(&f, gateway(), Event::Connected(vec![]));
    assert_eq!(
        (before, (f.items().len(), items_of(&f, &bob).len())),
        ((1, 1), (1, 0))
    );
}

/// An agent in the middle of a turn is still watched when another server goes, and no longer once
/// its own does.
#[test]
fn stops_watching_for_quiet_only_the_agents_of_the_server_that_went() {
    let quiet_once_gone = |server: ServerId| {
        let (f, _bob) = on_two_servers();
        let turn =
            json!({ "threadId": STUB_SESSION, "turn": { "id": "u-1", "status": "inProgress" } });
        runtime().block_on(async {
            let (on, _inbox, _server, _dir) = connection(&f).await;
            let message = Inbound::Notification {
                method: "turn/started".to_owned(),
                params: Some(turn),
            };
            super::super::inbound(&f.shared, &f.clocks(), message, on)
                .await
                .unwrap();
        });
        heard_by(&f, server, Event::Disconnected(vec![]));
        runtime().block_on(crate::hooks::quiet::look_now(&f.shared));
        f.items().len()
    };
    assert_eq!(
        [
            quiet_once_gone(gateway()),
            quiet_once_gone(ServerId::own(HarnessId::Codex))
        ],
        [1, 0]
    );
}

/// Each server may be signed in to an account of its own.
#[test]
fn gives_an_accounts_limits_only_to_the_agents_of_the_server_that_told_them() {
    let (f, bob) = on_two_servers();
    let limits = |used_percent| {
        vec![UsageLimit {
            window: "codex.primary".to_owned(),
            used_percent,
            resets_at: None,
        }]
    };
    for (server, used) in [(ServerId::own(HarnessId::Codex), 12.0), (gateway(), 90.0)] {
        let update = Keyed {
            key: Key::Account,
            gate: Gate::None,
            fact: Observed::AccountLimits(limits(used)),
        };
        runtime()
            .block_on(
                f.shared
                    .hooks
                    .channel(&f.shared, &server, vec![update], None, None),
            )
            .unwrap();
    }
    assert_eq!(
        [f.limits_of(&f.agent), f.limits_of(&bob)],
        [Some(limits(12.0)), Some(limits(90.0))]
    );
}

/// The version recorded is the harness's, which a launcher's command may run another of.
#[test]
fn records_no_version_a_launchers_server_answers_on() {
    let (f, _bob) = on_two_servers();
    for (server, version) in [
        (gateway(), "9.9.9"),
        (ServerId::own(HarnessId::Codex), "1.2.3"),
    ] {
        heard_by(&f, server, Event::Version(Some(version.to_owned())));
    }
    let recorded = f.of("environment.harness_version");
    let recorded: Vec<_> = recorded.iter().map(|v| v["version"].clone()).collect();
    assert_eq!(recorded, [json!("1.2.3")]);
}
