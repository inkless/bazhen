//! An agent on a server elsewhere: its start, what it is said to be doing, and the look first.

use bazhen_opencode::{Ask, Join, Looked, Model};
use bazhen_protocol::agents::RemoteWork;

use super::*;
use crate::Launcher;

fn elsewhere() -> LaunchRequest {
    LaunchRequest {
        name: Some("fixer".to_owned()),
        launcher: Some(Launcher {
            name: "devbox".to_owned(),
            command: vec!["devbox".to_owned(), "where".to_owned()],
            connect: Some(vec!["devbox".to_owned(), "up".to_owned()]),
            files: "/files".to_owned(),
        }),
        remote: Some(RemoteWork {
            folder: "/work/app".to_owned(),
            on: Some("a".to_owned()),
            session: None,
        }),
        ..asked()
    }
}

/// What `spec`'s starter is to join, and the session it is known to be on.
fn join_of(spec: LaunchSpec) -> (Join, Option<String>) {
    let [program, command, word, join] = spec.argv.as_slice() else {
        panic!("not the starter's join: {:?}", spec.argv);
    };
    assert_eq!(
        [program, command, word],
        ["/opt/bazhen", "opencode", "join"]
    );
    let session = spec.session.map(|session| session.id);
    (serde_json::from_str(join).unwrap(), session)
}

#[test]
fn joins_the_server_its_launcher_finds_on_a_new_session_whose_id_is_not_known_yet() {
    let request = LaunchRequest {
        model: ModelName::parse("maker/big"),
        effort: Effort::parse("high"),
        ..elsewhere()
    };
    let (join, session) = join_of(ready(harness().launch(&request, None)).unwrap());
    let wanted = Join {
        program: "opencode".to_owned(),
        launcher: "devbox".to_owned(),
        server: vec!["devbox".to_owned(), "where".to_owned()],
        connects: true,
        on: Some("a".to_owned()),
        session: None,
        folder: Some("/work/app".to_owned()),
        title: "fixer".to_owned(),
        model: Model::parse("maker/big"),
        effort: Some("high".to_owned()),
        hook: Some("'/run/bazhen hook'".to_owned()),
    };
    assert_eq!((join, session), (wanted, None));
}

#[test]
fn joins_the_session_its_launch_picked_and_starts_again_on_the_one_it_is_on() {
    let mut request = elsewhere();
    if let Some(work) = &mut request.remote {
        work.session = Some("ses_picked".to_owned());
    }
    let (join, session) = join_of(ready(harness().launch(&request, None)).unwrap());
    let picked = Some("ses_picked".to_owned());
    assert_eq!((&join.session, &session), (&picked, &picked));
    let bound = ExternalRef {
        environment_id: EnvironmentId::parse("env_01900000000070008000000000000001").unwrap(),
        kind: ExternalRefKind::OpencodeSession,
        id: "ses_now".to_owned(),
    };
    let harness = harness();
    let again = harness.resume(&request, &bound, None).unwrap();
    let (join, session) = join_of(ready(again).unwrap());
    let now = Some("ses_now".to_owned());
    assert_eq!((join.session, session), (now.clone(), now));
}

#[test]
fn refuses_in_words_a_mode_an_effort_alone_and_a_start_no_launcher_finds() {
    let mode = LaunchRequest {
        permission_mode: Some(PermissionMode::Plan),
        ..elsewhere()
    };
    let effort = LaunchRequest {
        effort: Effort::parse("high"),
        ..elsewhere()
    };
    let lone = LaunchRequest {
        launcher: None,
        ..elsewhere()
    };
    let words = [
        (mode, "no permission mode"),
        (effort, "the model too"),
        (lone, "no launcher"),
    ];
    for (request, said) in words {
        let refused = ready(harness().launch(&request, None)).unwrap_err();
        assert!(
            matches!(&refused, LaunchError::Refused(why) if why.contains(said)),
            "{said}: {refused:?}"
        );
    }
}

#[test]
fn says_why_the_server_is_not_reached_and_nothing_of_what_the_agent_does_there() {
    let state = json!({
        "session_id": "ses_one", "active": ["ses_one"], "permissions": ["per_1"], "forms": [],
        "away": "the connection ended",
    });
    let mut away = HarnessActivity::of(ActivityValue::Unknown);
    away.detail = Some("the connection ended".to_owned());
    assert_eq!(
        read("State", &state).observed,
        owned([Observed::Activity(away)])
    );
}

/// The facts of `State` for an agent whose session is `bound`, on this computer or `elsewhere`.
fn of_state(bound: Option<&str>, elsewhere: bool) -> Vec<Observed> {
    let state = json!({ "session_id": "ses_one", "active": [], "permissions": [], "forms": [] });
    let (agent, state) = (AgentId::parse(AGENT).unwrap(), state.to_string());
    let bound = bound.map(|id| SessionRef {
        kind: ExternalRefKind::OpencodeSession,
        id: id.to_owned(),
    });
    let report = Report::Hook {
        event: "State",
        payload: state.as_bytes(),
    };
    let context = IngestContext {
        agent: Some(&agent),
        session: bound.as_ref(),
        elsewhere,
        ..IngestContext::default()
    };
    let told = harness().ingest(report, &context).observed;
    told.into_iter().map(|keyed| keyed.fact).collect()
}

#[test]
fn takes_the_state_of_one_elsewhere_on_no_session_yet_for_its_start_and_of_no_other() {
    let ready = Observed::Ready {
        sign: ReadySign::OpencodeStarter,
    };
    let started = Observed::SessionStarted { compacted: false };
    let idle = || Observed::Activity(HarnessActivity::of(ActivityValue::Idle));
    let nothing = || Observed::AskedOnScreen(Vec::new());
    let nowhere = || Observed::SeenAt(None);
    assert_eq!(
        of_state(None, true),
        [ready, started, idle(), nothing(), nowhere()],
        "its start was lost"
    );
    assert_eq!(
        of_state(Some("ses_one"), true),
        [idle(), nothing(), nowhere()]
    );
    assert_eq!(of_state(None, false), [idle()]);
}

#[test]
fn tells_of_the_first_twenty_requests_of_one_elsewhere_however_many_its_server_says() {
    let ids = |of: &str, count: usize| (0..count).map(|n| format!("{of}_{n}")).collect::<Vec<_>>();
    let state = json!({ "permissions": ids("per", 19), "forms": ids("frm", 5_000) }).to_string();
    let state = Js::parse(state.as_bytes()).unwrap();
    let Some(Observed::AskedOnScreen(asked)) = asks_on_screen(&state, true) else {
        panic!("nothing asked");
    };
    let last = asked.last().map(|(key, _)| key.key.as_str());
    assert_eq!((asked.len(), last), (20, Some("frm_0")));
}

fn answers(code: Option<i32>, stdout: &str, stderr: &str) -> Answers {
    Answers {
        answer: Ok(Output {
            code,
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
        }),
        asked: Mutex::default(),
    }
}

pub(super) fn ask() -> Ask {
    Ask {
        server: vec!["devbox".to_owned(), "where".to_owned()],
        search: Some("fix".to_owned()),
        session: None,
        models: true,
        folder: None,
    }
}

#[test]
fn looks_through_the_starter_for_no_longer_than_it_may_take() {
    let found = Looked {
        on: Some("a".to_owned()),
        sessions: Vec::new(),
        session: None,
        repositories: vec!["/work/app".to_owned()],
        models: None,
    };
    let runs = answers(
        Some(0),
        &serde_json::to_string(&found).unwrap(),
        "connecting\n",
    );
    assert_eq!(ready(harness().look(&ask(), &runs)), Ok(found));
    let runs = runs.asked.into_inner().unwrap();
    let [(argv, within)] = runs.as_slice() else {
        panic!("one look is one run: {runs:?}");
    };
    let [program, command, word, asked] = argv.as_slice() else {
        panic!("not the starter's look: {argv:?}");
    };
    assert_eq!(
        [program, command, word],
        ["/opt/bazhen", "opencode", "look"]
    );
    assert_eq!(serde_json::from_str::<Ask>(asked).unwrap(), ask());
    assert_eq!(*within, Duration::from_secs(20));
}

#[test]
fn opens_the_way_through_the_starter_for_ten_minutes_at_most_and_says_why_it_failed() {
    let up = ["devbox".to_owned(), "up".to_owned()];
    let runs = answers(Some(0), "", "starting the box\n");
    assert_eq!(ready(harness().connect(&up, &runs)), Ok(()));
    let asked = runs.asked.into_inner().unwrap();
    let argv = ["/opt/bazhen", "opencode", "connect", r#"["devbox","up"]"#];
    assert_eq!(
        asked,
        [(argv.map(str::to_owned).to_vec(), Duration::from_mins(10))]
    );
    let runs = answers(
        Some(1),
        "",
        "starting the box\nits command said: no box\n\n",
    );
    assert_eq!(
        ready(harness().connect(&up, &runs)),
        Err(LaunchError::Unavailable(
            "its command said: no box".to_owned()
        ))
    );
}

#[test]
fn says_the_last_thing_a_look_that_failed_said() {
    let said = |runs: &Answers| match ready(harness().look(&ask(), runs)) {
        Err(LaunchError::Unavailable(why)) => why,
        other => panic!("not unavailable: {other:?}"),
    };
    let connecting = "connecting\nsign in first: devbox login\n\n";
    assert_eq!(
        said(&answers(Some(1), "", connecting)),
        "sign in first: devbox login"
    );
    let reached = answers(Some(10), "", "connecting\nthere is no folder /x there\n");
    assert_eq!(
        ready(harness().look(&ask(), &reached)),
        Err(LaunchError::Refused(
            "there is no folder /x there".to_owned()
        ))
    );
    assert_eq!(said(&answers(Some(3), "", " \n")), "it exited with 3");
    assert_eq!(said(&answers(None, "", "")), "a signal ended it");
    let garbled = said(&answers(Some(0), "{}", ""));
    assert!(
        garbled.starts_with("what it found can't be read"),
        "{garbled}"
    );
}
