//! Who the daemon takes a caller for when no agent vouches for it, as only the process it runs in
//! tells: the human, or a refusal. On the web port nobody is taken for the human without a pass.

use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::support::{Daemon, Res};

/// What the daemon says to a caller under a Codex app-server that names no thread.
const REFUSED: &str = "a Codex tool call names no thread";

/// One GET from under a `codex app-server`, by a child of its own, as Codex runs a tool call,
/// presenting nothing, to where `to` says as Node's `http.request` options: the status and the
/// body. The server is a shell named `codex`; its `exit` keeps it from exec'ing the child in its
/// place. The child is the `node` on PATH, as Codex's would be some program other than this test.
fn under_codex(to: &Value) -> Res<(u16, Value)> {
    let ask = format!(
        r#"import {{ request }} from "node:http";
const req = request({{ ...{to}, method: "GET" }}, (res) => {{
  let text = "";
  res.on("data", (d) => (text += d));
  res.on("end", () => console.log(JSON.stringify({{ status: res.statusCode, body: JSON.parse(text) }})));
}});
req.end();
"#
    );
    let asked = Command::new("/bin/sh")
        .arg0("codex")
        .args([
            "-c",
            r#"node --input-type=module -e "$BZ_ASK"; exit $?"#,
            "app-server",
        ])
        .env("BZ_ASK", ask)
        .output()?;
    if !asked.status.success() {
        return Err(format!(
            "the fake codex app-server failed: {}",
            String::from_utf8_lossy(&asked.stderr)
        )
        .into());
    }
    let reply: Value = serde_json::from_slice(&asked.stdout)?;
    let status = reply
        .get("status")
        .and_then(Value::as_u64)
        .ok_or("no status")?;
    Ok((
        u16::try_from(status)?,
        reply.get("body").cloned().unwrap_or_default(),
    ))
}

/// `under_codex` over the daemon's socket.
fn over_socket(socket: &Path, path: &str) -> Res<(u16, Value)> {
    under_codex(&json!({ "socketPath": socket, "path": path }))
}

/// Why a call naming a Codex thread from no Codex command is refused.
const NO_COMMAND: &str = "a call naming a Codex thread runs under no Codex app-server and no thread marks it, so it is no command of that thread's";

/// `under_codex` over the daemon's loopback HTTP, at `url`.
fn over_http(url: &str, path: &str) -> Res<(u16, Value)> {
    let (host, port) = url
        .strip_prefix("http://")
        .and_then(|a| a.rsplit_once(':'))
        .ok_or("no host and port")?;
    under_codex(&json!({ "host": host, "port": port.parse::<u16>()?, "path": path }))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_caller_no_agent_vouches_for_as_the_human_and_refuses_one_under_a_codex_app_server_or_naming_a_thread()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let run = || -> Res<_> {
        let mut answers = Vec::new();
        for headers in [
            &[][..],
            &[("bazhen-agent-id", "")][..],
            &[("bazhen-codex-thread", "t-1")][..],
        ] {
            let reply = daemon.call_with("GET", "/v1/caller", headers, None::<&()>)?;
            // Read whatever the status, a refusal's body as well as an answer's.
            let body: Value = serde_json::from_slice(&reply.body)?;
            answers.push((reply.status, body));
        }
        Ok((
            answers,
            over_socket(&daemon.socket(), "/v1/health")?,
            over_http(&daemon.url(), "/v1/health")?,
        ))
    };
    let human = (200, json!({ "agentId": null }));
    let refused = (403, json!({ "error": "forbidden", "message": REFUSED }));
    let unpaired = (
        401,
        json!({ "error": "unpaired", "message": "pair this browser: run `bazhen devices pair`" }),
    );
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            vec![
                human.clone(),
                human,
                (403, json!({ "error": "forbidden", "message": NO_COMMAND }))
            ],
            refused,
            unpaired
        ),
        "the human with no agent id or an empty one, refused naming a Codex thread alone; refused \
         under a Codex app-server naming no thread on a route the human may use, over the socket, \
         and told to pair over HTTP"
    );
}
