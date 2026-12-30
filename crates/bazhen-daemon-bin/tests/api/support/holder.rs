//! What a terminal's holder says of it: whether it is open, its process and its tags, asked over
//! the holder's own socket as any of its clients would.

use std::collections::BTreeMap;
use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use bazhen_holder_proto::body::{
    Argv, Env, Generation, HelloReply, HelloRequest, NonEmpty, ProcessSpec, Signal, SignalRequest,
    Versions,
};
use bazhen_holder_proto::{FrameDecoder, Reply, Request, RequestId, reply_decoder};

use super::screen::{self, Shown};
use super::view::Size;
use super::{BOUND, Res};

/// How long a holder that has stopped answering may keep its socket before it counts as closed.
const ENDING: Duration = Duration::from_secs(2);

/// Says hello to the holder at `socket`, as a client that writes nothing: what it answers.
pub(crate) fn hello(socket: &Path) -> Res<HelloReply> {
    let (_, hello) =
        greeted(socket).map_err(|e| format!("saying hello to {}: {e}", socket.display()))?;
    Ok(hello)
}

/// A connection to the holder at `socket` that has said hello, kept open, and the holder's answer.
pub(crate) fn greeted(socket: &Path) -> Res<(UnixStream, HelloReply)> {
    let (conn, _, hello) = said_hello(socket)?;
    Ok((conn, hello))
}

/// As `greeted`, with the decoder, which may hold what the holder sent past its hello.
fn said_hello(socket: &Path) -> Res<(UnixStream, FrameDecoder<Reply>, HelloReply)> {
    hello_as(socket, None)
}

/// Types `input` into the program on the holder at `socket`, at once, as keys would, over a
/// writer connection of its own: for while no daemon or view holds the writer slot.
pub(crate) fn type_keys(socket: &Path, input: &str) -> Res<()> {
    let (mut conn, _, hello) = hello_as(socket, Some(true))?;
    if !hello.writer {
        return Err(format!("{} gave its writer slot to another", socket.display()).into());
    }
    let request = Request::Input {
        id: RequestId(2),
        bytes: input.as_bytes().to_vec(),
    };
    conn.write_all(&request.encode()?)?;
    conn.shutdown(std::net::Shutdown::Write)?;
    // The holder reads up to the hang-up, so the input is in once it hangs up in turn.
    io::copy(&mut conn, &mut io::sink())?;
    Ok(())
}

/// Says hello to the holder at `socket`, asking for its writer slot if `writer`.
fn hello_as(
    socket: &Path,
    writer: Option<bool>,
) -> Res<(UnixStream, FrameDecoder<Reply>, HelloReply)> {
    let mut conn = UnixStream::connect(socket)?;
    conn.set_read_timeout(Some(BOUND))?;
    conn.set_write_timeout(Some(BOUND))?;
    let request = Request::Hello {
        id: RequestId(1),
        body: HelloRequest {
            protocol: Versions::spoken(),
            writer,
        },
    };
    conn.write_all(&request.encode()?)?;
    let mut decoder = reply_decoder();
    let mut chunk = vec![0u8; 1 << 16];
    loop {
        if let Some(reply) = decoder.next_frame()? {
            return match reply {
                Reply::Hello { body, .. } => Ok((conn, decoder, body)),
                other => Err(format!("hello was answered {other:?}").into()),
            };
        }
        match conn.read(&mut chunk)? {
            0 => return Err(format!("{} hung up before hello", socket.display()).into()),
            n => decoder.push(chunk.get(..n).unwrap_or_default()),
        }
    }
}

/// Asks the holder at `socket` `request`, after hello: its hello and its answer. What it sends
/// unasked, its terminal's output and changes, is passed over.
fn ask(socket: &Path, request: &Request) -> Res<(HelloReply, Reply)> {
    let (mut conn, mut decoder, hello) = said_hello(socket)?;
    conn.write_all(&request.encode()?)?;
    let mut chunk = vec![0u8; 1 << 16];
    loop {
        while let Some(reply) = decoder.next_frame()? {
            match reply {
                Reply::Data { .. }
                | Reply::Gap(_)
                | Reply::Resized(_)
                | Reply::Title(_)
                | Reply::Alternate(_)
                | Reply::Exited(_)
                | Reply::Respawned(_) => {}
                answer => return Ok((hello, answer)),
            }
        }
        match conn.read(&mut chunk)? {
            0 => return Err(format!("{} hung up before answering", socket.display()).into()),
            n => decoder.push(chunk.get(..n).unwrap_or_default()),
        }
    }
}

/// What the holder at `socket` shows, read from its snapshot as a view would read it.
pub(crate) fn shown(socket: &Path) -> Res<Shown> {
    match ask(socket, &Request::Snapshot { id: RequestId(2) })? {
        (hello, Reply::Snapshot { bytes, .. }) => screen::replay(
            &bytes,
            Size {
                cols: u16::try_from(hello.size.cols.get())?,
                rows: u16::try_from(hello.size.rows.get())?,
            },
        ),
        (_, other) => Err(format!("a snapshot was answered {other:?}").into()),
    }
}

/// Has the holder at `socket` send its child `signal`, as one would by hand: the holder checks
/// the child is its own.
pub(crate) fn signal(socket: &Path, signal: Signal) -> Res<()> {
    let request = Request::Signal {
        id: RequestId(2),
        body: SignalRequest {
            signal,
            generation: None,
        },
    };
    match ask(socket, &request)? {
        (_, Reply::Ok { .. }) => Ok(()),
        (_, other) => Err(format!("a signal was answered {other:?}").into()),
    }
}

/// Has the holder at `socket` end its child and run `argv` in its place, in `/`, as any client of
/// it may: the new process's generation.
pub(crate) fn replace_child(socket: &Path, argv: &[&str]) -> Res<u64> {
    let (mut conn, mut decoder, _) = said_hello(socket)?;
    let kill = Request::Signal {
        id: RequestId(2),
        body: SignalRequest {
            signal: Signal::Sigkill,
            generation: None,
        },
    };
    conn.write_all(&kill.encode()?)?;
    let mut chunk = vec![0u8; 1 << 16];
    loop {
        while let Some(reply) = decoder.next_frame()? {
            match reply {
                Reply::Exited(exited) => {
                    let spec = ProcessSpec {
                        argv: Argv::new(argv.iter().map(|&a| a.to_owned()).collect())?,
                        cwd: NonEmpty::new("/")?,
                        env: Env::new(BTreeMap::new())?,
                        generation: Generation::new(exited.generation.get() + 1)?,
                        theme: None,
                        palette: None,
                    };
                    let respawn = Request::Respawn {
                        id: RequestId(3),
                        body: spec,
                    };
                    conn.write_all(&respawn.encode()?)?;
                }
                Reply::Respawned(respawned) => return Ok(respawned.generation.get()),
                Reply::Error { .. } => {
                    return Err(format!("{} refused: {reply:?}", socket.display()).into());
                }
                _ => {}
            }
        }
        match conn.read(&mut chunk)? {
            0 => return Err(format!("{} hung up before respawning", socket.display()).into()),
            n => decoder.push(chunk.get(..n).unwrap_or_default()),
        }
    }
}

/// Whether the holder at `socket` still holds its terminal: it answers. One that is ending may
/// take its socket's file away a moment before it stops listening, so a holder that listens but
/// doesn't answer is given a moment to stop.
pub(crate) fn open(socket: &Path) -> Res<bool> {
    if hello(socket).is_ok() {
        return Ok(true);
    }
    let started = Instant::now();
    while started.elapsed() < ENDING {
        match UnixStream::connect(socket) {
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(false);
            }
            Err(e) => return Err(e.into()),
            Ok(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
    Ok(true)
}

/// The tags the holder at `socket` carries, as the daemon set them.
pub(crate) fn tags(socket: &Path) -> Res<BTreeMap<String, String>> {
    Ok(hello(socket)?
        .tags
        .as_map()
        .iter()
        .map(|(k, v)| (k.as_str().to_owned(), v.as_str().to_owned()))
        .collect())
}

/// The terminal's process: the holder's child.
pub(crate) fn child(socket: &Path) -> Res<u64> {
    Ok(hello(socket)?.child_pid.into())
}

/// The directory the process `pid` is in now.
#[cfg(target_os = "linux")]
pub(crate) fn cwd(pid: u64) -> Res<String> {
    Ok(std::fs::read_link(format!("/proc/{pid}/cwd"))?
        .display()
        .to_string())
}

/// The environment the process `pid` runs with. One in the middle of an exec briefly shows none,
/// which no terminal's process has once it runs, since each is given a TERM. The kernel hands a
/// long one over in pieces, so an exec between two of them cuts the reading short: one is taken
/// only where it ends as an environment does, in a NUL, and the reading before it was the same.
#[cfg(target_os = "linux")]
pub(crate) fn env(pid: u64) -> Res<BTreeMap<String, String>> {
    let started = Instant::now();
    let mut before = Vec::new();
    loop {
        let raw = std::fs::read(format!("/proc/{pid}/environ"))?;
        if raw.ends_with(b"\0") && raw == before {
            return Ok(raw
                .split(|b| *b == 0)
                .filter_map(|entry| {
                    let entry = String::from_utf8_lossy(entry);
                    let (k, v) = entry.split_once('=')?;
                    Some((k.to_owned(), v.to_owned()))
                })
                .collect());
        }
        if started.elapsed() > BOUND {
            return Err(format!(
                "process {pid} shows no whole environment twice alike: {} bytes, then {}",
                before.len(),
                raw.len()
            )
            .into());
        }
        before = raw;
        thread::sleep(Duration::from_millis(20));
    }
}
