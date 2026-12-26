//! An image pasted in a terminal's view: who may paste one, and how long the daemon keeps it.

use std::path::{Path, PathBuf};

use bazhen_protocol::stream::AttachmentMode::{Interactive, Observe};
use bazhen_protocol::terminals::TerminalImage;

use crate::support::{Daemon, Reply, Res, View};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nthe rest";

fn paste(daemon: &Daemon, terminal: &str, view: &View) -> Res<Reply> {
    let view = view.attachment_id()?;
    daemon.post_bytes(&format!("/v1/terminals/{terminal}/images?view={view}"), PNG)
}

fn pasted(daemon: &Daemon, terminal: &str, view: &View) -> Res<PathBuf> {
    let answer = paste(daemon, terminal, view)?;
    Ok(answer.json::<TerminalImage>()?.path.into())
}

fn kept_beside(image: &Path) -> Res<usize> {
    let dir = image.parent().ok_or("an image in no folder")?;
    Ok(std::fs::read_dir(dir)?.count())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_an_image_pasted_by_who_may_type_until_the_daemon_stops_or_starts_again() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::start().unwrap();
    let (_, terminal) = daemon.program(&["sleep", "600"]).unwrap();
    let typing = daemon.view(&terminal, Interactive).unwrap();
    let watching = daemon.view(&terminal, Observe).unwrap();
    let refused = paste(&daemon, &terminal, &watching).unwrap();
    assert_eq!(refused.status, 409, "{}", refused.text());
    let first = pasted(&daemon, &terminal, &typing).unwrap();
    assert_eq!(std::fs::read(&first).unwrap(), PNG);
    assert_eq!(kept_beside(&first).unwrap(), 1);

    daemon.crash().unwrap();
    assert!(first.exists(), "a crash clears nothing");
    daemon.restart().unwrap();
    assert_eq!(kept_beside(&first).unwrap(), 0);

    let typing = daemon.view(&terminal, Interactive).unwrap();
    let second = pasted(&daemon, &terminal, &typing).unwrap();
    assert!(second.exists());
    let stopped = daemon.call("POST", "/v1/daemon/stop", None::<&()>).unwrap();
    assert_eq!(stopped.status, 200, "{}", stopped.text());
    daemon.ended().unwrap();
    assert_eq!(kept_beside(&second).unwrap(), 0);
}
