//! Reload in Settings: a paired phone has the running daemon read config.toml again.

use bazhen_protocol::agents::LaunchersResponse;
use bazhen_protocol::daemon::ReloadConfigResponse;
use bazhen_protocol::views::ViewResponse;
use serde_json::{Value, json};

use crate::support::{Daemon, Reply, Res};

/// What `POST /v1/config/reload` answers the browser that sends `shows`.
fn reload(daemon: &Daemon, shows: &[(&str, &str)]) -> Res<Reply> {
    let url = daemon.url();
    let headers = [&[("Origin", url.as_str())], shows].concat();
    daemon.browser("POST", "/v1/config/reload", &headers, Some(&json!({})))
}

/// The list `name` of the view `of`.
fn list(daemon: &Daemon, of: &str, name: &str) -> Res<Value> {
    let path = format!("/v1/views/{of}");
    let read: ViewResponse = daemon.call("GET", &path, None::<&()>)?.json()?;
    let body = serde_json::to_value(read.body)?;
    let list = body.pointer(&format!("/lists/{name}")).cloned();
    Ok(list.ok_or(format!("no {name} in {of}"))?)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_paired_phone_alone_reloads_the_file_which_counts_only_once_it_has_no_mistake() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let token = daemon.token_of(&agent)?;
    let names = || -> Res<usize> {
        let listed = daemon.call("GET", "/v1/launchers", None::<&()>)?;
        Ok(listed.json::<LaunchersResponse>()?.launchers.len())
    };
    let good = "[agents]\nstart_deadline_seconds = 90\n\
                [launchers.one]\ntool = \"claude-code\"\ncommand = [\"one\"]\n";
    daemon.write_config(good)?;
    let phones = ("authorization", phone.as_str());
    let refused = [
        daemon
            .call("POST", "/v1/config/reload", Some(&json!({})))?
            .status,
        reload(&daemon, &[])?.status,
        reload(&daemon, &[("bazhen-agent-token", &token)])?.status,
    ];
    assert_eq!((refused, names()?), ([404, 401, 401], 0));

    let reloaded = || reload(&daemon, &[phones])?.json::<ReloadConfigResponse>();
    daemon.write_config(&format!("{good}[memory]\nremind_at = \"SECRET\"\n"))?;
    assert!(!reloaded()?.applied);
    let place = json!([{ "id": "0", "line": 7, "setting": "memory.remind_at" }]);
    assert_eq!(list(&daemon, "config", "mistakes")?, place);
    assert_eq!(names()?, 0);

    daemon.write_config(good)?;
    assert!(reloaded()?.applied);
    let waits = json!([{ "id": "0", "setting": "agents.start_deadline_seconds" }]);
    assert_eq!(list(&daemon, "config", "waiting")?, waits);
    assert_eq!(list(&daemon, "config", "mistakes")?, json!([]));
    assert_eq!(names()?, 1);
    Ok(())
}
