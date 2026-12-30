//! The automatic approver by the user's own rules, as a paired phone switches it on.

use std::fs;

use bazhen_protocol::agents::ActivityValue;
use bazhen_protocol::approver::SwitchApproverRequest;
use bazhen_protocol::views::ViewResponse;
use bazhen_testkit::fake_anthropic::FakeAnthropic;

use crate::support::{Daemon, Res, UP, wait_within};

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn claude_code_answers_by_the_users_rules_from_the_switch_on_until_the_switch_off() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let env = [("ANTHROPIC_BASE_URL", model.url())];
    let daemon = Daemon::configured_with(&env, "").unwrap();
    let run = || -> Res<_> {
        let rules = daemon.home.join("config/prompts");
        fs::create_dir_all(&rules)?;
        fs::write(
            rules.join("approver.md"),
            "[[fake:says:yes\nit is a test]]\n",
        )?;
        let by = || -> Res<_> {
            let read: ViewResponse = daemon
                .call("GET", "/v1/views/needs_you", None::<&()>)?
                .json()?;
            Ok(read.body.fields().get("approverBy").cloned())
        };
        let asks_the_human = |agent: &str, id: &str| -> Res<_> {
            daemon.mail(agent, id, &format!("[[fake:bash:touch {id}]]"))?;
            let item = daemon.open_item_for(&format!("touch {id}"))?;
            daemon.answer(&item, &format!("allow-{id}"), "allow")?;
            wait_within("the command the human allowed", UP, || {
                Ok(daemon.has_file(id))
            })?;
            // The stand-in model runs no command from a mail it reads beside a tool's result.
            daemon.doing_becomes(agent, ActivityValue::Idle, UP)
        };
        let agent = daemon.launch_up("asks")?.agent_id;
        daemon.agent_running(agent.as_str())?;
        asks_the_human(agent.as_str(), "before-it")?;
        let phone = daemon.pair_browser("Phone", &daemon.url())?;
        let url = daemon.url();
        let headers = [("Origin", url.as_str()), ("authorization", phone.as_str())];
        let switch = |on: bool| SwitchApproverRequest { on };
        let on_from_the_socket = daemon.call("POST", "/v1/approver", Some(&switch(true)))?;
        let on = daemon.browser("POST", "/v1/approver", &headers, Some(&switch(true)))?;
        daemon.mail(agent.as_str(), "two", "[[fake:bash:touch by-rules]]")?;
        wait_within("the command the rules allowed", UP, || {
            if !daemon.open_naming("touch by-rules")?.is_empty() {
                return Err("the human was asked".into());
            }
            Ok(daemon.has_file("by-rules"))
        })?;
        daemon.doing_becomes(agent.as_str(), ActivityValue::Idle, UP)?;
        let off = daemon.call("POST", "/v1/approver", Some(&switch(false)))?;
        asks_the_human(agent.as_str(), "after-it")?;
        Ok(([on_from_the_socket.status, on.status, off.status], by()?))
    };
    let seen = daemon.explained(run()).unwrap();
    assert_eq!(
        seen,
        ([403, 200, 200], Some(serde_json::json!("user_rules")))
    );
}
