//! What the holder keeps resident once its answers are sent: a holder lives as long as its
//! terminal, days or weeks, and every attach and reconnect asks it for a snapshot.

use std::fmt::Write as _;

use bazhen_holder_proto::body::Bounded;
use bazhen_holder_proto::{Reply, Request};

use super::{Client, exited_hello, flooding};
use crate::{Result, home, spawn, spec, sweep};

/// A row of 100 cells, each in a colour other than the last's, so a snapshot of it says a colour
/// for every cell.
fn coloured_row() -> String {
    (0..100u8).fold(String::new(), |mut row, i| {
        let _ = write!(row, "\x1b[3{}m{}", i % 8, char::from(b'a' + i % 26));
        row
    })
}

/// The rows the child prints: past the history's 10,000, so it is full. A snapshot of them is
/// 8.1 MB, measured with the engine alone.
const ROWS: usize = 10_100;

/// How far the holder's resident set may stand above where it stood before the snapshots. A
/// holder that keeps one 8 MB snapshot is 8 MB over it. A holder that keeps none moves by what its
/// main heap holds free: 0.6 to 1.9 MiB, walked over two hours of a replay holder answering
/// snapshots, with no trend.
const MARGIN: u64 = 2 << 20;

impl Client {
    /// The holder's resident set, in bytes, or `None` where its OS won't say.
    fn rss(&mut self) -> Result<Option<u64>> {
        let request = Request::Stats { id: self.id() };
        self.send(&request)?;
        match self.reply()? {
            Reply::Stats { body, .. } => Ok(body.rss.map(Bounded::get)),
            other => Err(format!("stats was answered {other:?}").into()),
        }
    }

    /// A snapshot's VT text, in bytes.
    fn snapshot_len(&mut self) -> Result<usize> {
        let request = Request::Snapshot { id: self.id() };
        self.send(&request)?;
        match self.reply()? {
            Reply::Snapshot { bytes, .. } => Ok(bytes.len()),
            other => Err(format!("the snapshot was answered {other:?}").into()),
        }
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn hands_back_the_memory_of_the_snapshots_it_has_sent() {
    bazhen_test_signal::require_sandbox().unwrap();
    // What it measures is glibc's malloc, read from /proc: macOS has neither.
    if !cfg!(target_os = "linux") {
        return;
    }
    sweep().unwrap();
    let home = home("memory").unwrap();
    let row = coloured_row();
    let script =
        format!("i=0; while [ $i -lt {ROWS} ]; do i=$((i+1)); printf '%s\\n' \"$1\"; done");
    let argv = ["sh", "-c", script.as_str(), "sh", row.as_str()];
    let wide = spec(&home, &argv, |spec| {
        spec["size"] = serde_json::json!({"cols": 200, "rows": 50});
    });
    let flood = u64::try_from(row.len().saturating_add(1).saturating_mul(ROWS)).unwrap();
    let mut holder = spawn(&wide, &flooding(flood)).unwrap();
    assert_eq!(holder.first_line().unwrap(), "ready\n");
    let socket = home.join("t1.sock");
    exited_hello(&socket).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    client.hello(false).unwrap();
    let before = client.rss().unwrap().unwrap();
    let sizes = [
        client.snapshot_len().unwrap(),
        client.snapshot_len().unwrap(),
    ];
    assert!(
        sizes.iter().all(|&size| size > 6 << 20),
        "snapshots of {sizes:?} bytes"
    );
    let after = client.rss().unwrap().unwrap();
    let kept = after.saturating_sub(before);
    assert!(
        kept < MARGIN,
        "after two snapshots of {sizes:?} bytes the holder kept {kept} bytes more: {before} -> {after}"
    );
}
