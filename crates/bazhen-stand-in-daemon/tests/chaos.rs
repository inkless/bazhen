//! Holders under the faults a daemon's machine deals them, with real holders and a real process
//! on the daemon's side of their sockets: this crate's stand-in, which attaches through
//! `HolderRuntime` as the daemon does, so what crosses the sockets is what the daemon sends and
//! reads. The holders are the case's own, started as that runtime starts one.
//!
//! A daemon that starts again attaches to a snapshot, so each attach is checked whole: its output
//! starts where its snapshot ends and is `seq`'s, and its snapshot draws what `seq`'s output up to
//! there draws.
//!
//! Every wait is for something to happen, never for time to pass, and stops early once what it
//! waits for can't happen, so a fault fails on the assertion it breaks; each gives up after
//! `WAIT`, naming what it waited for.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufRead as _, BufReader, Read as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bazhen_holder_engine::{Engine, HistoryRows};
use bazhen_holder_proto::body::{
    Cols, Generation, HistoryLines, Offset, Rows, Size, SubscribeFrom,
};
use bazhen_host_guard::holder::is_vouchable;
use bazhen_protocol::ids::TerminalId;
use bazhen_runtime_holder::{
    ClientOptions, HELLO, HolderEvent, HolderRef, HolderRoot, HolderRuntime, ProcessLaunch,
    REQUEST, RuntimeOptions, TerminalSpec, TerminalTags, connect,
};
use bazhen_test_signal::{Refused, Signal};
use serde::Deserialize;
use serde_json::{Value, json};

type Result<T, E = Box<dyn Error + Send + Sync>> = std::result::Result<T, E>;

const MIB: usize = 1 << 20;
/// How long any one thing a case waits for may take before the case fails naming it.
const WAIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(20);
const COLS: u16 = 80;
const ROWS: u16 = 24;
/// The most lines a flood prints, so one never stopped still ends.
const LINES: usize = 8_000_000;
/// The lines a flood prints between looks for its stop file.
const CHUNK: usize = 100_000;
const STAND_IN: &str = env!("CARGO_BIN_EXE_bazhen-stand-in-daemon");
const NONE: Vec<String> = Vec::new();
/// How many times a daemon is killed while its terminals flood.
const ROUNDS: usize = 6;
/// What a child writes while a subscriber is stopped: far past the ring and any buffer.
const STALL: usize = 8 * MIB;
/// The most a holder's resident set may grow meanwhile: a stalled peer's output isn't kept, and
/// a holder that kept it would grow by most of `STALL`.
const MOST_GROWTH: u64 = 4 << 20;

/// Waits for `done`, or for `hopeless` to name a reason it never will be, which the caller then
/// asserts on, so a wait for a holder that has died fails on the assertion naming what broke
/// rather than as a timeout.
fn until(
    what: &str,
    mut done: impl FnMut() -> Result<bool>,
    mut hopeless: impl FnMut() -> Vec<String>,
) -> Result<()> {
    let deadline = Instant::now() + WAIT;
    while !done()? && hopeless().is_empty() {
        if Instant::now() > deadline {
            return Err(format!("{what} never happened within {WAIT:?}").into());
        }
        thread::sleep(POLL);
    }
    Ok(())
}

// `seq`'s output through a terminal that leaves newlines as they are: line n is `n\r\n`, so the
// lines of d digits, 9·10^(d-1) of them, are d + 2 bytes each.

/// The line holding byte `offset` of `seq`'s output, and where that line starts.
fn line_at(offset: usize) -> (usize, usize) {
    let (mut start, mut line, mut count, mut width) = (0, 1, 9, 3);
    loop {
        if offset < start + count * width {
            let into = (offset - start) / width;
            return (line + into, start + into * width);
        }
        start += count * width;
        line += count;
        count *= 10;
        width += 1;
    }
}

/// Where line `n` of `seq`'s output starts.
fn line_start(n: usize) -> usize {
    let (mut start, mut line, mut count, mut width) = (0, 1, 9, 3);
    loop {
        if n < line + count {
            return start + (n - line) * width;
        }
        start += count * width;
        line += count;
        count *= 10;
        width += 1;
    }
}

/// Bytes `from` to `to` of `seq`'s output.
fn seq_bytes(from: usize, to: usize) -> Vec<u8> {
    let (mut n, start) = line_at(from);
    let mut text = Vec::new();
    while start + text.len() < to {
        text.extend_from_slice(format!("{n}\r\n").as_bytes());
        n += 1;
    }
    text.get(from - start..to - start)
        .map_or_default(<[u8]>::to_vec)
}

/// What a terminal of the holders' size shows after `bytes`. The text shows no cursor, so a mark
/// drawn where it stands puts it there.
fn screen(bytes: &[u8]) -> Result<String> {
    let size = bazhen_holder_engine::Size {
        cols: COLS,
        rows: ROWS,
    };
    let mut engine = Engine::new(size, HistoryRows(0));
    engine.advance(bytes);
    engine.advance(b"@");
    let mut text = String::new();
    engine.text(0, usize::MAX, &mut text)?;
    Ok(text)
}

/// The screen `seq`'s output up to `offset` leaves, drawn from far enough back to fill it.
fn seq_screen(offset: usize) -> Result<String> {
    let (line, _) = line_at(offset);
    let from = line.saturating_sub(2 * usize::from(ROWS)).max(1);
    screen(&seq_bytes(line_start(from), offset))
}

/// Where `data`, output from byte `offset`, first departs from `seq`'s, and what it says there.
fn departure(offset: usize, data: &[u8]) -> Option<String> {
    let seq = seq_bytes(offset, offset + data.len());
    let at = data
        .iter()
        .zip(&seq)
        .position(|(read, wanted)| read != wanted)?;
    let there = data
        .get(at.saturating_sub(20)..data.len().min(at + 100))
        .unwrap_or_default();
    Some(format!(
        "departs from seq's at {}: \"{}\"",
        offset + at,
        there.escape_ascii()
    ))
}

/// One attach a stand-in made: where its snapshot is, the snapshot, and the output after it.
#[derive(Debug, Clone)]
struct Attach {
    offset: usize,
    vt: Vec<u8>,
    data: Vec<u8>,
}

/// What is wrong with `attaches`, in order: each must start where its snapshot does, be `seq`'s
/// output, and none go back.
fn seam_faults(attaches: &[Attach]) -> Result<Vec<String>> {
    let mut faults = Vec::new();
    let mut previous = 0;
    for (i, attach) in attaches.iter().enumerate() {
        if attach.offset < previous {
            faults.push(format!("attach {i} went back to {}", attach.offset));
        }
        previous = attach.offset;
        if let Some(departs) = departure(attach.offset, &attach.data) {
            faults.push(format!("attach {i}'s output {departs}"));
        }
        let (drawn, wanted) = (screen(&attach.vt)?, seq_screen(attach.offset)?);
        if drawn != wanted {
            faults.push(format!(
                "attach {i}'s snapshot at {} draws {drawn:?}, not {wanted:?}",
                attach.offset
            ));
        }
    }
    Ok(faults)
}

/// Every attach `stand_ins` made to `terminal`, oldest first.
fn attaches_to(stand_ins: &[&StandIn], terminal: &HolderRef) -> Vec<Attach> {
    stand_ins
        .iter()
        .flat_map(|stand_in| stand_in.attaches(terminal))
        .collect()
}

/// The faults of every attach `stand_ins` made to each of `terminals`.
fn seam_faults_of(stand_ins: &[&StandIn], terminals: &[HolderRef]) -> Result<Vec<Vec<String>>> {
    terminals
        .iter()
        .map(|terminal| seam_faults(&attaches_to(stand_ins, terminal)))
        .collect()
}

/// Whether `reply` is a cursor position report, ESC [ row ; column R.
fn is_position_report(reply: &[u8]) -> bool {
    let Some(inner) = reply
        .strip_prefix(b"\x1b[")
        .and_then(|rest| rest.strip_suffix(b"R"))
    else {
        return false;
    };
    let number = |part: Option<&[u8]>| {
        part.is_some_and(|digits| !digits.is_empty() && digits.iter().all(u8::is_ascii_digit))
    };
    let mut parts = inner.split(|&byte| byte == b';');
    number(parts.next()) && number(parts.next()) && parts.next().is_none()
}

/// What a holder says of itself at its socket: who it and its child are, whether the child has
/// exited, its output so far, and its engine's resets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hello {
    holder_pid: u64,
    child_pid: u64,
    generation: u64,
    exited: bool,
    offset: usize,
    engine_resets: Option<u64>,
}

impl Hello {
    /// What a holder said this of before should say once its output has reached `offset`.
    fn unharmed(self, offset: usize) -> Self {
        Self {
            exited: false,
            engine_resets: Some(0),
            offset,
            ..self
        }
    }
}

/// What holders said `before` of should say once their outputs end at `ends`.
fn all_unharmed(before: &[Hello], ends: &[usize]) -> Vec<Hello> {
    before
        .iter()
        .zip(ends)
        .map(|(was, &end)| was.unharmed(end))
        .collect()
}

fn client_options() -> ClientOptions {
    ClientOptions {
        connect: WAIT,
        ..ClientOptions::default()
    }
}

async fn hello(socket: &Path) -> Result<Hello> {
    let (client, events) = connect(socket, &client_options()).await?;
    drop(events);
    let stats = client.stats().within("stats", WAIT).await?;
    client.end();
    let hello = client.hello();
    Ok(Hello {
        holder_pid: hello.holder_pid.get(),
        child_pid: hello.child_pid.get(),
        generation: hello.generation.get(),
        exited: hello.exit.is_some(),
        offset: usize::try_from(hello.offset.get())?,
        engine_resets: stats.engine_resets.map(u64::from),
    })
}

/// The holder's resident set, where the OS says.
async fn rss(socket: &Path) -> Result<Option<u64>> {
    let (client, events) = connect(socket, &client_options()).await?;
    drop(events);
    let stats = client.stats().within("stats", WAIT).await?;
    client.end();
    Ok(stats.rss.map(u64::from))
}

/// The output at `socket` from byte `from` to byte `to`, or up to where its ring had already
/// dropped some.
async fn read_output(socket: &Path, from: usize, to: usize) -> Result<Vec<u8>> {
    let (client, mut events) = connect(socket, &client_options()).await?;
    let start = SubscribeFrom {
        generation: client.hello().generation,
        offset: Offset::new(u64::try_from(from)?)?,
    };
    client
        .subscribe(Some(start))
        .within("subscribe", WAIT)
        .await?;
    let mut read = Vec::new();
    let reading = async {
        while from + read.len() < to {
            match events.recv().await {
                Some(HolderEvent::Data { bytes, .. }) => read.extend_from_slice(&bytes),
                Some(HolderEvent::Gap(_) | HolderEvent::Ended(_)) | None => break,
                Some(_) => {}
            }
        }
    };
    let finished = tokio::time::timeout(WAIT, reading).await.is_ok();
    client.end();
    if !finished {
        return Err(format!("the output to {to} never came").into());
    }
    read.truncate(to - from);
    Ok(read)
}

/// Whether the holder `terminal` names answered at its socket and closed.
async fn closed_by_protocol(terminal: &HolderRef) -> bool {
    let options = ClientOptions {
        connect: HELLO,
        ..ClientOptions::default()
    };
    let Ok((client, events)) = connect(&terminal.locator.socket, &options).await else {
        return false;
    };
    drop(events);
    let hello = client.hello();
    if hello.holder_pid != terminal.locator.holder_pid
        || hello.holder_start != terminal.locator.holder_start
    {
        return false;
    }
    let closed = tokio::time::timeout(REQUEST, client.close())
        .await
        .is_ok_and(|closed| closed.is_ok());
    let ended = tokio::time::timeout(REQUEST, client.ended()).await.is_ok();
    client.end();
    closed && ended
}

/// Kills `terminal`'s holder once it is pinned and vouched for as still that holder, by its name
/// and start: the runtime that started it reaps it, so its pid may be another's by now.
fn kill_holder(terminal: &HolderRef) -> Result<bool, Refused> {
    let Some(holder) = terminal.holder() else {
        return Ok(false);
    };
    bazhen_test_signal::signal_if(holder.pid.as_raw_pid(), Signal::KILL, || {
        is_vouchable(holder)
    })
}

/// The holder built into the target directory this test binary is somewhere under, as the
/// workspace's tests build it.
fn holder_binary() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join("bazhen-holder"))
        .find(|holder| holder.is_file())
        .ok_or_else(|| {
            format!(
                "no bazhen-holder above {}: run the workspace's tests, which build it",
                exe.display()
            )
            .into()
        })
}

/// The refs of `terminals` as the stand-in reads them: a JSON array of each id and locator.
fn refs_json(terminals: &[HolderRef]) -> Result<String> {
    let refs = terminals
        .iter()
        .map(|terminal| {
            let locator: Value = serde_json::from_str(&terminal.locator.encode()?)?;
            Ok(json!({ "terminalId": terminal.terminal_id.as_str(), "locator": locator }))
        })
        .collect::<Result<Vec<Value>>>()?;
    Ok(Value::from(refs).to_string())
}

/// A file's bytes, or none for a file that isn't there.
fn read_if_there(path: &Path) -> Result<Vec<u8>> {
    match fs::read(path) {
        Ok(bytes) => Ok(bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

/// A directory of the case's own under `/tmp`, short enough for a socket in it to bind, mode
/// 0700, removed when the case ends.
#[derive(Debug)]
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self> {
        static NEXT: AtomicU8 = AtomicU8::new(0);
        let dir = PathBuf::from(format!(
            "/tmp/bz-chaos-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Left behind, it is only a directory in /tmp.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A case's terminals, each in a holder started as the daemon's runtime starts one under the
/// case's own root, and the files their programs write. Every holder still running when the case
/// ends, passed or not, is closed through its protocol, or killed once vouched for.
struct Chaos {
    runtime: HolderRuntime,
    /// Runs on threads of its own, so the runtime reaps each holder that exits meanwhile.
    tokio: tokio::runtime::Runtime,
    made: RefCell<Vec<HolderRef>>,
    next: Cell<u8>,
    root: PathBuf,
    files: PathBuf,
    dir: TempDir,
}

impl Chaos {
    fn new() -> Result<Self> {
        let dir = TempDir::new()?;
        let root = dir.0.join("run");
        let files = dir.0.join("files");
        fs::create_dir(&files)?;
        // As given, as the stand-in reads it: `HolderRoot::of` could move it.
        let holders = HolderRoot::at(root.clone());
        holders.make_private(rustix::process::getuid().as_raw())?;
        let mut options = RuntimeOptions::new(holders);
        options.binary = Some(holder_binary()?);
        // A flooding holder can take past the product's hello limit to answer one, and a holder
        // whose hello came too late to create would have no ref to be ended by.
        options.hello = WAIT;
        options.env = std::env::var("PATH")
            .map_or_default(|path| BTreeMap::from([("PATH".to_owned(), path)]));
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        Ok(Self {
            runtime: HolderRuntime::new(options),
            tokio,
            made: RefCell::default(),
            next: Cell::new(1),
            root,
            files,
            dir,
        })
    }

    fn file(&self, name: &str) -> PathBuf {
        self.files.join(name)
    }

    /// `name`'s files, each by the suffix asked, as a shell script names them.
    fn files_of<const N: usize>(&self, name: &str, suffixes: [&str; N]) -> [String; N] {
        suffixes.map(|suffix| self.file(&format!("{name}{suffix}")).display().to_string())
    }

    /// A terminal running `script`, its holder started as the daemon's runtime starts one.
    fn terminal(&self, script: String) -> Result<HolderRef> {
        let n = self.next.replace(self.next.get() + 1);
        let cwd = self
            .dir
            .0
            .to_str()
            .ok_or("the case's directory isn't UTF-8")?;
        let spec = TerminalSpec {
            terminal_id: TerminalId::mint(1, [n; 16]),
            tags: TerminalTags::Shell {
                linked_agent_id: None,
            },
            size: Size {
                cols: Cols::new(COLS.into())?,
                rows: Rows::new(ROWS.into())?,
            },
            history_lines: HistoryLines::new(500)?,
            process: ProcessLaunch {
                argv: vec!["/bin/sh".to_owned(), "-c".to_owned(), script],
                cwd: cwd.to_owned(),
                env: BTreeMap::new(),
                generation: Generation::new(0)?,
                theme: None,
                palette: None,
            },
        };
        let made = self.tokio.block_on(self.runtime.create(spec))?;
        self.made.borrow_mut().push(made.clone());
        Ok(made)
    }

    /// A terminal that floods `seq`'s output until `<name>.stop` exists, at most `LINES` lines,
    /// then writes the last line it printed to `<name>.done` and sleeps. A hangup while it floods
    /// is written to `<name>.hup`. Printed by awk, which prints an integer as one: macOS's seq
    /// prints 1000000 and on as `1e+06`.
    fn flooder(&self, name: &str) -> Result<HolderRef> {
        let [input, hup, stop, part, done] =
            self.files_of(name, [".in", ".hup", ".stop", ".part", ".done"]);
        let rounds = LINES / CHUNK;
        // Whatever reaches the terminal's input is kept in `<name>.in`, not echoed into the
        // output, and passed on byte by byte rather than a line at a time. A job of a shell
        // without job control reads /dev/null unless told otherwise, so the terminal is handed
        // to it on fd 3. The terminal passes output on as it is: a BSD one, as macOS's, whose
        // output queue fills between the carriage return it adds to a newline and the newline
        // writes the carriage return again, so each line prints its own.
        self.terminal(format!(
            "stty -echo -icanon min 1 -onlcr; exec 3<&0; cat <&3 > \"{input}\" & exec 3<&-; \
             trap 'echo hup >> \"{hup}\"; exit 129' HUP; i=0; \
             while [ ! -e \"{stop}\" ] && [ $i -lt {rounds} ]; do \
             awk -v a=$((i*{CHUNK}+1)) -v b=$((i*{CHUNK}+{CHUNK})) \
             'BEGIN {{ for (n = a; n <= b; n++) printf \"%d\\r\\n\", n }}'; i=$((i+1)); done; \
             echo $((i*{CHUNK})) > \"{part}\"; mv \"{part}\" \"{done}\"; exec sleep 600"
        ))
    }

    fn floods(&self, names: &[&str]) -> Result<Vec<HolderRef>> {
        names.iter().map(|name| self.flooder(name)).collect()
    }

    /// A terminal that, once `go` exists, asks where its cursor is and keeps what it read in
    /// `reply`: the answer, or nothing once 5 s pass with none.
    fn prober(&self) -> Result<HolderRef> {
        let [go, part, reply] = self.files_of("", ["go", "reply.part", "reply"]);
        self.terminal(format!(
            "while [ ! -e \"{go}\" ]; do sleep 0.05; done; stty raw -echo min 0 time 50; \
             printf '\\033[6n'; dd bs=64 count=1 2>/dev/null > \"{part}\"; \
             mv \"{part}\" \"{reply}\"; exec sleep 600"
        ))
    }

    fn hello(&self, terminal: &HolderRef) -> Result<Hello> {
        self.tokio.block_on(hello(&terminal.locator.socket))
    }

    fn hellos(&self, terminals: &[HolderRef]) -> Result<Vec<Hello>> {
        terminals
            .iter()
            .map(|terminal| self.hello(terminal))
            .collect()
    }

    fn rss(&self, terminal: &HolderRef) -> Result<Option<u64>> {
        self.tokio.block_on(rss(&terminal.locator.socket))
    }

    /// What `terminal`'s terminal printed from byte `from` to byte `to`, quoted.
    fn output_between(&self, terminal: &HolderRef, from: usize, to: usize) -> Result<String> {
        let read = self
            .tokio
            .block_on(read_output(&terminal.locator.socket, from, to))?;
        Ok(format!("\"{}\"", read.escape_ascii()))
    }

    /// Stops the floods `names`, whose terminals are `terminals`, and returns where each one's
    /// output ends, once its holder has read all of it: `seq` returns with its last lines still
    /// in the terminal.
    fn stop_floods(&self, names: &[&str], terminals: &[HolderRef]) -> Result<Vec<usize>> {
        for name in names {
            fs::write(self.file(&format!("{name}.stop")), "")?;
        }
        let done = |name: &str| self.file(&format!("{name}.done"));
        until(
            "every flood stopping",
            || Ok(names.iter().all(|name| done(name).exists())),
            Vec::new,
        )?;
        let mut ends = Vec::new();
        for (name, terminal) in names.iter().zip(terminals) {
            let printed: usize = fs::read_to_string(done(name))?.trim().parse()?;
            let end = line_start(printed + 1);
            let at = Cell::new(0);
            // A holder past the end can't come back to it, so the wait stops there.
            until(
                &format!("{name}'s holder reading to the end of its flood"),
                || {
                    at.set(self.hello(terminal)?.offset);
                    Ok(at.get() == end)
                },
                || {
                    (at.get() > end)
                        .then(|| format!("it read to {}", at.get()))
                        .into_iter()
                        .collect()
                },
            )?;
            if at.get() != end {
                let past = self.output_between(terminal, end.saturating_sub(80), at.get())?;
                return Err(format!(
                    "{name}'s holder read to {}, past its flood's end at {end}: {past}",
                    at.get()
                )
                .into());
            }
            ends.push(end);
        }
        Ok(ends)
    }

    /// The floods of `names` that saw a hangup.
    fn hung_up(&self, names: &[&str]) -> Vec<String> {
        names
            .iter()
            .filter(|name| self.file(&format!("{name}.hup")).exists())
            .map(|name| (*name).to_owned())
            .collect()
    }

    /// What reached each flood of `names`'s input so far, which nothing should send it: "" for
    /// nothing.
    fn inputs(&self, names: &[&str]) -> Result<Vec<String>> {
        names
            .iter()
            .map(|name| {
                let bytes = read_if_there(&self.file(&format!("{name}.in")))?;
                let hex = bytes.iter().fold(String::new(), |mut hex, byte| {
                    // Writing to a String can't fail.
                    let _ = write!(hex, "{byte:02x}");
                    hex
                });
                Ok(if bytes.is_empty() {
                    String::new()
                } else {
                    format!("{hex} \"{}\"", bytes.escape_ascii())
                })
            })
            .collect()
    }

    /// How many bytes had reached each flood of `names`'s input so far.
    fn input_lengths(&self, names: &[&str]) -> Result<Vec<usize>> {
        names
            .iter()
            .map(|name| Ok(read_if_there(&self.file(&format!("{name}.in")))?.len()))
            .collect()
    }

    /// Runs the stand-in on `terminals` with `flag` to its end, and returns each line it printed.
    /// One still running after `WAIT` is killed, and the ask fails naming what it waited for.
    fn ask(&self, terminals: &[HolderRef], flag: &str) -> Result<Vec<Value>> {
        let mut child = Command::new(STAND_IN)
            .arg(&self.root)
            .arg(refs_json(terminals)?)
            .arg(flag)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stdout = child.stdout.take().ok_or("the stand-in has no stdout")?;
        let reader = thread::spawn(move || {
            let mut text = String::new();
            stdout.read_to_string(&mut text).map(|_| text)
        });
        let ended = bazhen_test_signal::end_within(&mut child, WAIT)?;
        let text = reader
            .join()
            .map_err(|_| "the stand-in's reader panicked")??;
        let Some(status) = ended else {
            return Err(format!(
                "the stand-in's {flag} never answered and exited within {WAIT:?}; it printed {text:?}"
            )
            .into());
        };
        if !status.success() {
            return Err(format!("the stand-in's {flag} exited {status}: {text}").into());
        }
        text.lines()
            .map(|line| serde_json::from_str(line).map_err(Into::into))
            .collect()
    }

    /// What the runtime's health says on `terminals`, as the stand-in's `--health` prints it.
    /// The runtime tells each holder still running with its socket gone to bind it again, as the
    /// daemon's health check does.
    fn health(&self, terminals: &[HolderRef]) -> Result<String> {
        let said = self.ask(terminals, "--health")?;
        let state = match said.as_slice() {
            [line] if line.get("type").and_then(Value::as_str) == Some("health") => {
                line.get("state").and_then(Value::as_str)
            }
            _ => None,
        };
        state
            .map(str::to_owned)
            .ok_or_else(|| format!("the stand-in's --health said {said:?}").into())
    }

    /// Whether the runtime calls each of `terminals` gone, in their order, as the stand-in's
    /// `--gone` prints it.
    fn gone(&self, terminals: &[HolderRef]) -> Result<Vec<bool>> {
        let said = self.ask(terminals, "--gone")?;
        let told: Option<Vec<(&str, bool)>> = said
            .iter()
            .map(|line| {
                if line.get("type").and_then(Value::as_str) != Some("gone") {
                    return None;
                }
                Some((line.get("t")?.as_str()?, line.get("gone")?.as_bool()?))
            })
            .collect();
        let asked = terminals
            .iter()
            .map(|terminal| terminal.terminal_id.as_str());
        match told {
            Some(told) if told.iter().map(|&(t, _)| t).eq(asked) => {
                Ok(told.into_iter().map(|(_, gone)| gone).collect())
            }
            _ => Err(format!("the stand-in's --gone said {said:?}").into()),
        }
    }

    /// Ends the holder `terminal` names, if it still runs.
    fn end(&self, terminal: &HolderRef) -> Result<(), String> {
        if self.tokio.block_on(closed_by_protocol(terminal)) {
            return Ok(());
        }
        match kill_holder(terminal) {
            Ok(_) | Err(Refused::Failed(_, rustix::io::Errno::SRCH)) => Ok(()),
            Err(refused) => Err(format!("terminal {}: {refused}", terminal.terminal_id)),
        }
    }
}

impl Drop for Chaos {
    fn drop(&mut self) {
        let left = std::mem::take(self.made.get_mut());
        let unended: Vec<String> = left.iter().filter_map(|t| self.end(t).err()).collect();
        // Already unwinding, a second panic would abort the run and hide the first.
        assert!(
            unended.is_empty() || thread::panicking(),
            "couldn't end the holders a case left: {unended:?}"
        );
    }
}

/// One line the stand-in prints, with the fields any line read here carries.
#[derive(Debug, Deserialize)]
struct Line {
    t: String,
    #[serde(rename = "type")]
    kind: String,
    offset: Option<usize>,
    vt: Option<String>,
    bytes: Option<String>,
    error: Option<String>,
}

/// What a stand-in has printed so far.
#[derive(Debug, Default)]
struct Printed {
    attaches: HashMap<String, Vec<Attach>>,
    /// The output bytes of each terminal, every attach together.
    received: HashMap<String, usize>,
    /// Each terminal it was refused an attach to, and why.
    refused: BTreeMap<String, String>,
    exhausted: bool,
    freed: bool,
    /// A line that isn't JSON. Only a stand-in killed mid-line prints one, as its very last,
    /// which the pipe still hands over as it closes; one with anything after it is a fault.
    torn: Option<String>,
    /// Lines that broke its protocol.
    misread: Vec<String>,
    /// Failures its runtime reported with no caller waiting on them, which nothing should.
    errors: Vec<String>,
}

/// The start of a line, quoted.
fn head(line: &[u8]) -> String {
    format!("\"{}\"", line.get(..80).unwrap_or(line).escape_ascii())
}

fn decode(base64: Option<String>) -> Result<Vec<u8>, String> {
    let text = base64.ok_or("a line without its bytes")?;
    STANDARD.decode(text).map_err(|e| e.to_string())
}

impl Printed {
    fn read(&mut self, text: &[u8]) {
        if let Some(torn) = &self.torn {
            self.misread.push(format!(
                "a line that isn't JSON, {torn}, came before {}",
                head(text)
            ));
        }
        let Ok(line) = serde_json::from_slice::<Line>(text) else {
            self.torn = Some(head(text));
            return;
        };
        if let Err(why) = self.take(line) {
            self.misread.push(why);
        }
    }

    fn take(&mut self, line: Line) -> Result<(), String> {
        match line.kind.as_str() {
            "attached" => {
                let offset = line.offset.ok_or("an attach without its offset")?;
                let vt = decode(line.vt)?;
                self.attaches.entry(line.t).or_default().push(Attach {
                    offset,
                    vt,
                    data: Vec::new(),
                });
            }
            "data" => {
                let bytes = decode(line.bytes)?;
                let attach = self
                    .attaches
                    .get_mut(&line.t)
                    .and_then(|attaches| attaches.last_mut())
                    .ok_or_else(|| format!("output of {} before any attach", line.t))?;
                attach.data.extend_from_slice(&bytes);
                *self.received.entry(line.t).or_default() += bytes.len();
            }
            "refused" => {
                self.refused.insert(line.t, line.error.unwrap_or_default());
            }
            "exhausted" => self.exhausted = true,
            "freed" => self.freed = true,
            "error" => self.errors.push(format!(
                "the runtime reported {}",
                line.error.unwrap_or_default()
            )),
            _ => {}
        }
        Ok(())
    }

    /// Lines it printed that broke its protocol, failures its runtime reported, and the attaches
    /// refused it, as `<terminal>: <why>`.
    fn troubles(&self) -> Vec<String> {
        self.misread
            .iter()
            .chain(&self.errors)
            .cloned()
            .chain(self.refused.iter().map(|(t, why)| format!("{t}: {why}")))
            .collect()
    }
}

fn read_lines(stdout: ChildStdout, printed: &Mutex<Printed>) {
    let mut stdout = BufReader::with_capacity(MIB, stdout);
    let mut line = Vec::new();
    while stdout
        .read_until(b'\n', &mut line)
        .is_ok_and(|read| read > 0)
    {
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        printed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .read(&line);
        line.clear();
    }
}

/// A stand-in daemon on some terminals, in a group of its own, and what it printed of them. One
/// still running when it drops is killed.
#[derive(Debug)]
struct StandIn {
    child: Child,
    printed: Arc<Mutex<Printed>>,
    /// Reads its stdout until it closes; taken once it has.
    reader: Option<JoinHandle<()>>,
}

impl StandIn {
    fn start(chaos: &Chaos, terminals: &[HolderRef]) -> Result<Self> {
        let mut command = Command::new(STAND_IN);
        command.arg(&chaos.root).arg(refs_json(terminals)?);
        Self::spawn(command)
    }

    /// One that first opens descriptors until it can open no more, and tries each attach so,
    /// before it frees them: only under a cap of its own, `nofile`, so the system's file table
    /// is never what runs out.
    fn exhausting(chaos: &Chaos, terminals: &[HolderRef], nofile: u32) -> Result<Self> {
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(format!("ulimit -n {nofile} && exec \"$@\""))
            .arg("stand-in")
            .arg(STAND_IN)
            .arg(&chaos.root)
            .arg(refs_json(terminals)?)
            .arg("--exhaust");
        Self::spawn(command)
    }

    fn spawn(mut command: Command) -> Result<Self> {
        let mut child = command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().ok_or("the stand-in has no stdout")?;
        let printed = Arc::new(Mutex::new(Printed::default()));
        let reader = {
            let printed = Arc::clone(&printed);
            thread::spawn(move || read_lines(stdout, &printed))
        };
        Ok(Self {
            child,
            printed,
            reader: Some(reader),
        })
    }

    fn printed<T>(&self, read: impl FnOnce(&mut Printed) -> T) -> T {
        read(&mut self.printed.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Output bytes it has printed of `terminal`, every attach together.
    fn bytes(&self, terminal: &HolderRef) -> usize {
        let id = terminal.terminal_id.as_str();
        self.printed(|printed| printed.received.get(id).copied().unwrap_or(0))
    }

    /// Output bytes it has printed of every terminal.
    fn all_bytes(&self) -> usize {
        self.printed(|printed| printed.received.values().sum())
    }

    /// Where its latest attach to `terminal` has reached.
    fn reached(&self, terminal: &HolderRef) -> usize {
        let id = terminal.terminal_id.as_str();
        self.printed(|printed| {
            printed
                .attaches
                .get(id)
                .and_then(|attaches| attaches.last())
                .map_or(0, |attach| attach.offset + attach.data.len())
        })
    }

    fn attaches(&self, terminal: &HolderRef) -> Vec<Attach> {
        let id = terminal.terminal_id.as_str();
        self.printed(|printed| printed.attaches.get(id).cloned().unwrap_or_default())
    }

    fn has_attached(&self, terminal: &HolderRef) -> bool {
        let id = terminal.terminal_id.as_str();
        self.printed(|printed| printed.attaches.contains_key(id))
    }

    fn was_refused(&self, terminal: &HolderRef) -> bool {
        let id = terminal.terminal_id.as_str();
        self.printed(|printed| printed.refused.contains_key(id))
    }

    /// The terminals it was refused an attach to so far, which it forgets.
    fn take_refused(&self) -> Vec<String> {
        self.printed(|printed| std::mem::take(&mut printed.refused).into_keys().collect())
    }

    fn troubles(&self) -> Vec<String> {
        self.printed(|printed| printed.troubles())
    }

    fn signal(&self, signal: Signal) -> Result<()> {
        bazhen_test_signal::signal_group(self.child.id(), signal)?;
        Ok(())
    }

    /// Kills it, if it still runs, and waits for it and for every line it printed.
    fn end(&mut self) -> Result<()> {
        let Some(reader) = self.reader.take() else {
            return Ok(());
        };
        if self.child.try_wait()?.is_none() {
            self.signal(Signal::KILL)?;
        }
        self.child.wait()?;
        reader
            .join()
            .map_err(|_| "the stand-in's reader panicked")?;
        Ok(())
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        // A case that ends it checks how; one that didn't has already failed.
        let _ = self.end();
    }
}

/// The ids of `terminals`.
fn ids(terminals: &[&HolderRef]) -> Vec<String> {
    terminals
        .iter()
        .map(|terminal| terminal.terminal_id.as_str().to_owned())
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_daemon_killed_again_and_again_while_its_terminals_flood_leaves_every_holder_and_child_running_and_every_attach_whole()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let chaos = Chaos::new().unwrap();
    let names = ["a", "b", "c"];
    let floods = chaos.floods(&names).unwrap();
    let probe = chaos.prober().unwrap();
    let before = chaos.hellos(&floods).unwrap();
    let mut seen = Vec::new();
    // Bytes that had reached each flood's input after each round.
    let mut arrived = Vec::new();
    for round in 0..ROUNDS {
        let mut daemon = StandIn::start(&chaos, &floods).unwrap();
        // Every flood read some, so each is attached and streaming when the kill lands.
        until(
            &format!("round {round}'s stand-in reading from every flood"),
            || Ok(floods.iter().all(|flood| daemon.bytes(flood) >= MIB / 4)),
            || daemon.troubles(),
        )
        .unwrap();
        daemon.end().unwrap();
        assert_eq!(daemon.troubles(), NONE);
        arrived.push(chaos.input_lengths(&names).unwrap());
        seen.push(daemon);
    }
    // Nothing may write to a program's input as daemons die and attach; what did, and when.
    assert_eq!(
        (chaos.inputs(&names).unwrap(), arrived),
        (vec![String::new(); 3], vec![vec![0; 3]; ROUNDS])
    );
    // Checked before the floods stop, so a seam that's wrong is shown where it is.
    let all: Vec<&StandIn> = seen.iter().collect();
    assert_eq!(seam_faults_of(&all, &floods).unwrap(), [NONE; 3]);

    // No daemon is on any socket: the floods stop, and the probe asks its question.
    fs::write(chaos.file("go"), "").unwrap();
    until(
        "the probe's reply",
        || Ok(chaos.file("reply").exists()),
        Vec::new,
    )
    .unwrap();
    let reply = fs::read(chaos.file("reply")).unwrap();
    assert!(
        is_position_report(&reply),
        "the probe read \"{}\"",
        reply.escape_ascii()
    );
    let ends = chaos.stop_floods(&names, &floods).unwrap();

    let mut last = StandIn::start(&chaos, &floods).unwrap();
    until(
        "the last stand-in attaching to every flood",
        || Ok(floods.iter().all(|flood| last.has_attached(flood))),
        || last.troubles(),
    )
    .unwrap();
    last.end().unwrap();
    assert_eq!(last.troubles(), NONE);
    let first_offsets: Vec<Option<usize>> = floods
        .iter()
        .map(|flood| last.attaches(flood).first().map(|attach| attach.offset))
        .collect();
    assert_eq!(
        first_offsets,
        ends.iter().copied().map(Some).collect::<Vec<_>>()
    );

    assert_eq!(chaos.hellos(&floods).unwrap(), all_unharmed(&before, &ends));
    assert_eq!(chaos.hung_up(&names), NONE);
    assert_eq!(chaos.inputs(&names).unwrap(), vec![String::new(); 3]);
    let all: Vec<&StandIn> = seen.iter().chain([&last]).collect();
    let counts: Vec<usize> = floods
        .iter()
        .map(|flood| attaches_to(&all, flood).len())
        .collect();
    assert!(counts.iter().all(|&count| count > ROUNDS), "{counts:?}");
    assert_eq!(seam_faults_of(&all, &floods).unwrap(), [NONE; 3]);
    assert!(!chaos.hello(&probe).unwrap().exited);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_stopped_subscriber_holds_up_neither_the_child_nor_the_other_subscriber_keeps_the_holders_memory_bounded_and_catches_up()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let chaos = Chaos::new().unwrap();
    let floods = chaos.floods(&["s"]).unwrap();
    let [flood] = floods.as_slice() else {
        panic!("not one flood: {floods:?}");
    };
    let before = chaos.hello(flood).unwrap();
    let mut reader = StandIn::start(&chaos, &floods).unwrap();
    let mut stopped = StandIn::start(&chaos, &floods).unwrap();
    until(
        "the second subscriber reading a MiB",
        || Ok(stopped.bytes(flood) >= MIB),
        || stopped.troubles(),
    )
    .unwrap();
    let rss = chaos.rss(flood).unwrap();
    stopped.signal(Signal::STOP).unwrap();
    let stopped_at = chaos.hello(flood).unwrap().offset;
    until(
        "the reader reading on past the stopped subscriber",
        || Ok(reader.reached(flood) >= stopped_at + STALL),
        || reader.troubles(),
    )
    .unwrap();
    let grown = chaos
        .rss(flood)
        .unwrap()
        .zip(rss)
        .map(|(now, then)| now.saturating_sub(then));
    assert!(
        grown.is_none_or(|grown| grown < MOST_GROWTH),
        "the holder grew by {grown:?} bytes"
    );
    // Caught up, by attaching again or by reading on, to where the reader was as it went on.
    let target = reader.reached(flood);
    stopped.signal(Signal::CONT).unwrap();
    until(
        "the stopped subscriber catching up",
        || Ok(stopped.reached(flood) >= target),
        || stopped.troubles(),
    )
    .unwrap();
    let ends = chaos.stop_floods(&["s"], &floods).unwrap();
    reader.end().unwrap();
    stopped.end().unwrap();

    assert_eq!((reader.troubles(), stopped.troubles()), (NONE, NONE));
    assert_eq!(
        chaos.hellos(&floods).unwrap(),
        all_unharmed(&[before], &ends)
    );
    assert_eq!(chaos.hung_up(&["s"]), NONE);
    assert_eq!(chaos.inputs(&["s"]).unwrap(), [""]);
    assert_eq!(seam_faults(&reader.attaches(flood)).unwrap(), NONE);
    assert_eq!(seam_faults(&stopped.attaches(flood)).unwrap(), NONE);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn one_holder_of_several_killed_ends_only_its_own_terminal_while_the_others_stream_on() {
    bazhen_test_signal::require_sandbox().unwrap();
    let chaos = Chaos::new().unwrap();
    let floods = chaos.floods(&["k1", "k2", "k3"]).unwrap();
    let [a, b, c] = floods.as_slice() else {
        panic!("not three floods: {floods:?}");
    };
    let others = [a.clone(), c.clone()];
    let before = chaos.hellos(&others).unwrap();
    let mut daemon = StandIn::start(&chaos, &floods).unwrap();
    until(
        "every flood read",
        || Ok(floods.iter().all(|flood| daemon.bytes(flood) >= MIB)),
        || daemon.troubles(),
    )
    .unwrap();

    assert_eq!(kill_holder(b), Ok(true));
    until(
        "the killed holder gone",
        || Ok(chaos.tokio.block_on(chaos.runtime.gone(b))),
        Vec::new,
    )
    .unwrap();
    let marks = [daemon.bytes(a), daemon.bytes(c)];
    let others_refused = || {
        others
            .iter()
            .filter(|other| daemon.was_refused(other))
            .map(|other| other.terminal_id.as_str().to_owned())
            .collect()
    };
    until(
        "the killed terminal's attach refused",
        || Ok(daemon.was_refused(b)),
        others_refused,
    )
    .unwrap();
    until(
        "the others reading on",
        || {
            Ok(others
                .iter()
                .zip(marks)
                .all(|(other, mark)| daemon.bytes(other) >= mark + MIB))
        },
        others_refused,
    )
    .unwrap();
    let ends = chaos.stop_floods(&["k1", "k3"], &others).unwrap();
    daemon.end().unwrap();

    assert_eq!(daemon.take_refused(), ids(&[b]));
    assert_eq!(chaos.gone(&floods).unwrap(), [false, true, false]);
    assert_eq!(chaos.hellos(&others).unwrap(), all_unharmed(&before, &ends));
    assert_eq!(chaos.hung_up(&["k1", "k3"]), NONE);
    assert_eq!(chaos.inputs(&["k1", "k3"]).unwrap(), ["", ""]);
    assert_eq!(seam_faults_of(&[&daemon], &floods).unwrap(), [NONE; 3]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn holder_sockets_deleted_while_their_terminals_flood_are_bound_again_and_open_connections_stream_on()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let chaos = Chaos::new().unwrap();
    let names = ["d1", "d2"];
    let floods = chaos.floods(&names).unwrap();
    let before = chaos.hellos(&floods).unwrap();
    let mut first = StandIn::start(&chaos, &floods).unwrap();
    until(
        "the first stand-in reading a MiB",
        || Ok(first.all_bytes() >= MIB),
        || first.troubles(),
    )
    .unwrap();

    for flood in &floods {
        fs::remove_file(&flood.locator.socket).unwrap();
    }
    let mark = first.all_bytes();
    until(
        "the open connections streaming on",
        || Ok(first.all_bytes() >= mark + MIB),
        || first.troubles(),
    )
    .unwrap();
    let health = chaos.health(&floods).unwrap();
    until(
        "every socket bound again",
        || Ok(floods.iter().all(|flood| flood.locator.socket.exists())),
        Vec::new,
    )
    .unwrap();
    first.end().unwrap();

    let mut after = StandIn::start(&chaos, &floods).unwrap();
    until(
        "a new stand-in reading a MiB",
        || Ok(after.all_bytes() >= MIB),
        || after.troubles(),
    )
    .unwrap();
    let ends = chaos.stop_floods(&names, &floods).unwrap();
    after.end().unwrap();

    assert_ne!(health, "not-running");
    assert_eq!((first.troubles(), after.troubles()), (NONE, NONE));
    assert_eq!(chaos.hellos(&floods).unwrap(), all_unharmed(&before, &ends));
    assert_eq!(chaos.hung_up(&names), NONE);
    assert_eq!(chaos.inputs(&names).unwrap(), ["", ""]);
    assert_eq!(
        seam_faults_of(&[&first, &after], &floods).unwrap(),
        [NONE; 2]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_daemon_out_of_file_descriptors_is_refused_every_attach_harms_no_holder_and_attaches_whole_once_it_has_some()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let chaos = Chaos::new().unwrap();
    let names = ["f1", "f2"];
    let floods = chaos.floods(&names).unwrap();
    let before = chaos.hellos(&floods).unwrap();
    let mut daemon = StandIn::exhausting(&chaos, &floods, 256).unwrap();
    until(
        "the stand-in trying every attach with no descriptor free",
        || Ok(daemon.printed(|printed| printed.freed)),
        Vec::new,
    )
    .unwrap();
    let mut refused = daemon.take_refused();
    until(
        "the stand-in reading once it has descriptors",
        || Ok(daemon.all_bytes() >= MIB),
        || daemon.troubles(),
    )
    .unwrap();
    let ends = chaos.stop_floods(&names, &floods).unwrap();
    daemon.end().unwrap();

    assert!(daemon.printed(|printed| printed.exhausted));
    refused.sort();
    let mut all = ids(&floods.iter().collect::<Vec<_>>());
    all.sort();
    assert_eq!(refused, all);
    assert_eq!(daemon.troubles(), NONE);
    assert_eq!(chaos.hellos(&floods).unwrap(), all_unharmed(&before, &ends));
    assert_eq!(chaos.hung_up(&names), NONE);
    assert_eq!(chaos.inputs(&names).unwrap(), ["", ""]);
    assert_eq!(seam_faults_of(&[&daemon], &floods).unwrap(), [NONE; 2]);
}
