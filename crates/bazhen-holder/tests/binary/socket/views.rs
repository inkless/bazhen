//! What the holder owes every view through its socket: the output from wherever it asks, whole
//! whatever other connections do, a snapshot it can draw on, and reports of the screen as of the
//! output they follow.

use std::io::Write as _;

use bazhen_holder_engine::{Engine, HistoryRows, Size};
use bazhen_holder_proto::body::SubscribeRequest;
use bazhen_holder_proto::{Reply, Request};

use super::{Client, Stream, exited_hello, exited_in, is_ok, serving};
use crate::{Result, home, sweep};

impl Client {
    /// A snapshot and a subscription from where it ends, in one write, as the daemon attaches:
    /// the snapshot's offset and bytes.
    fn attach(&mut self) -> Result<(u64, Vec<u8>)> {
        let snapshot = Request::Snapshot { id: self.id() };
        let subscribe = Request::Subscribe {
            id: self.id(),
            body: SubscribeRequest { from: None },
        };
        let mut frames = snapshot.encode()?;
        frames.extend(subscribe.encode()?);
        self.stream.write_all(&frames)?;
        let taken = match self.reply()? {
            Reply::Snapshot { offset, bytes, .. } => (offset.get(), bytes),
            other => return Err(format!("the snapshot was answered {other:?}").into()),
        };
        match self.reply()? {
            reply if is_ok(&reply) => Ok(taken),
            other => Err(format!("the subscription was answered {other:?}").into()),
        }
    }

    /// Sends `request` and waits for its `ok`, keeping the output and reports that come first.
    pub(super) fn ok_to(&mut self, request: &Request, seen: &mut Vec<u8>) -> Result<Vec<Reply>> {
        self.send(request)?;
        let mut reports = Vec::new();
        loop {
            match self.reply()? {
                Reply::Data { bytes, .. } => seen.extend_from_slice(&bytes),
                Reply::Ok { id, .. } if id == request.id() => return Ok(reports),
                reply @ (Reply::Title(_) | Reply::Alternate(_) | Reply::Resized(_)) => {
                    reports.push(reply);
                }
                other => return Err(format!("{request:?} was answered {other:?}").into()),
            }
        }
    }
}

/// A child that, once its terminal no longer echoes, prints `R` and waits for a line, then runs
/// `then`.
fn gated(then: &str) -> String {
    format!("stty -echo; echo R; read _; {then}")
}

/// A shell loop that echoes `line <i>` for each `i` after `from` up to `to`.
fn echo_lines(from: u32, to: u32) -> String {
    format!("i={from}; while [ $i -lt {to} ]; do i=$((i+1)); echo line $i; done")
}

/// What `bytes` draw on an 80×24 terminal keeping `history` rows: its history, then its screen,
/// as text.
fn drawn(bytes: &[u8], history: usize) -> Result<String> {
    let mut engine = Engine::new(Size { cols: 80, rows: 24 }, HistoryRows(history));
    engine.advance(bytes);
    let mut text = String::new();
    engine
        .text(usize::MAX, usize::MAX, &mut text)
        .map_err(|_| "the screen is too large")?;
    Ok(text)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_attach_mid_output_gets_a_snapshot_that_with_the_output_after_it_draws_what_all_of_it_does() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("attach").unwrap();
    // The child waits halfway for the attach, so output follows the snapshot.
    let paused = format!(
        "{}; read _; {}",
        echo_lines(0, 2000),
        echo_lines(2000, 4000)
    );
    let (_holder, socket) = serving(&home, &["sh", "-c", &gated(&paused)]).unwrap();
    let mut live = Client::connect(&socket).unwrap();
    let mut seen = live.writer_after("R\r\n").unwrap();
    live.input(b"\n").unwrap();
    live.output_until(&mut seen, "line 2000\r\n").unwrap();
    let mut attached = Client::connect(&socket).unwrap();
    let history = usize::try_from(attached.hello(false).unwrap().history_lines.get()).unwrap();
    let (offset, snapshot) = attached.attach().unwrap();
    live.input(b"\n").unwrap();
    let whole = live.stream_to_exit_after(seen).unwrap().bytes;
    let from_snapshot = Stream {
        end: offset,
        ..Stream::default()
    };
    let after = attached
        .stream_on_to_exit(from_snapshot, true)
        .unwrap()
        .bytes;
    assert!(after.starts_with(b"line 2001\r\n"));
    assert_eq!(after, whole[usize::try_from(offset).unwrap()..]);
    let restored = [snapshot, after].concat();
    assert_eq!(
        drawn(&restored, history).unwrap(),
        drawn(&whole, history).unwrap()
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_view_is_told_the_title_screen_and_size_once_each_as_of_the_output_and_a_respawn_resets_them() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("reports").unwrap();
    let script = gated("printf 'ab\\033]2;one\\007\\033]2;the title\\007cd\\033[?1049h'; read _");
    let (_holder, socket) = serving(&home, &["sh", "-c", &script]).unwrap();
    let mut writer = Client::connect(&socket).unwrap();
    let mut seen = writer.writer_after("R\r\n").unwrap();
    writer.input(b"\n").unwrap();
    let mut reports = Vec::new();
    while reports.len() < 2 {
        match writer.reply().unwrap() {
            Reply::Data { bytes, .. } => seen.extend_from_slice(&bytes),
            Reply::Title(title) => reports.push((title.offset.get(), seen.len(), title.text)),
            Reply::Alternate(alternate) => {
                reports.push((alternate.offset.get(), seen.len(), alternate.on.to_string()));
            }
            other => panic!("sent {other:?}"),
        }
    }
    let output = String::from_utf8(seen.clone()).unwrap();
    let title_end = output.find("the title\x07").unwrap() + "the title\x07".len();
    let alternate_end = output.find("\x1b[?1049h").unwrap() + "\x1b[?1049h".len();
    assert_eq!(reports.len(), 2);
    for ((offset, read, report), end) in reports.iter().zip([title_end, alternate_end]) {
        assert_eq!(usize::try_from(*offset).unwrap(), *read, "{report}");
        assert!(*read >= end, "{report} came before its output");
    }
    assert_eq!(
        reports
            .iter()
            .map(|(.., report)| report.as_str())
            .collect::<Vec<_>>(),
        ["the title", "true"]
    );
    let resize = writer.resize(100, 30).unwrap();
    let resized = writer.ok_to(&resize, &mut seen).unwrap();
    let resized = match resized.as_slice() {
        [] => writer.reply().unwrap(),
        [one] => one.clone(),
        more => panic!("reported {more:?}"),
    };
    let Reply::Resized(resized) = resized else {
        panic!("sent {resized:?}");
    };
    assert_eq!(
        (resized.offset.get(), resized.cols.get(), resized.rows.get()),
        (seen.len() as u64, 100, 30)
    );
    let hello = Client::connect(&socket).unwrap().hello(false).unwrap();
    assert_eq!((hello.title.as_str(), hello.alternate), ("the title", true));
    writer.input(b"\n").unwrap();
    exited_in(&socket, Some(0)).unwrap();
    let mut asker = Client::connect(&socket).unwrap();
    asker.hello(false).unwrap();
    let respawn = asker.respawn(1, &["sleep", "30"]).unwrap();
    asker.send(&respawn).unwrap();
    assert!(matches!(asker.reply().unwrap(), Reply::Respawned(_)));
    let hello = Client::connect(&socket).unwrap().hello(false).unwrap();
    assert_eq!(
        (
            hello.generation.get(),
            hello.title.as_str(),
            hello.alternate
        ),
        (1, "", false)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_subscription_after_the_exit_from_a_mid_offset_gets_the_rest_of_the_output_then_the_exit() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("mid").unwrap();
    let (_holder, socket) = serving(&home, &["seq", "1", "2000"]).unwrap();
    exited_hello(&socket).unwrap();
    let mut whole = Client::connect(&socket).unwrap();
    whole.hello(false).unwrap();
    assert!(is_ok(&whole.subscribe(Some((0, 0))).unwrap()));
    let whole = whole.stream_to_exit_keeping(true).unwrap().bytes;
    let mut later = Client::connect(&socket).unwrap();
    later.hello(false).unwrap();
    assert!(is_ok(&later.subscribe(Some((0, 1000))).unwrap()));
    let from_1000 = Stream {
        end: 1000,
        ..Stream::default()
    };
    let rest = later.stream_on_to_exit(from_1000, true).unwrap();
    assert_eq!(rest.gaps, []);
    assert_eq!(rest.bytes, whole.get(1000..).unwrap());
}

/// Prints `0` to `39`, a line every 50 ms: a stream that runs on while other connections come
/// and go.
const SLOW_LINES: &str = "i=0; while [ $i -lt 40 ]; do echo $i; i=$((i+1)); sleep 0.05; done";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_connection_hanging_up_mid_stream_or_sending_garbage_leaves_anothers_stream_whole() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("others").unwrap();
    let (_holder, socket) = serving(&home, &["sh", "-c", SLOW_LINES]).unwrap();
    let mut reader = Client::connect(&socket).unwrap();
    reader.hello(false).unwrap();
    assert!(is_ok(&reader.subscribe(Some((0, 0))).unwrap()));
    let mut leaving = Client::connect(&socket).unwrap();
    leaving.hello(false).unwrap();
    assert!(is_ok(&leaving.subscribe(Some((0, 0))).unwrap()));
    assert!(matches!(leaving.reply().unwrap(), Reply::Data { .. }));
    drop(leaving);
    let mut garbage = Client::connect(&socket).unwrap();
    garbage.stream.write_all(&u32::MAX.to_be_bytes()).unwrap();
    assert!(garbage.hangs_up().unwrap());
    let stream = reader.stream_to_exit_keeping(true).unwrap();
    let expected: String = (0..40).map(|n| n.to_string() + "\r\n").collect();
    assert_eq!(stream.gaps, []);
    assert_eq!(String::from_utf8(stream.bytes).unwrap(), expected);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_reader_reads_the_history_then_the_screen_as_text_after_the_child_exits() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("history").unwrap();
    let script = "seq 30; printf '\\033[1;31mbold red\\033[0m plain'";
    let (_holder, socket) = serving(&home, &["sh", "-c", script]).unwrap();
    exited_hello(&socket).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    assert!(!client.hello(false).unwrap().writer);
    let screen = client.screen(2).unwrap();
    let rows: String = (6..=30).map(|n| n.to_string() + "\n").collect();
    assert_eq!(
        (screen.text(), screen.history().get()),
        (format!("{rows}bold red plain\n").as_str(), 2)
    );
}
