//! What the starter tells the daemon, through the hook client, as the agent's own terminal.

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::thread;

use serde_json::json;

use crate::Plan;

/// Tells the daemon that the agent's session is open and its screen comes next. It is told on the
/// side: a daemon that is slow or gone holds no screen up.
pub(crate) fn opened(plan: &Plan) {
    let Some(hook) = &plan.hook else {
        return;
    };
    let command = format!("{hook} SessionStart");
    let said = json!({ "session_id": plan.session }).to_string();
    thread::spawn(move || {
        // A hook that can't be run leaves the agent unreported, which its start's own limit tells.
        let child = Command::new("sh")
            .args(["-c", &command])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            if let Some(mut to) = child.stdin.take() {
                let _ = to.write_all(said.as_bytes());
            }
            let _ = child.wait();
        }
    });
}
