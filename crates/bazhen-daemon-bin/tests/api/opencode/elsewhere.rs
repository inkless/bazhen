//! Agents on the sessions of another computer's opencode: its server is a second real one, on a
//! home and a model of its own, which only the way a launcher's command names leads to.

use std::fs;
use std::path::PathBuf;

use bazhen_protocol::agents::{
    ActivityValue, AgentState, HarnessModelsResponse, LaunchAgentResponse, LaunchersResponse,
    RemoteSessionsResponse,
};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::{AttentionCloseReason, AttentionKind};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_chat::FakeChat;
use bazhen_testkit::far_server::{Far, Way};
use serde_json::{Value, json};

use super::{OPENCODE, asked, begin, closes, opens, prints, say, shown, unstarted};
use crate::support::{Daemon, Reply, Res, UP, terminal, wait_within};

/// What the foot of the screen shows for the other computer's own model, and for the launcher's.
const ITS_OWN: &str = "One Fake";
const LAUNCHERS: &str = "Two Fake";

/// A turn that is still running when a test is over.
const LONG: &str = "[[fake:slow:120000]] a long turn";

/// `fields` with `more` beside them.
fn with(mut fields: Value, more: Value) -> Value {
    if let (Some(fields), Value::Object(more)) = (fields.as_object_mut(), more) {
        fields.extend(more);
    }
    fields
}

/// A daemon with the launcher `devbox`, and the computer that leads to.
struct There {
    daemon: Daemon,
    far: Far,
    way: Way,
    /// This computer's own model, which nothing of an agent there may ask.
    here: FakeChat,
}

impl There {
    /// The other computer's opencode has the models `fake/one`, its own, and `fake/two`, the
    /// launcher's, and `more` in its settings.
    fn new(name: &str, more: Value) -> Res<Self> {
        let dir = std::env::temp_dir().join(format!("bz-far-{name}-{}", std::process::id()));
        fs::create_dir_all(dir.join(".config/opencode"))?;
        fs::create_dir_all(dir.join("project"))?;
        let model = FakeChat::start()?;
        let mut settings = with(model.opencode_settings(), more);
        let models = settings.pointer_mut("/provider/fake/models");
        let models = models.and_then(Value::as_object_mut).ok_or("no models")?;
        let one = models.get("one").cloned().ok_or("no model")?;
        models.insert("two".to_owned(), with(one, json!({ "name": "Two" })));
        fs::write(
            dir.join(".config/opencode/opencode.json"),
            settings.to_string(),
        )?;
        let far = Far::start(OPENCODE, dir, model)?;
        let way = Way::to(&far)?;
        let here = FakeChat::start()?;
        let mut daemon = unstarted(&here)?;
        let found = daemon.home.join("found");
        let says = json!({ "url": format!("http://{}", way.at), "box": "one" });
        fs::write(&found, says.to_string())?;
        daemon.write_config(&format!(
            "[launchers.devbox]\ntool = \"opencode\"\nlook = [\"cat\", {:?}]\n\
             connect = [\"mv\", {:?}, {:?}]\nremote = true\nmodel = \"fake/two\"\n",
            found.display().to_string(),
            daemon.home.join("closed").display().to_string(),
            found.display().to_string()
        ))?;
        daemon.restart()?;
        Ok(Self {
            daemon,
            far,
            way,
            here,
        })
    }

    fn digest(&self) -> Res<String> {
        let listed: LaunchersResponse = self
            .daemon
            .call("GET", "/v1/launchers", None::<&()>)?
            .json()?;
        let digest = listed.launchers.into_iter().find_map(|one| one.digest);
        Ok(digest.ok_or("the launcher can't be read")?)
    }

    /// What a person asks for who was shown the launcher's command.
    fn asks(&self, remote: &Value, more: Value) -> Res<Value> {
        let digest = self.digest()?;
        let fields = json!({ "launcher": "devbox", "launcherDigest": digest, "remote": remote });
        Ok(with(fields, more))
    }

    /// What a start asked for with `remote` and `more` is answered.
    fn answers(&self, key: &str, remote: &Value, more: Value) -> Res<Reply> {
        let cwd = self.daemon.work();
        let who = json!({ "harness": "opencode", "idempotencyKey": key, "cwd": cwd });
        let asked = with(self.asks(remote, more)?, who);
        self.daemon
            .call_within("POST", "/v1/agents", Some(&asked), UP)
    }

    /// An agent on the session `id` there, its screen ready.
    fn goes_on(&self, id: &str) -> Res<LaunchAgentResponse> {
        let fields = self.asks(&json!({ "session": id }), json!({}))?;
        self.up(id, fields, ITS_OWN)
    }

    /// An agent launched with `fields`, whose screen then shows `ready`.
    fn up(&self, key: &str, fields: Value, ready: &str) -> Res<LaunchAgentResponse> {
        let launched = begin(&self.daemon, key, fields)?;
        self.daemon.agent_running(launched.agent_id.as_str())?;
        self.daemon.agent_shows(&launched, ready)?;
        Ok(launched)
    }

    /// What a form is answered that asks for the models of `folder` there.
    fn models(&self, folder: &str) -> Res<Reply> {
        let digest = self.digest()?;
        let path = format!("/v1/launchers/devbox/models?folder={folder}&digest={digest}");
        self.daemon.call_within("GET", &path, None::<&()>, UP)
    }

    /// Each session there, with the agent on it.
    fn sessions(&self) -> Res<Vec<(String, Option<String>)>> {
        let path = format!("/v1/launchers/devbox/sessions?digest={}", self.digest()?);
        let listed: RemoteSessionsResponse = self
            .daemon
            .call_within("GET", &path, None::<&()>, UP)?
            .json()?;
        let held = |by: Option<AgentId>| by.map(|id| id.to_string());
        let mut all: Vec<_> = listed
            .sessions
            .into_iter()
            .map(|one| (one.id, held(one.held_by)))
            .collect();
        all.sort_unstable();
        Ok(all)
    }

    /// Whether a turn of the session `id` runs there.
    fn works_on(&self, id: &str) -> Res<bool> {
        let active = self.far.get("/api/session/active")?;
        Ok(active.pointer(&format!("/data/{id}")).is_some())
    }

    fn restarts(&self, agent: &str, key: &str) -> Res<u16> {
        let generation = self
            .daemon
            .shown_agent(agent)?
            .generation
            .unwrap_or_default();
        let fields = json!({ "generation": generation, "launcherDigest": self.digest()? });
        self.daemon.agent_verb(agent, "restart", key, fields)
    }

    fn project(&self) -> PathBuf {
        self.far.dir.join("project")
    }

    /// How many agents the daemon knows, ended ones too.
    fn agents(&self) -> Res<usize> {
        Ok(self.daemon.state()?.agents.len())
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn goes_on_with_a_session_there_that_no_second_agent_may_be_on() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("two", json!({})).unwrap();
    let run = || -> Res<_> {
        for id in ["ses_a", "ses_b", "ses_c"] {
            there.far.makes(id)?;
        }
        let (a, b) = (there.goes_on("ses_a")?, there.goes_on("ses_b")?);
        say(&there.daemon, &there.far.model, &a, "the words of a")?;
        say(&there.daemon, &there.far.model, &b, "the words of b")?;
        let refused = there.answers("third", &json!({ "session": "ses_a" }), json!({}))?;
        let ids = [&a, &b].map(|one| one.agent_id.to_string());
        Ok((ids, refused.status, there.agents()?, there.sessions()?))
    };
    let ([a, b], refused, agents, sessions) = shown(&there.daemon, run()).unwrap();
    assert_eq!((refused, agents), (409, 2));
    assert_eq!(
        sessions,
        [
            ("ses_a".to_owned(), Some(a)),
            ("ses_b".to_owned(), Some(b)),
            ("ses_c".to_owned(), None)
        ]
    );
    assert_eq!(
        asked(&there.far.model, &["the words of a", "the words of b"]),
        [""; 0]
    );
    assert_eq!(there.here.requests(), [""; 0]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_the_turn_there_running_when_it_is_restarted_and_when_it_is_closed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("turn", json!({})).unwrap();
    let run = || -> Res<_> {
        there.far.makes("ses_a")?;
        let launched = there.goes_on("ses_a")?;
        let agent = launched.agent_id.as_str();
        say(&there.daemon, &there.far.model, &launched, LONG)?;
        let before = there.daemon.agent_pid(agent)?;
        let restarted = there.restarts(agent, "again")?;
        wait_within("a new process", UP, || {
            Ok(there.daemon.agent_pid(agent).is_ok_and(|now| now != before))
        })?;
        there
            .daemon
            .doing_becomes(agent, ActivityValue::Working, UP)?;
        let mut works = vec![there.works_on("ses_a")?];
        let generation = there.daemon.shown_agent(agent)?.generation;
        let closed =
            there
                .daemon
                .agent_verb(agent, "close", "end", json!({ "generation": generation }))?;
        there.daemon.agent_becomes(agent, AgentState::Closed)?;
        works.push(there.works_on("ses_a")?);
        Ok((restarted, closed, works, there.sessions()?))
    };
    let (restarted, closed, works, sessions) = shown(&there.daemon, run()).unwrap();
    assert_eq!((restarted, closed, works), (200, 200, vec![true, true]));
    assert_eq!(sessions, [("ses_a".to_owned(), None)]);
    assert_eq!(asked(&there.far.model, &["a long turn"]).len(), 1);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn begins_one_on_the_launchers_model_or_the_one_it_is_told_and_on_none_that_isnt_there() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("model", json!({})).unwrap();
    let folder = json!({ "folder": there.project() });
    let run = || -> Res<_> {
        let launchers = there.up("two", there.asks(&folder, json!({}))?, LAUNCHERS)?;
        say(
            &there.daemon,
            &there.far.model,
            &launchers,
            "on the launcher's",
        )?;
        let told = there.asks(&folder, json!({ "model": "fake/one" }))?;
        let told = there.up("one", told, ITS_OWN)?;
        say(&there.daemon, &there.far.model, &told, "on the one told")?;
        let refused = there.answers("three", &folder, json!({ "model": "fake/three" }))?;
        let sessions = there.far.sessions()?.len();
        let offered = there
            .models(&there.project().display().to_string())?
            .json::<HarnessModelsResponse>()?;
        let offered: Vec<_> = offered.models.into_iter().map(|one| one.name).collect();
        let nowhere = there.models("/nowhere/at/all")?.status;
        Ok((
            refused.error()?.message,
            there.agents()?,
            sessions,
            offered,
            nowhere,
        ))
    };
    let (refused, agents, sessions, offered, nowhere) = shown(&there.daemon, run()).unwrap();
    let on = |words: &str, model: &str| {
        let model = format!("\"model\":\"{model}\"");
        !asked(&there.far.model, &[words, &model]).is_empty()
    };
    assert!(on("on the launcher's", "two") && on("on the one told", "one"));
    assert!(refused.contains("doesn't offer fake/three"), "{refused}");
    assert_eq!((agents, sessions), (2, 2));
    assert_eq!(offered, ["fake/one", "fake/two"]);
    assert_eq!(nowhere, 503);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_in_needs_you_what_it_asks_and_leaves_the_answer_to_its_own_screen() {
    bazhen_test_signal::require_sandbox().unwrap();
    let ask = json!({ "permission": { "bash": "ask" } });
    let there = There::new("asks", ask).unwrap();
    let run = || -> Res<_> {
        there.far.makes("ses_a")?;
        let launched = there.goes_on("ses_a")?;
        there.daemon.prompt(&launched, "[[fake:bash:touch made]]")?;
        let item = opens(&there.daemon, "It asks for permission")?;
        there.daemon.agent_shows(&launched, "Allow once")?;
        let made = there.project().join("made");
        let unasked = made.exists();
        let view = there
            .daemon
            .view(&terminal(&launched)?, AttachmentMode::Interactive)?;
        view.drive()?;
        view.type_text("\r")?;
        view.close();
        wait_within("the command allowed", UP, || Ok(made.exists()))?;
        let why = closes(&there.daemon, &item)?;
        Ok((item.kind, item.actions, unasked, why))
    };
    let (kind, actions, unasked, why) = shown(&there.daemon, run()).unwrap();
    assert_eq!((kind, unasked), (AttentionKind::Question, false));
    assert_eq!(actions, []);
    assert_eq!(why, Some(AttentionCloseReason::AnsweredInTui));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_question_that_offers_answers_to_its_own_screen() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("offers", json!({})).unwrap();
    let run = || -> Res<_> {
        there.far.makes("ses_a")?;
        let launched = there.goes_on("ses_a")?;
        there
            .daemon
            .prompt(&launched, "[[fake:question:Which way?]]")?;
        let item = opens(&there.daemon, "It asks you a question")?;
        there
            .daemon
            .agent_shows(&launched, "Type your own answer")?;
        let picked = json!({
            "idempotencyKey": "pick", "body": "No", "answers": [{ "picks": ["No"] }],
        });
        let reply = format!("/v1/attention/{}/reply", item.id);
        let refused = there.daemon.call("POST", &reply, Some(&picked))?.status;
        let view = there
            .daemon
            .view(&terminal(&launched)?, AttachmentMode::Interactive)?;
        view.drive()?;
        view.type_text("\r")?;
        view.close();
        let why = closes(&there.daemon, &item)?;
        prints(&there.far.model, "Yes")?;
        Ok((item.kind, item.actions, refused, why))
    };
    let (kind, actions, refused, why) = shown(&there.daemon, run()).unwrap();
    assert_eq!((kind, refused), (AttentionKind::Question, 409));
    assert_eq!(actions, []);
    assert_eq!(why, Some(AttentionCloseReason::AnsweredInTui));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_the_way_is_gone_and_restarted_meanwhile_joins_its_session_once_it_is_back() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("away", json!({})).unwrap();
    let run = || -> Res<_> {
        there.far.makes("ses_a")?;
        let launched = there.goes_on("ses_a")?;
        let agent = launched.agent_id.as_str();
        say(
            &there.daemon,
            &there.far.model,
            &launched,
            "the first words",
        )?;
        there.daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        there.way.cut();
        there
            .daemon
            .doing_becomes(agent, ActivityValue::Unknown, UP)?;
        let detail = there.daemon.shown_agent(agent)?.activity;
        let detail = detail.and_then(|activity| activity.detail);
        let before = there.daemon.agent_pid(agent)?;
        let restarted = there.restarts(agent, "again")?;
        wait_within("a new process", UP, || {
            Ok(there.daemon.agent_pid(agent).is_ok_and(|now| now != before))
        })?;
        there
            .daemon
            .doing_becomes(agent, ActivityValue::Unknown, UP)?;
        there.way.lead(&there.far);
        there.daemon.agent_shows(&launched, "the first words")?;
        say(
            &there.daemon,
            &there.far.model,
            &launched,
            "the second words",
        )?;
        Ok((detail, restarted))
    };
    let (detail, restarted) = shown(&there.daemon, run()).unwrap();
    assert!(detail.is_some_and(|why| !why.is_empty()));
    assert_eq!(restarted, 200);
    let both = ["the first words", "the second words"];
    assert_ne!(asked(&there.far.model, &both), [""; 0]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn opens_a_closed_way_for_a_person_alone_and_brings_the_agent_back() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("connect", json!({})).unwrap();
    let closed = there.daemon.home.join("closed");
    let connect = "/v1/launchers/devbox/connect";
    let run = || -> Res<_> {
        there.far.makes("ses_a")?;
        let launched = there.goes_on("ses_a")?;
        let agent = launched.agent_id.as_str();
        there.daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        fs::rename(there.daemon.home.join("found"), &closed)?;
        there.way.cut();
        there
            .daemon
            .doing_becomes(agent, ActivityValue::Unknown, UP)?;
        there.way.lead(&there.far);
        let digest = there.digest()?;
        let list = format!("/v1/launchers/devbox/sessions?digest={digest}");
        let refused = there.daemon.call_within("GET", &list, None::<&()>, UP)?;
        // Its status is a refusal's, which `json` takes for a failure.
        let refused: Value = serde_json::from_slice(&refused.body)?;
        let untouched = closed.exists();
        there
            .daemon
            .call("POST", connect, Some(&json!({ "digest": digest })))?;
        there.daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        let now: Value = there.daemon.call("GET", connect, None::<&()>)?.json()?;
        Ok((
            refused["error"].clone(),
            untouched,
            now,
            there.sessions()?.len(),
        ))
    };
    let (refused, untouched, now, sessions) = shown(&there.daemon, run()).unwrap();
    assert_eq!((refused, untouched), (json!("not_connected"), true));
    assert_eq!((now, sessions), (json!({ "state": "connected" }), 1));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn is_all_done_by_command_by_an_agent_in_auto_and_by_no_other() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("auto", json!({})).unwrap();
    let run = || -> Res<_> {
        there.far.makes("ses_a")?;
        let in_mode = |mode: &str| -> Res<String> {
            let fields = json!({ "idempotencyKey": mode, "permissionMode": mode });
            Ok(there.daemon.launch_agent_with(fields)?.agent_id.to_string())
        };
        let (auto, ask) = (in_mode("auto")?, in_mode("ask")?);
        let list = ["agents", "sessions", "devbox"];
        let launch = [
            "agents",
            "launch",
            "devbox",
            "--session",
            "ses_a",
            "--name",
            "there",
        ];
        let kept = [&list[..], &launch[..]]
            .iter()
            .map(|args| there.daemon.as_agent(&ask, args))
            .collect::<Res<Vec<_>>>()?;
        let mut did = Vec::new();
        for args in [
            &list[..],
            &launch[..],
            &list[..],
            &["agents", "restart", "there"],
            &["agents", "close", "there"],
        ] {
            did.push(there.daemon.as_agent(&auto, args)?);
        }
        Ok((kept, did))
    };
    let (kept, did) = shown(&there.daemon, run()).unwrap();
    for one in &kept {
        assert!(one.stderr.contains("only an agent in auto"), "{one:?}");
        assert_ne!(one.code, Some(0), "{one:?}");
    }
    assert!(did.iter().all(|one| one.code == Some(0)), "{did:?}");
    let listed: Vec<bool> = did
        .iter()
        .map(|one| one.stdout.contains("agent_"))
        .collect();
    assert_eq!(listed[..3], [false, true, true], "{did:?}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_no_task_and_no_message_and_leaves_nothing_of_them() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("plain", json!({})).unwrap();
    let run = || -> Res<_> {
        there.far.makes("ses_a")?;
        let launched = there.goes_on("ses_a")?;
        let create = ["tasks", "create", "--title", "t", "--brief", "b"];
        let through: [&[&str]; 3] = [
            &["--launch", "devbox"],
            &["--launcher", "devbox"],
            &["--launch", "opencode", "--launcher", "devbox"],
        ];
        let task: Vec<_> = through
            .iter()
            .map(|through| there.daemon.bazhen(&[&create[..], through].concat()))
            .collect::<Res<_>>()?;
        let words = [
            "agents",
            "send",
            launched.agent_id.as_str(),
            "the words sent",
        ];
        let sent = there.daemon.bazhen(&words)?;
        let state = there.daemon.state()?;
        Ok((task, sent, state.tasks.len(), state.agents.len()))
    };
    let (task, sent, tasks, agents) = shown(&there.daemon, run()).unwrap();
    assert!(
        task.iter()
            .all(|one| one.code != Some(0) && one.stderr.contains("can't be given a task")),
        "{task:?}"
    );
    assert_ne!(sent.code, Some(0), "{sent:?}");
    assert!(
        sent.stderr.contains("works on another computer"),
        "{sent:?}"
    );
    assert_eq!((tasks, agents), (0, 1));
}
