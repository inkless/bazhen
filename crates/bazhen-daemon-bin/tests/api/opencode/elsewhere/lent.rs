//! What the agents there do with the tools Bazhen lends them, and the messages they get.

use std::fs;
use std::time::Duration;

use bazhen_protocol::agents::{ActivityValue, AgentState, LaunchAgentResponse};
use bazhen_protocol::mail::MessageSender;
use bazhen_testkit::fake_chat::FakeChat;
use bazhen_testkit::far_server::Far;
use serde_json::{Value, json};

use super::{There, far, says};
use crate::opencode::{READY, asked, printed, prints, reads, shown};
use crate::support::{Res, UP, wait_within};

/// What a call is answered that comes from no agent's session.
const STRANGER: &str = "not one of Bazhen's agents";

/// Longer than the longest pause before the tools are lent again.
const AGAIN: Duration = Duration::from_secs(60);

/// JavaScript that sends `text` to `to`, and gives back `<text>: ` and what it was told, after
/// `FAILED ` where that is a failure.
fn sending(to: &str, text: &str) -> String {
    format!(
        "try {{ return \"{text}: \" + await tools.bazhen.send({{ to: \"{to}\", text: \"{text}\" }}) }} \
         catch (e) {{ return \"FAILED {text}: \" + e }}"
    )
}

/// Has the session `id` of `far` run `code`, asked of its server itself.
fn runs(far: &Far, id: &str, kind: &str, code: &str) -> Res<()> {
    let asks = json!({ "text": format!("[[fake:{kind}:{code}]]"), "delivery": "steer" });
    far.call("POST", &format!("/api/session/{id}/prompt"), &asks)
        .map(drop)
}

/// Whether Bazhen has words among the instructions of the session `id`.
fn told(far: &Far, id: &str) -> Res<bool> {
    let entries = format!("/api/experimental/session/{id}/instructions/entries");
    Ok(far.get(&entries)?.to_string().contains("Bazhen runs you"))
}

impl There {
    /// An agent in `project` on the session `id`, which is new there, once it is lent its tools.
    fn lent(&self, id: &str, project: &Value) -> Res<LaunchAgentResponse> {
        self.far.makes(id)?;
        let session = json!({ "session": id });
        let fields = self.asks(&session, json!({ "project": project }))?;
        let launched = self.up(id, fields, READY)?;
        wait_within("the words on the tools", UP, || told(&self.far, id))?;
        Ok(launched)
    }

    /// Every message to `agent`: who sent it, and its words.
    fn got(&self, agent: &LaunchAgentResponse) -> Res<Vec<(String, String)>> {
        let mailed = self.daemon.mailed(agent.agent_id.as_str())?.into_iter();
        Ok(mailed
            .filter(|one| one.to == agent.agent_id)
            .map(|one| {
                let by = match one.sender {
                    MessageSender::Agent { agent_id } => agent_id.to_string(),
                    _ => "another".to_owned(),
                };
                (by, one.text)
            })
            .collect())
    }

    /// Has the session `id` send `text` again and again until it is told that it was sent.
    fn sends_at_last(&self, id: &str, to: &str, text: &str) -> Res<()> {
        let mut tries = 0;
        wait_within("a message sent again", AGAIN, || {
            tries += 1;
            let words = format!("{text} {tries}");
            runs(&self.far, id, "execute", &sending(to, &words))?;
            let model = &self.far.model;
            let told = prints(model, &format!("{words}: "))?;
            Ok(told.contains(&format!("{words}: Sent to")))
        })
    }
}

fn messages(of: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |(by, text): &(&str, &str)| ((*by).to_owned(), (*text).to_owned());
    of.iter().map(owned).collect()
}

/// How often the last request to `model` says `text`.
fn said(model: &FakeChat, text: &str) -> usize {
    let last = asked(model, &[text]).pop();
    last.map_or(0, |request| request.matches(text).count())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn sends_as_the_agent_whose_session_called_and_for_no_other_session_there() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("callers", json!({})).unwrap();
    let run = || -> Res<_> {
        there.daemon.make_work_project("one")?;
        there.way.drop_folders();
        let (a, b) = (
            there.lent("ses_a", &json!("one"))?,
            there.lent("ses_b", &json!("one"))?,
        );
        let (to_a, to_b) = (a.agent_id.as_str(), b.agent_id.as_str());
        let far = &there.far;
        runs(far, "ses_a", "execute", &sending(to_b, "from a"))?;
        runs(far, "ses_b", "execute", &sending(to_a, "from b"))?;
        reads(&far.model, "from a")?;
        reads(&far.model, "from b")?;
        runs(far, "ses_a", "subagent", &sending(to_b, "from below"))?;
        reads(&far.model, "from below")?;

        let fork = far.call("POST", "/api/session/ses_a/fork", &json!({}))?;
        let fork = fork.pointer("/data/id").and_then(Value::as_str);
        let fork = fork.ok_or("no fork")?.to_owned();
        far.makes("ses_c")?;
        let mut strangers = 0;
        for id in [fork.as_str(), "ses_c"] {
            let before = printed(&far.model).len();
            runs(far, id, "execute", &sending(to_b, "from a stranger"))?;
            wait_within("a stranger answered", UP, || {
                let all = printed(&far.model);
                Ok(all.iter().skip(before).any(|one| one.contains(STRANGER)))
            })?;
            strangers += 1;
        }
        let ids = [&a, &b].map(|one| one.agent_id.to_string());
        Ok((ids, there.got(&a)?, there.got(&b)?, strangers))
    };
    let ([a, b], to_a, to_b, strangers) = shown(&there.daemon, run()).unwrap();
    assert_eq!(to_a, messages(&[(&b, "from b")]));
    assert_eq!(to_b, messages(&[(&a, "from a"), (&a, "from below")]));
    assert_eq!(strangers, 2);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn sends_nothing_past_its_project_nor_once_its_agent_is_closed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("bounds", json!({})).unwrap();
    let run = || -> Res<_> {
        there.daemon.make_work_project("one")?;
        let (a, b) = (
            there.lent("ses_a", &json!("one"))?,
            there.lent("ses_b", &json!("one"))?,
        );
        let c = there.lent("ses_c", &json!({ "none": true }))?;
        let (far, model) = (&there.far, &there.far.model);
        runs(
            far,
            "ses_a",
            "execute",
            &sending(c.agent_id.as_str(), "past it"),
        )?;
        prints(model, "your project has no agent")?;
        runs(
            far,
            "ses_c",
            "execute",
            &sending(a.agent_id.as_str(), "from none"),
        )?;
        prints(model, "belongs to no project")?;
        let entries = far.get("/api/experimental/session/ses_c/instructions/entries")?;
        let is_told_of_it = entries.to_string().contains("tools.bazhen");

        let agent = a.agent_id.as_str();
        let generation = there.daemon.shown_agent(agent)?.generation;
        let end = json!({ "generation": generation });
        there.daemon.agent_verb(agent, "close", "end", end)?;
        there.daemon.agent_becomes(agent, AgentState::Closed)?;
        wait_within("the words taken away", UP, || Ok(!told(far, "ses_a")?))?;
        let late = sending(b.agent_id.as_str(), "too late");
        runs(far, "ses_a", "execute", &late)?;
        prints(model, STRANGER)?;
        let got = [there.got(&a)?, there.got(&b)?, there.got(&c)?];
        Ok((got, is_told_of_it))
    };
    let got = shown(&there.daemon, run()).unwrap();
    assert_eq!(got, ([const { Vec::new() }; 3], false));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_when_a_send_may_be_lost_with_the_way_and_sends_again_once_it_is_back() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("cut", json!({})).unwrap();
    let run = || -> Res<_> {
        there.daemon.make_work_project("one")?;
        let (_a, b) = (
            there.lent("ses_a", &json!("one"))?,
            there.lent("ses_b", &json!("one"))?,
        );
        let (far, to) = (&there.far, b.agent_id.as_str());
        // Said, and not yet heard here.
        there.way.silent(true);
        runs(far, "ses_a", "execute", &sending(to, "in between"))?;
        wait_within("the call asked for", UP, || {
            Ok(!asked(&far.model, &["in between"]).is_empty())
        })?;
        std::thread::sleep(Duration::from_secs(1));
        there.way.cut();
        there.way.silent(false);
        let lost = prints(&far.model, "FAILED in between")?;
        // While no tool is lent.
        runs(far, "ses_a", "execute", &sending(to, "before"))?;
        prints(&far.model, "FAILED before")?;
        let kept = there.got(&b)?.len();
        there.way.lead(far);
        there.sends_at_last("ses_a", to, "after")?;
        // Heard here, and cut before or after the answer.
        runs(far, "ses_a", "execute", &sending(to, "heard"))?;
        wait_within("the message here", UP, || {
            Ok(there.got(&b)?.iter().any(|(_, text)| text == "heard"))
        })?;
        there.way.cut();
        there.way.lead(far);
        there.sends_at_last("ses_a", to, "later")?;
        let heard = there.got(&b)?;
        let heard = heard.iter().filter(|(_, text)| text == "heard").count();
        reads(&far.model, "heard")?;
        Ok((lost, kept, heard))
    };
    let (lost, kept, heard) = shown(&there.daemon, run()).unwrap();
    assert!(lost.contains("Connection closed"), "{lost}");
    assert_eq!((kept, heard), (0, 1));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gets_the_messages_sent_while_the_way_was_away_and_sends_after_a_restart_of_the_daemon() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut there = There::new("mail", json!({})).unwrap();
    let mut run = || -> Res<_> {
        there.daemon.make_work_project("one")?;
        let (a, b) = (
            there.lent("ses_a", &json!("one"))?,
            there.lent("ses_b", &json!("one"))?,
        );
        let (agent, to) = (a.agent_id.as_str(), b.agent_id.as_str());
        there
            .daemon
            .mail(agent, "first", "sent while it is there")?;
        reads(&there.far.model, "sent while it is there")?;
        there.daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        there.way.cut();
        let unknown = ActivityValue::Unknown;
        there.daemon.doing_becomes(agent, unknown, UP)?;
        there.daemon.mail(agent, "away", "sent while it was away")?;
        there.way.lead(&there.far);
        reads(&there.far.model, "sent while it was away")?;
        there.sends_at_last("ses_a", to, "before the restart")?;

        there.daemon.crash()?;
        there.daemon.restart()?;
        let before = there.got(&b)?.len();
        wait_within("a message sent after the restart", AGAIN, || {
            let words = sending(to, "after the restart");
            runs(&there.far, "ses_a", "execute", &words)?;
            std::thread::sleep(Duration::from_secs(1));
            Ok(there.got(&b)?.len() > before)
        })?;
        there.daemon.mail(agent, "last", "sent after it")?;
        reads(&there.far.model, "sent after it")
    };
    let ran = run();
    assert_eq!(shown(&there.daemon, ran).unwrap(), 1);
    assert_eq!(said(&there.far.model, "sent while it was away"), 1);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lends_nothing_to_another_server_behind_the_same_port() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("ours", json!({})).unwrap();
    let other = far("other", json!({})).unwrap();
    let run = || -> Res<_> {
        there.daemon.make_work_project("one")?;
        let (a, b) = (
            there.lent("ses_a", &json!("one"))?,
            there.lent("ses_b", &json!("one"))?,
        );
        let (agent, to) = (a.agent_id.as_str(), b.agent_id.as_str());
        let found = there.daemon.home.join("found");
        other.makes("ses_x")?;
        fs::write(&found, says(&there.way, "two"))?;
        there.way.cut();
        there.way.lead(&other);
        let unknown = ActivityValue::Unknown;
        there.daemon.doing_becomes(agent, unknown, UP)?;
        // Longer than the longest pause between two tries.
        for n in 0..12 {
            let words = sending(to, &format!("from there {n}"));
            runs(&other, "ses_x", "execute", &words)?;
            std::thread::sleep(Duration::from_secs(1));
        }
        prints(&other.model, "FAILED from there 11")?;
        let kept = there.got(&b)?.len();
        fs::write(&found, says(&there.way, "one"))?;
        there.way.cut();
        there.way.lead(&there.far);
        there.sends_at_last("ses_a", to, "from here")?;
        let refused = printed(&other.model);
        let words = told(&other, "ses_x")?;
        Ok((kept, words, refused))
    };
    let (kept, words, refused) = shown(&there.daemon, run()).unwrap();
    assert_eq!((kept, words), (0, false));
    assert!(
        refused.iter().all(|one| !one.contains("Bazhen's")),
        "{refused:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_no_tools_from_one_agent_for_another_whose_folder_the_way_drops() {
    bazhen_test_signal::require_sandbox().unwrap();
    let there = There::new("folders", json!({})).unwrap();
    let run = || -> Res<_> {
        there.daemon.make_work_project("one")?;
        let far = &there.far;
        let folder = far.dir.join("another");
        fs::create_dir(&folder)?;
        let other =
            json!({ "id": "ses_b", "title": "title of b", "location": { "directory": folder } });
        far.call("POST", "/api/session", &other)?;
        there.way.drop_folders();
        there.lent("ses_a", &json!("one"))?;
        let fields = there.asks(&json!({ "session": "ses_b" }), json!({ "project": "one" }))?;
        // The way drops the folder its models are asked for in, too, so none shows.
        let b = there.up("b", fields, "title of b")?;
        let to = b.agent_id.as_str();
        // Over the longest pause between two tries.
        for n in 0..12 {
            let words = format!("while b is there {n}");
            runs(far, "ses_a", "execute", &sending(to, &words))?;
            prints(&far.model, &format!("{words}: Sent to"))?;
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok((
            told(far, "ses_a")?,
            told(far, "ses_b")?,
            there.got(&b)?.len(),
        ))
    };
    let told = shown(&there.daemon, run()).unwrap();
    assert_eq!(told, (true, false, 12));
}
