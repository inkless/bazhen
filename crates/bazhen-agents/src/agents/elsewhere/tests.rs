use std::convert::Infallible;

use bazhen_harness::Harnesses;
use bazhen_protocol::agents::{
    ExternalRefKind, HarnessId, LaunchAgentResponse, LaunchInstructions, RemoteStart,
};
use bazhen_store::AgentLaunch;

use super::*;
use crate::agents::tests::{
    ASK_THEM, Fixture, MISSING, RESTART_IT, START_IT, Setup, no_claude, request, setup_with,
};
use crate::agents::{Given, Refusal, unnamed};
use crate::agents_testing::runtime;
use crate::agents_testing::stub_harness::{StubHarness, pull};
use crate::launchers::Launchers;
use crate::promised::Worktree;

const COMMAND: [&str; 2] = ["devbox", "connect"];

pub(crate) fn devbox() -> Launchers {
    Launchers::one("devbox", HarnessId::Opencode, &COMMAND).remote(Some("maker/big"))
}

fn digest() -> Option<String> {
    devbox().elsewhere(&name()).ok().map(|found| found.digest)
}

fn name() -> LauncherName {
    LauncherName::parse("devbox").unwrap()
}

/// A person's launch through `devbox`, having been shown it.
pub(crate) fn through_devbox(key: &str) -> LaunchAgentRequest {
    LaunchAgentRequest {
        harness: HarnessId::Opencode,
        launcher: Some(name()),
        launcher_digest: digest(),
        ..request(key)
    }
}

fn on_session(key: &str, id: &str) -> LaunchAgentRequest {
    LaunchAgentRequest {
        remote: Some(RemoteStart {
            folder: None,
            session: Some(id.to_owned()),
        }),
        ..through_devbox(key)
    }
}

fn seen(id: &str) -> Seen {
    Seen {
        id: id.to_owned(),
        title: "Fix the login".to_owned(),
        folder: "/work/app/web".to_owned(),
        updated: 1_796_117_400_000,
        working: true,
    }
}

/// What a look finds: two sessions, `ses_1` that was asked for, in one repository, and two models.
pub(crate) fn found_there() -> Looked {
    let offers = |name: &str, efforts: &[&str]| Offered {
        name: name.to_owned(),
        efforts: efforts.iter().map(|&effort| effort.to_owned()).collect(),
    };
    Looked {
        on: Some("a".to_owned()),
        sessions: vec![seen("ses_1"), seen("ses_2")],
        session: Some(seen("ses_1")),
        repositories: vec!["/work/app".to_owned()],
        models: Some(vec![
            offers("maker/big", &["low", "high"]),
            offers("maker/small", &[]),
        ]),
    }
}

/// Agents on `stub`, which is opencode, and on Claude Code, `devbox` in their `config.toml`.
pub(crate) fn beside_devbox(stub: &StubHarness) -> Fixture {
    beside(devbox(), stub)
}

fn beside(launchers: Launchers, stub: &StubHarness) -> Fixture {
    setup_with(Setup {
        harnesses: Harnesses::new(vec![
            (HarnessId::ClaudeCode, Box::new(StubHarness::new(pull()))),
            (
                HarnessId::Opencode,
                Box::new(stub.clone().binding(ExternalRefKind::OpencodeSession)),
            ),
        ]),
        launchers,
        shorten_at: Some(400_000),
        ..Setup::default()
    })
}

pub(crate) fn finding(finds: Looked) -> StubHarness {
    StubHarness::new(pull())
        .resuming()
        .held_alone()
        .finding(Ok(finds))
}

fn launch_of(f: &Fixture, launched: &LaunchAgentResponse) -> AgentLaunch {
    let reader = f.store.reader().unwrap();
    let launch = reader.reads().agent_launch(launched.agent_id.as_str());
    launch.unwrap().unwrap()
}

#[test]
fn starts_where_the_look_found_its_one_repository_and_records_that_it_works_there() {
    let stub = finding(found_there());
    let f = beside_devbox(&stub);
    let launched = runtime().block_on(f.launch(through_devbox("k-1"))).unwrap();
    let work = RemoteWork {
        folder: "/work/app".to_owned(),
        on: Some("a".to_owned()),
        session: None,
    };
    let recorded = launch_of(&f, &launched);
    let model = ModelName::parse("maker/big");
    assert_eq!(
        (
            recorded.remote,
            recorded.cwd == f.home,
            recorded.project.as_str(),
            recorded.name.as_deref(),
            recorded.model,
            recorded.compact_window_tokens,
            recorded.permission_mode,
        ),
        (
            Some(work.clone()),
            true,
            "",
            Some("app-agent-1"),
            model.clone(),
            None,
            None,
        )
    );
    let all = stub.launches.lock().unwrap();
    let asked = all.last().unwrap();
    assert_eq!(
        (&asked.remote, &asked.model, &asked.instructions),
        (&Some(work), &model, &None)
    );
    let command = asked.launcher.as_ref().unwrap();
    assert_eq!(
        (command.name.as_str(), command.command.as_slice()),
        ("devbox", COMMAND.map(str::to_owned).as_slice())
    );
    let looks = stub.looks.lock().unwrap();
    let wanted = Ask {
        server: COMMAND.map(str::to_owned).to_vec(),
        search: None,
        session: None,
        models: true,
        folder: None,
    };
    assert_eq!(looks.as_slice(), [wanted]);
}

#[test]
fn a_new_session_there_starts_at_the_launcher_s_effort_and_one_gone_on_with_at_its_own() {
    let stub = finding(found_there());
    let f = setup_with(Setup {
        harnesses: Harnesses::new(vec![(
            HarnessId::Opencode,
            Box::new(stub.clone().binding(ExternalRefKind::OpencodeSession)),
        )]),
        launchers: devbox().on(Some("maker/big"), Some("high")),
        ..Setup::default()
    });
    let on = [through_devbox("k-1"), on_session("k-2", "ses_1")].map(|asked| {
        let answer = runtime().block_on(f.launch(asked)).unwrap();
        (answer.model, answer.effort)
    });
    let own = (ModelName::parse("maker/big"), Effort::parse("high"));
    assert_eq!(on, [own, (None, None)]);
}

#[test]
fn goes_on_with_a_session_there_in_its_own_folder_and_on_its_own_model() {
    let stub = finding(found_there());
    let f = beside_devbox(&stub);
    let launched = runtime()
        .block_on(f.launch(on_session("k-1", "ses_1")))
        .unwrap();
    let recorded = launch_of(&f, &launched);
    let work = RemoteWork {
        folder: "/work/app/web".to_owned(),
        on: Some("a".to_owned()),
        session: Some("ses_1".to_owned()),
    };
    assert_eq!((recorded.remote, recorded.model), (Some(work), None));
    let session = recorded
        .external_ref
        .map(|session| (session.kind, session.id));
    let on = (ExternalRefKind::OpencodeSession, "ses_1".to_owned());
    assert_eq!(session, Some(on));
}

/// What `by`, or a person for none, is answered who lists the sessions of `devbox`.
fn listed(
    f: &Fixture,
    by: Option<&AgentId>,
    listing: Listing,
) -> Result<RemoteSessionsResponse, AgentError> {
    runtime().block_on(f.agents.remote_sessions(&name(), by, listing))
}

/// What a launch `req` is refused with where a look finds `finds`, nothing having been recorded.
fn refused(finds: Result<Looked, LaunchError>, req: LaunchAgentRequest) -> AgentError {
    let stub = StubHarness::new(pull())
        .pairing_efforts("name the model too")
        .finding(finds);
    let f = beside_devbox(&stub);
    let before = f.types();
    let refused = runtime().block_on(f.launch(req)).unwrap_err();
    assert_eq!(f.types(), before, "nothing recorded: {refused}");
    assert!(stub.launches.lock().unwrap().is_empty());
    refused
}

fn in_folder(folder: &str) -> RemoteStart {
    RemoteStart {
        folder: Some(folder.to_owned()),
        session: None,
    }
}

#[test]
fn refuses_before_it_looks_what_only_the_settings_there_or_a_new_session_decide() {
    let past = bazhen_protocol::names::PastSessionId::parse("4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b");
    let new = || through_devbox("k-1");
    let on = || on_session("k-1", "ses_1");
    let both = RemoteStart {
        folder: Some("/work".to_owned()),
        session: Some("ses_1".to_owned()),
    };
    let asked = [
        (
            LaunchAgentRequest {
                permission_mode: Some(PermissionMode::Plan),
                ..new()
            },
            "no permission mode",
        ),
        (
            LaunchAgentRequest {
                compact_window_tokens: Some(200_000),
                ..new()
            },
            "no size to shorten",
        ),
        (
            LaunchAgentRequest {
                session: past,
                ..new()
            },
            "not with a past one here",
        ),
        (
            LaunchAgentRequest {
                remote: Some(both),
                ..new()
            },
            "name one or the other",
        ),
        (
            LaunchAgentRequest {
                remote: Some(in_folder("/work/a\nb")),
                ..new()
            },
            "one plain line",
        ),
        (
            LaunchAgentRequest {
                model: ModelName::parse("maker/big"),
                ..on()
            },
            "that session's own model",
        ),
        (
            LaunchAgentRequest {
                effort: Effort::parse("high"),
                ..on()
            },
            "that session's own model",
        ),
    ];
    for (req, words) in asked {
        // It would say so itself, had it looked.
        let nobody = LaunchError::Unavailable("nobody answers".to_owned());
        let refused = refused(Err(nobody), req);
        assert!(
            matches!(&refused, AgentError::Invalid(why) if why.contains(words)),
            "{words}: {refused:?}"
        );
    }
}

#[test]
fn says_in_words_what_is_not_there_to_start_on() {
    let new = || through_devbox("k-1");
    let repositories = |all: &[&str]| Looked {
        repositories: all.iter().map(|&one| one.to_owned()).collect(),
        ..found_there()
    };
    let asked = [
        (
            repositories(&["/a", "/b"]),
            new(),
            "with --dir: its sessions are in /a, /b",
        ),
        (
            repositories(&[]),
            new(),
            "with --dir: no session there is in a repository yet",
        ),
        (
            found_there(),
            LaunchAgentRequest {
                model: ModelName::parse("maker/none"),
                ..new()
            },
            "doesn't offer maker/none; it offers maker/big, maker/small",
        ),
        (
            found_there(),
            LaunchAgentRequest {
                effort: Effort::parse("max"),
                ..new()
            },
            "offers maker/big at low, high, not max",
        ),
        (
            found_there(),
            LaunchAgentRequest {
                model: ModelName::parse("maker/small"),
                effort: Effort::parse("high"),
                ..new()
            },
            "offers maker/small with no choice of effort",
        ),
        (
            Looked {
                models: Some(Vec::new()),
                ..found_there()
            },
            new(),
            "offers no models, so not maker/big",
        ),
    ];
    for (finds, req, words) in asked {
        let refused = refused(Ok(finds), req);
        assert!(
            matches!(&refused, AgentError::Invalid(why) if why.ends_with(words)),
            "{words}: {refused:?}"
        );
    }
    let gone = Looked {
        session: None,
        ..found_there()
    };
    let refused_gone = refused(Ok(gone), on_session("k-1", "ses_9"));
    assert!(
        matches!(&refused_gone, AgentError::NoSession(why) if why.contains("has no session ses_9")),
        "{refused_gone:?}"
    );
    let unavailable = |error: LaunchError| match refused(Err(error), new()) {
        AgentError::Unavailable(why) => why,
        other => panic!("not unavailable: {other:?}"),
    };
    let said = "its command said: sign in first: devbox login";
    assert_eq!(
        unavailable(LaunchError::Unavailable(said.to_owned())),
        "couldn't reach devbox. Its command said: sign in first: devbox login"
    );
    let nowhere = LaunchError::Refused("there is no folder /x there".to_owned());
    assert_eq!(
        unavailable(nowhere),
        "reached devbox, but there is no folder /x there"
    );
}

/// Nothing was reached, and nothing there is to blame.
#[test]
fn tells_who_looks_without_a_program_of_bazhens_what_is_missing_and_an_agent_to_ask() {
    let missing = LaunchError::Missing(MISSING.to_owned());
    let stub = StubHarness::new(pull()).finding(Err(missing));
    let f = beside_devbox(&stub);
    let by = started_in(&f, Some(PermissionMode::Auto));
    let shown = Listing {
        search: None,
        digest: digest(),
    };
    let said = [(None, shown), (Some(&by), Listing::default())]
        .map(|(by, listing)| listed(&f, by, listing).unwrap_err().to_string());
    let read = said.each_ref().map(|said| {
        (
            said.starts_with(MISSING),
            [START_IT, ASK_THEM].map(|end| said.ends_with(end)),
        )
    });
    assert_eq!(
        read,
        [(true, [true, false]), (true, [false, true])],
        "{said:?}"
    );
}

#[test]
fn takes_the_folder_it_is_given_whatever_repositories_there_are() {
    let stub = finding(Looked {
        repositories: Vec::new(),
        ..found_there()
    });
    let f = beside_devbox(&stub);
    let req = LaunchAgentRequest {
        remote: Some(in_folder("/work/other")),
        ..through_devbox("k-1")
    };
    let launched = runtime().block_on(f.launch(req)).unwrap();
    let folder = launch_of(&f, &launched).remote.map(|work| work.folder);
    assert_eq!(folder.as_deref(), Some("/work/other"));
    let looks = stub.looks.lock().unwrap();
    let asked = looks.last().and_then(|ask| ask.folder.as_deref());
    assert_eq!(asked, Some("/work/other"), "it has to be there");
}

#[test]
fn gives_a_session_to_one_of_two_launches_at_once_and_names_it_to_the_other() {
    let f = beside_devbox(&finding(found_there()));
    let (one, two) = runtime().block_on(async {
        tokio::join!(
            f.launch(on_session("k-1", "ses_1")),
            f.launch(on_session("k-2", "ses_1")),
        )
    });
    let (on, refused) = match (one, two) {
        (Ok(on), Err(refused)) | (Err(refused), Ok(on)) => (on.agent_id, refused),
        both => panic!("one is on it, the other refused: {both:?}"),
    };
    let words = format!("session ses_1 is {on}'s: go on in that agent, or close it first");
    assert_eq!(refused, AgentError::SessionTaken(words));
    let listed = listed(&f, None, Listing::default()).unwrap();
    let held: Vec<(&str, Option<&AgentId>)> = listed
        .sessions
        .iter()
        .map(|session| (session.id.as_str(), session.held_by.as_ref()))
        .collect();
    assert_eq!(held, [("ses_1", Some(&on)), ("ses_2", None)]);
    let first = &listed.sessions[0];
    assert_eq!(
        (
            first.folder.as_str(),
            first.updated_at.as_str(),
            first.working
        ),
        ("/work/app/web", "2026-12-01T09:30:00.000Z", true)
    );
    assert_eq!(
        (listed.on.as_deref(), listed.repositories),
        (Some("a"), vec!["/work/app".to_owned()])
    );
}

#[test]
fn runs_the_command_for_a_person_only_as_they_were_shown_it() {
    let stub = finding(found_there());
    let f = beside_devbox(&stub);
    let unseen = LaunchAgentRequest {
        launcher_digest: None,
        ..through_devbox("k-1")
    };
    let listing = Listing {
        search: Some("login".to_owned()),
        digest: digest(),
    };
    let started = runtime().block_on(f.launch(unseen)).err();
    let seen = listed(&f, None, Listing::default()).err();
    for refused in [started, seen] {
        assert!(
            matches!(refused, Some(AgentError::LauncherChanged(_))),
            "{refused:?}"
        );
    }
    assert!(
        stub.looks.lock().unwrap().is_empty(),
        "its command has not run"
    );
    let shown = listed(&f, None, listing);
    assert!(shown.is_ok(), "{shown:?}");
    let looks = stub.looks.lock().unwrap();
    let searched = looks.last().and_then(|ask| ask.search.as_deref());
    assert_eq!(searched, Some("login"));
}

/// An agent on this computer, beside `devbox`, launched in `mode`.
fn started_in(f: &Fixture, mode: Option<PermissionMode>) -> AgentId {
    let req = LaunchAgentRequest {
        permission_mode: mode,
        ..request(&format!("by-{mode:?}"))
    };
    runtime().block_on(f.launch(req)).unwrap().agent_id
}

#[test]
fn only_an_agent_in_auto_lists_and_starts_sessions_there() {
    let unshown = |key: &str| LaunchAgentRequest {
        launcher_digest: None,
        ..through_devbox(key)
    };
    for (mode, words) in [
        (None, "was started in no permission mode"),
        (Some(PermissionMode::Ask), "runs in permission mode ask"),
        (
            Some(PermissionMode::AcceptEdits),
            "runs in permission mode acceptEdits",
        ),
    ] {
        let stub = finding(found_there());
        let f = beside_devbox(&stub);
        let by = started_in(&f, mode);
        let started = runtime().block_on(f.agents.launch_by(&unshown("k-1"), &by));
        let seen = listed(&f, Some(&by), Listing::default());
        let words = AgentError::Invalid(format!(
            "{by} {words}, and only an agent in auto may list or start sessions on another computer"
        ));
        assert_eq!(
            (started.err(), seen.err()),
            (Some(words.clone()), Some(words))
        );
        assert!(stub.looks.lock().unwrap().is_empty(), "nothing has run");
    }
    let f = beside_devbox(&finding(found_there()));
    let by = started_in(&f, Some(PermissionMode::Auto));
    let started = runtime().block_on(f.agents.launch_by(&unshown("k-2"), &by));
    let seen = listed(&f, Some(&by), Listing::default());
    assert!(seen.is_ok(), "{seen:?}");
    let recorded = launch_of(&f, &started.unwrap());
    assert_eq!(
        (recorded.permission_mode, recorded.remote.is_some()),
        (None, true)
    );
}

#[test]
fn tells_an_agent_that_starts_one_there_without_opencode_here_to_ask_the_person() {
    let (_bin, env) = no_claude();
    let found = Launchers::one("devbox", HarnessId::Opencode, &["wrapper"]).remote(None);
    let f = beside(found.on_path(), &finding(found_there()));
    let by = started_in(&f, Some(PermissionMode::Auto));
    f.agents.in_force().launchers.look_in(&env);
    let refused = [None, Some(&by)].map(|by| {
        let req = through_devbox("k-2");
        let started = f.agents.launch_as(&req, by);
        runtime().block_on(started).unwrap_err().to_string()
    });
    let ends = |end: &str| refused.each_ref().map(|said| said.ends_with(end));
    assert_eq!(
        [ends(RESTART_IT), ends(ASK_THEM)],
        [[true, false], [false, true]],
        "{refused:?}"
    );
}

#[test]
fn refuses_a_task_or_a_preset_there_and_a_place_there_for_one_that_works_here() {
    let stub = finding(found_there());
    let f = beside_devbox(&stub);
    let given = Given {
        prompt: "Keep the notes short.".into(),
        labels: std::collections::BTreeMap::new(),
        by_person: true,
        worktree: Worktree::Folder,
    };
    let nothing = |_: &bazhen_store::Writer<'_>, _: &AgentId| Ok::<(), Infallible>(());
    let before = f.types();
    let req = through_devbox("k-1");
    let launch = f.agents.launch_given(&req, given, None, unnamed(nothing));
    let refused = match runtime().block_on(launch) {
        Err(Refusal::Agent(err)) => err,
        Err(Refusal::Also(never)) => match never {},
        Ok(launched) => panic!("launched: {:?}", launched.answer),
    };
    assert!(
        matches!(&refused, AgentError::Invalid(why)
            if why.ends_with("bazhen agents launch devbox starts one with neither")),
        "{refused:?}"
    );
    let here = LaunchAgentRequest {
        launcher: None,
        launcher_digest: None,
        instructions: Some(LaunchInstructions::None),
        remote: Some(in_folder("/work")),
        ..through_devbox("k-2")
    };
    let refused = runtime().block_on(f.launch(here)).unwrap_err();
    assert!(
        matches!(&refused, AgentError::Invalid(why) if why.starts_with("only a launcher")),
        "{refused:?}"
    );
    assert_eq!(f.types(), before, "nothing recorded");
    assert!(stub.looks.lock().unwrap().is_empty(), "nothing has run");
}

#[test]
fn lists_the_models_of_a_folder_there_with_the_efforts_each_takes_once_a_person_was_shown_it() {
    let mut there = found_there();
    let models = there.models.get_or_insert_default();
    models.push(Offered {
        name: String::new(),
        efforts: Vec::new(),
    });
    let stub = finding(there);
    let f = beside_devbox(&stub);
    let launcher = name();
    let asked = |shown: Option<&str>| {
        let models = f
            .agents
            .remote_models(&launcher, "/work/app".to_owned(), shown);
        runtime().block_on(models)
    };
    let refused = asked(None).unwrap_err();
    assert!(
        matches!(refused, AgentError::LauncherChanged(_)),
        "{refused:?}"
    );
    assert_eq!(stub.looks.lock().unwrap().len(), 0, "its command ran");
    let listed = asked(digest().as_deref()).unwrap();
    let listed: Vec<_> = listed
        .iter()
        .map(|one| {
            let efforts: Vec<_> = one.efforts.iter().map(Effort::as_str).collect();
            (one.id.as_str(), efforts)
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("maker/big", vec!["low", "high"]),
            ("maker/small", Vec::new())
        ]
    );
    let looks = stub.looks.lock().unwrap();
    let [look] = looks.as_slice() else {
        panic!("not one look: {looks:?}");
    };
    assert_eq!(
        (look.models, look.folder.as_deref()),
        (true, Some("/work/app"))
    );
}

#[test]
fn lists_nothing_through_a_launcher_whose_agents_work_here() {
    let f = crate::agents::tests::behind_gateway(&StubHarness::new(pull()));
    let gateway = LauncherName::parse("gateway").unwrap();
    let list = f.agents.remote_sessions(&gateway, None, Listing::default());
    let refused = runtime().block_on(list).unwrap_err();
    let words = "the launcher gateway starts agents on this computer: bazhen agents sessions \
                 claude-code lists their past sessions";
    assert_eq!(refused, AgentError::Invalid(words.to_owned()));
}

const CONNECT: [&str; 2] = ["devbox", "up"];

/// `devbox` with a command that opens the way there, which `stub` runs.
fn beside_one_that_connects(stub: &StubHarness) -> (Fixture, String) {
    let launchers = || devbox().connecting(&CONNECT);
    let digest = launchers().elsewhere(&name()).unwrap().digest;
    (beside(launchers(), stub), digest)
}

fn stands(state: ConnectState, for_seconds: Option<u64>, why: Option<&str>) -> LauncherConnection {
    LauncherConnection {
        state,
        for_seconds,
        why: why.map(str::to_owned),
    }
}

/// How the way stands once it is no longer being opened.
async fn settled(f: &Fixture) -> LauncherConnection {
    loop {
        let now = f.agents.connection(&name()).unwrap();
        if now.state != ConnectState::Connecting {
            return now;
        }
        tokio::task::yield_now().await;
    }
}

#[test]
fn opens_the_way_once_for_two_who_ask_at_once_and_says_how_it_ended() {
    let stub = StubHarness::new(pull());
    let (f, digest) = beside_one_that_connects(&stub);
    let runs = || stub.connects.lock().unwrap().clone();
    let command = CONNECT.map(str::to_owned).to_vec();
    runtime().block_on(async {
        let connecting = || stands(ConnectState::Connecting, Some(0), None);
        assert_eq!(
            f.agents.connection(&name()).unwrap(),
            stands(ConnectState::None, None, None)
        );
        let end = stub.opening();
        for _ in 0..2 {
            let now = f.agents.connect(&name(), &digest).await;
            assert_eq!(now.unwrap(), connecting());
        }
        end.send(Err(LaunchError::Unavailable(
            "its command said: no box is free".to_owned(),
        )))
        .unwrap();
        let why = "Its command said: no box is free";
        assert_eq!(
            settled(&f).await,
            stands(ConnectState::Failed, None, Some(why))
        );
        assert_eq!(runs().len(), 1);
        let now = f.agents.connect(&name(), &digest).await;
        assert_eq!(now.unwrap(), connecting());
        assert_eq!(
            settled(&f).await,
            stands(ConnectState::Connected, None, None)
        );
        assert_eq!(runs(), [command.clone(), command]);
    });
}

#[test]
fn opens_no_way_unasked_and_says_who_can_have_it_opened() {
    let stub = StubHarness::new(pull());
    let (f, digest) = beside_one_that_connects(&stub);
    let by = started_in(&f, Some(PermissionMode::Auto));
    let shown = Some(digest.clone());
    let launch = LaunchAgentRequest {
        launcher_digest: shown.clone(),
        ..through_devbox("k-1")
    };
    runtime().block_on(async {
        let listing = || Listing {
            search: None,
            digest: shown.clone(),
        };
        let list = async |by| f.agents.remote_sessions(&name(), by, listing()).await.err();
        let person = "devbox isn't connected. Nobody answers";
        let agent = "devbox isn't connected. Connecting it may start its computer, so a person does \
                     that: ask them to press Connect where they start an agent through devbox, or \
                     to run bazhen agents connect devbox. Nobody answers";
        let said = |words: &str| Some(AgentError::NotConnected(words.to_owned()));
        let asked = name();
        let models = f.agents.remote_models(&asked, "/work/app".to_owned(), shown.as_deref());
        assert_eq!(
            [
                list(None).await,
                models.await.err(),
                f.launch(launch).await.err(),
                list(Some(&by)).await,
            ],
            [said(person), said(person), said(person), said(agent)]
        );
        assert!(stub.connects.lock().unwrap().is_empty(), "it connected");
        let _end = stub.opening();
        f.agents.connect(&name(), &digest).await.unwrap();
        let connecting =
            said("devbox is connecting, for 0 s. Try again once it is connected");
        assert_eq!(
            [list(None).await, list(Some(&by)).await],
            [connecting.clone(), connecting]
        );
    });
}

#[test]
fn opens_no_way_for_one_who_was_shown_another_launcher_or_where_none_is_named() {
    let stub = StubHarness::new(pull());
    let (f, _) = beside_one_that_connects(&stub);
    let before = digest().unwrap();
    let changed = runtime().block_on(f.agents.connect(&name(), &before));
    assert!(
        matches!(&changed, Err(AgentError::LauncherChanged(why))
            if why.contains("` now, and `devbox up` to connect, which")),
        "{changed:?}"
    );
    let f = beside_devbox(&stub);
    let none = runtime().block_on(f.agents.connect(&name(), &before));
    assert!(
        matches!(&none, Err(AgentError::Invalid(why)) if why.contains("no connect")),
        "{none:?}"
    );
    assert!(stub.connects.lock().unwrap().is_empty(), "it connected");
}
