//! A shell's reports leave the shell at once, from a copy of the hook in a process group of its
//! own, and the copy is the build the shell ran: a restart that points the hook's path at another
//! build while a report is under way changes nothing about where that report goes.

use std::error::Error;
use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, getpgrp};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const BINARY: &str = env!("CARGO_BIN_EXE_bazhen-hook");
/// Past the copy's own five-second deadline, with room for a loaded runner.
const BOUND: Duration = Duration::from_secs(10);
/// Past the one second a copy once gave the daemon to answer before it exited, after which a
/// daemon reading who sent the report found no one.
const SLOW_READ: Duration = Duration::from_millis(1500);
/// The daemon's answer when it couldn't read who sent a request in time.
const LATE: &str = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n";
const TERMINAL: &str = "term_1";
const TOKEN: &str = "tok-_1";

/// A directory of the test's own, removed however the test ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A request the stub daemon took, and what the kernel said of its sender as it was taken.
struct Request {
    path: String,
    body: serde_json::Value,
    sender: Pid,
    sender_group: Option<Pid>,
}

/// What the stub daemon tells the test: that it took a connection, as it takes it, and then the
/// request it read off it.
enum Taken {
    Connection,
    Request(Result<Request>),
}

/// A stub daemon that waits on each connection before it reads who sent it, answers each request
/// it takes with the next of its answers, and holds it unanswered once they run out.
struct Stub {
    dir: Scratch,
    taken: mpsc::Receiver<Taken>,
}

impl Stub {
    fn start(name: &str) -> Result<Self> {
        Self::answering(name, Duration::ZERO, &[])
    }

    fn answering(name: &str, stall: Duration, answers: &'static [&'static str]) -> Result<Self> {
        // Under /tmp: a socket path must fit in about 104 bytes.
        let dir = Scratch(PathBuf::from(format!(
            "/tmp/bz-hook-report-{}-{name}",
            std::process::id()
        )));
        fs::create_dir_all(&dir.0)?;
        let listener = UnixListener::bind(dir.0.join("bazhen.sock"))?;
        let (took, taken) = mpsc::channel();
        // Left blocked in accept when the test ends, which ends its process.
        thread::spawn(move || {
            let mut held = Vec::new();
            let mut answers = answers.iter();
            for mut conn in listener.incoming().flatten() {
                let _ = took.send(Taken::Connection);
                thread::sleep(stall);
                let request = read_request(&conn);
                if request.is_ok()
                    && let Some(answer) = answers.next()
                {
                    let _ = conn.write_all(answer.as_bytes());
                }
                let _ = took.send(Taken::Request(request));
                held.push(conn);
            }
        });
        Ok(Self { dir, taken })
    }

    fn socket(&self) -> PathBuf {
        self.dir.0.join("bazhen.sock")
    }

    /// The next request, within `BOUND`. One that never comes fails apart from one whose sender
    /// connected and then sent nothing: the hook drops a report it can't hand on, silently.
    fn next(&self) -> Result<Request> {
        let by = Instant::now() + BOUND;
        let mut connected = false;
        loop {
            let left = by.saturating_duration_since(Instant::now());
            match self.taken.recv_timeout(left) {
                Ok(Taken::Connection) => connected = true,
                Ok(Taken::Request(request)) => return request,
                Err(_) if connected => {
                    return Err(format!(
                        "a connection reached the daemon, but no request within {BOUND:?}"
                    )
                    .into());
                }
                Err(_) => {
                    return Err(format!("nothing connected to the daemon within {BOUND:?}").into());
                }
            }
        }
    }
}

/// One request off `conn`: its sender, read first while it still holds the connection, then its
/// request line and its body as `Content-Length` sizes it.
fn read_request(conn: &UnixStream) -> Result<Request> {
    let sender = bazhen_pid::peer_pid(conn.as_fd())?;
    let sender_group = bazhen_pid::group(sender)?;
    conn.set_read_timeout(Some(BOUND))?;
    let mut reader = BufReader::new(conn);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let path = line.split(' ').nth(1).ok_or("no path")?.to_owned();
    let mut length = 0;
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        if line.trim_end().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(Request {
        path,
        body: serde_json::from_slice(&body)?,
        sender,
        sender_group,
    })
}

/// The hook at `hook` as a shell's integration runs it: with the shell's terminal, token and
/// daemon, and stdin piped.
fn start(hook: &Path, args: &[&str], stub: &Stub) -> Result<Child> {
    Ok(Command::new(hook)
        .args(args)
        .env_clear()
        .env("BAZHEN_TERMINAL_ID", TERMINAL)
        .env("BAZHEN_SHELL_TOKEN", TOKEN)
        .env("BAZHEN_SOCKET", stub.socket())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?)
}

/// How `child` ended, waiting at most `BOUND`. The hook never outlives its own deadline, so one
/// still running then is a failure, left to end by itself.
fn ended(child: &mut Child) -> Result<ExitStatus> {
    let by = Instant::now() + BOUND;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() > by {
            return Err(format!("the hook still ran after {BOUND:?}").into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Starts the hook as `args` with `line` on stdin, and gives back how it ended and the request
/// the stub took.
fn report(args: &[&str], line: &[u8], name: &str) -> Result<(ExitStatus, Child, Request)> {
    report_to(&Stub::start(name)?, args, line)
}

/// As `report`, to `stub`.
fn report_to(stub: &Stub, args: &[&str], line: &[u8]) -> Result<(ExitStatus, Child, Request)> {
    let mut hook = start(Path::new(BINARY), args, stub)?;
    hook.stdin.take().ok_or("no stdin")?.write_all(line)?;
    let status = ended(&mut hook)?;
    let request = stub.next()?;
    Ok((status, hook, request))
}

#[test]
fn reports_the_line_from_the_build_that_read_it_once_a_restart_points_the_path_elsewhere()
-> Result<()> {
    let stub = Stub::start("renamed")?;
    let hook = stub.dir.0.join("bazhen-hook");
    fs::copy(BINARY, &hook)?;
    let mut shell = start(&hook, &["shell-report", "1794743826.284789"], &stub)?;
    // A restart renames another build over the path while the hook still reads the line. One
    // that ran in its place would report nothing.
    let other = stub.dir.0.join("bazhen-hook.next");
    fs::write(&other, "#!/bin/sh\nexit 0\n")?;
    fs::set_permissions(&other, fs::Permissions::from_mode(0o755))?;
    fs::rename(&other, &hook)?;
    shell
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(b"make test")?;
    // Unwrapped here, not passed up, so a report that never arrives panics in the test's own code.
    assert_eq!(ended(&mut shell).unwrap().code(), Some(0));
    let request = stub.next().unwrap();
    assert_eq!(
        (request.path, request.body),
        (
            format!("/v1/shells/{TERMINAL}/report"),
            serde_json::json!({ "token": TOKEN, "at": 1_794_743_826_284_789_u64, "command": "make test" })
        )
    );
    Ok(())
}

/// That the request came from neither the hook the shell ran nor a process of the shell's group,
/// but from one leading a group of its own.
fn sent_by_a_copy_in_a_group_of_its_own(shell: &Child, request: &Request) -> (bool, bool, bool) {
    let shell = Pid::from_raw(i32::try_from(shell.id()).unwrap_or(i32::MAX));
    (
        Some(request.sender) != shell,
        request.sender_group == Some(request.sender),
        request.sender_group != Some(getpgrp()),
    )
}

#[test]
fn hands_a_line_to_a_copy_in_a_group_of_its_own() {
    let (status, shell, request) = report(&["shell-report"], b"ls", "line").unwrap();
    assert_eq!(
        (
            status.code(),
            request.path.as_str(),
            &request.body["command"]
        ),
        (
            Some(0),
            "/v1/shells/term_1/report",
            &serde_json::Value::from("ls")
        )
    );
    assert_eq!(
        sent_by_a_copy_in_a_group_of_its_own(&shell, &request),
        (true, true, true)
    );
}

#[test]
fn hands_a_decline_to_a_copy_in_a_group_of_its_own() {
    let (status, shell, request) =
        report(&["shell-prompt", "--no-retype"], b"", "decline").unwrap();
    assert_eq!(
        (status.code(), request.path.as_str(), &request.body),
        (
            Some(0),
            "/v1/shells/term_1/decline",
            &serde_json::json!({ "token": TOKEN })
        )
    );
    assert_eq!(
        sent_by_a_copy_in_a_group_of_its_own(&shell, &request),
        (true, true, true)
    );
}

#[test]
fn hands_a_line_to_a_daemon_slow_to_read_who_sent_it() {
    let stub = Stub::answering("slow-line", SLOW_READ, &[]).unwrap();
    let (_, shell, request) = report_to(&stub, &["shell-report"], b"ls").unwrap();
    assert_eq!(
        (
            request.path.as_str(),
            sent_by_a_copy_in_a_group_of_its_own(&shell, &request)
        ),
        ("/v1/shells/term_1/report", (true, true, true))
    );
}

#[test]
fn hands_a_decline_to_a_daemon_slow_to_read_who_sent_it() {
    let stub = Stub::answering("slow-decline", SLOW_READ, &[]).unwrap();
    let (_, shell, request) = report_to(&stub, &["shell-prompt", "--no-retype"], b"").unwrap();
    assert_eq!(
        (
            request.path.as_str(),
            sent_by_a_copy_in_a_group_of_its_own(&shell, &request)
        ),
        ("/v1/shells/term_1/decline", (true, true, true))
    );
}

#[test]
fn sends_a_line_again_when_the_daemon_could_not_read_who_sent_it_in_time() {
    let stub = Stub::answering("late", Duration::ZERO, &[LATE]).unwrap();
    let (_, _, first) = report_to(&stub, &["shell-report"], b"ls").unwrap();
    let again = stub.next().unwrap();
    assert_eq!(
        (first.path.as_str(), &first.body["command"]),
        ("/v1/shells/term_1/report", &serde_json::Value::from("ls"))
    );
    assert_eq!((again.path, again.body), (first.path, first.body));
}

/// What the hook wrote to `file`, each line less its time and pid, once it holds `last`.
fn steps(file: &Path, last: &str) -> Result<Vec<String>> {
    let by = Instant::now() + BOUND;
    loop {
        let text = fs::read_to_string(file).unwrap_or_default();
        let steps: Vec<String> = text
            .lines()
            .filter_map(|line| Some(line.split_once(": ")?.1.to_owned()))
            .collect();
        if steps.iter().any(|step| step.starts_with(last)) {
            return Ok(steps);
        }
        if Instant::now() > by {
            return Err(format!("no {last:?} within {BOUND:?}, only {steps:?}").into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// The hook run as `shell-report`, writing its steps to `file`.
fn traced(stub: &Stub, file: &Path) -> Result<Child> {
    Ok(Command::new(BINARY)
        .arg("shell-report")
        .env_clear()
        .env("BAZHEN_TERMINAL_ID", TERMINAL)
        .env("BAZHEN_SHELL_TOKEN", TOKEN)
        .env("BAZHEN_SOCKET", stub.socket())
        .env("BAZHEN_TEST_HOOK_TRACE", file)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?)
}

#[test]
fn traces_each_step_of_a_report_naming_neither_the_line_nor_the_token() {
    let stub = Stub::answering(
        "traced",
        Duration::ZERO,
        &["HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n"],
    )
    .unwrap();
    let file = stub.dir.0.join("trace");
    let mut hook = traced(&stub, &file).unwrap();
    hook.stdin
        .take()
        .unwrap()
        .write_all(b"echo s3cret")
        .unwrap();
    assert_eq!(ended(&mut hook).unwrap().code(), Some(0));
    let mut steps = steps(&file, "answered").unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(!text.contains("s3cret") && !text.contains(TOKEN), "{text}");
    // The two processes write as they go, so only each one's own steps are in order.
    let forked = steps.iter().position(|step| step.starts_with("forked "));
    steps.remove(forked.unwrap());
    assert_eq!(
        steps,
        [
            "shell-report started",
            "read the line",
            "threads: Ok(1)",
            "the copy left the shell",
            "posting",
            "answered Some(403)",
        ]
    );
}

#[test]
fn traces_no_line_read_when_none_comes() {
    let stub = Stub::start("unread").unwrap();
    let file = stub.dir.0.join("trace");
    let mut hook = traced(&stub, &file).unwrap();
    let _held_open = hook.stdin.take().unwrap();
    assert_eq!(ended(&mut hook).unwrap().code(), Some(0));
    assert_eq!(
        steps(&file, "shell-report").unwrap(),
        ["shell-report started"]
    );
}
