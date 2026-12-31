//! The person's own `ssh` to another computer, and `bazhen remote mail` there, as a line between the
//! two Bazhens (docs/remote.md, "How Bazhen runs your ssh").
//!
//! It asks nothing, trusts no new host and lends nothing of this computer's. It is ended by closing
//! its pipes, which ends the command there and `ssh` with it: nothing here sends it a signal. A
//! daemon that dies closes them too.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bazhen_core::text::one_line;
use bazhen_protocol::away::{MAIL_LINE_MAX_BYTES, MAIL_LINE_VERSION};
use bazhen_protocol::mail::AwayHeld;
use bazhen_protocol::remote::{Printed, TooMuch, is_destination};
use futures_util::{Sink, Stream};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::time::{Instant, timeout};

use super::line::Ended;
use super::tries::How;

/// The environment a program starts in.
pub type Env = BTreeMap<OsString, OsString>;

/// Runs the command there. A login shell is asked where `bazhen` isn't on the short path a command
/// over ssh gets. Written so that sh, bash, zsh and fish all read it.
const COMMAND: &str = "command -v bazhen > /dev/null && exec bazhen remote mail; \
     exec \"$SHELL\" -lc \"exec bazhen remote mail\"";

/// How ssh runs, as the desktop app runs it (`apps/electron/src/remote/ssh.ts`), but that no forward
/// is opened.
const OPTIONS: [&str; 18] = [
    // An older ssh doesn't know the last three.
    "IgnoreUnknown=*",
    "BatchMode=yes",
    "StrictHostKeyChecking=yes",
    "ConnectTimeout=10",
    "ServerAliveInterval=5",
    "ServerAliveCountMax=2",
    "ForwardAgent=no",
    "ForwardX11=no",
    "Tunnel=no",
    "PermitLocalCommand=no",
    "RemoteCommand=none",
    // A master would outlive the daemon, and let any program here in there.
    "ControlMaster=no",
    "ControlPath=none",
    "ClearAllForwardings=yes",
    // What a config may say for a host it only forwards to, and a line can't do without.
    "SessionType=default",
    "StdinNull=no",
    "ForkAfterAuthentication=no",
    // Set to say nothing, ssh wouldn't tell why it failed.
    "LogLevel=INFO",
];

/// The most bytes kept of what ssh and the login there complain of, the last.
const COMPLAINT_MAX: usize = 4096;
/// The most characters of a complaint that are shown.
const SAID_MAX_CHARS: usize = 300;
/// How long what ssh wrote last may take to come once it has ended: a helper of its may hold on.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// ssh couldn't get there, or wasn't let in.
const SSH_FAILED: i32 = 255;
/// A shell found no such command.
const NOT_FOUND: i32 = 127;
/// `bazhen` there knows no `remote mail`.
const NOT_KNOWN: i32 = 2;
/// No Bazhen runs there.
const NOT_RUNNING: i32 = 3;

fn arguments(destination: &str) -> Vec<&str> {
    let options = OPTIONS.iter().flat_map(|option| ["-o", *option]);
    let ends = ["--", destination, COMMAND];
    std::iter::once("-T").chain(options).chain(ends).collect()
}

/// `agents`, the environment agents get, without what is Bazhen's own, which a host might be sent.
/// The ssh that ours starts for a jump host gets none of our options, so this keeps its questions out
/// of a window.
fn environment(agents: &Env) -> Env {
    let is_ours = |name: &OsStr| name.as_encoded_bytes().starts_with(b"BAZHEN_");
    let mut env: Env = agents
        .iter()
        .filter(|(name, _)| !is_ours(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    env.insert("SSH_ASKPASS_REQUIRE".into(), "never".into());
    env
}

/// How a try went, and ssh's own words where it is ssh that says why: for the human alone, as they
/// may name a host, a user or a file.
pub(super) type Went = (How, Option<String>);

/// An ssh that runs. Dropped, it is left to end by itself: its pipes are its line's.
pub(super) struct Call {
    child: Child,
    /// None once it ended.
    stderr: Option<ChildStderr>,
    /// The last it complained of.
    complaint: VecDeque<u8>,
    /// Whether more was printed there than can be told apart.
    too_much: Arc<AtomicBool>,
}

/// By its process alone: what it said may name a host or a user.
impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call")
            .field("child", &self.child.id())
            .finish_non_exhaustive()
    }
}

/// Starts ssh to `destination` in the environment `agents` get, with what goes to the Bazhen there
/// and the lines that one says.
///
/// # Errors
///
/// How the try went, where ssh can't be started.
pub(super) fn call(
    agents: &Env,
    destination: &str,
) -> Result<
    (
        Call,
        impl Sink<String> + use<>,
        impl Stream<Item = Result<String, TooMuch>> + use<>,
    ),
    Went,
> {
    let unstarted = |why: String| (How::Held(AwayHeld::Unreachable), Some(why));
    if !is_destination(destination) {
        let why = "no computer ssh could reach is named so";
        return Err(unstarted(why.to_owned()));
    }
    let env = environment(agents);
    let mut command = Command::new("ssh");
    command
        .args(arguments(destination))
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(home) = env.get(OsStr::new("HOME")) {
        command.current_dir(home);
    }
    command.envs(env);
    bazhen_host_guard::apart(&mut command);
    let mut child = command.spawn().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            (How::Held(AwayHeld::NoSsh), None)
        } else {
            unstarted(format!("ssh couldn't be started: {err}"))
        }
    })?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(unstarted("ssh was started without its pipes".to_owned()));
    };
    let too_much = Arc::new(AtomicBool::new(false));
    let call = Call {
        stderr: child.stderr.take(),
        child,
        complaint: VecDeque::new(),
        too_much: Arc::clone(&too_much),
    };
    Ok((call, says(stdin), lines(stdout, too_much)))
}

/// Writes each line for the Bazhen there.
fn says(stdin: ChildStdin) -> impl Sink<String> {
    futures_util::sink::unfold(stdin, |mut stdin, mut line: String| async move {
        line.push('\n');
        stdin.write_all(line.as_bytes()).await?;
        Ok::<_, std::io::Error>(stdin)
    })
}

/// What is printed there, as it comes.
struct Reading {
    stdout: ChildStdout,
    printed: Printed,
    ready: VecDeque<String>,
    too_much: Arc<AtomicBool>,
}

/// The lines the Bazhen there says, out of all that is printed.
fn lines(
    stdout: ChildStdout,
    too_much: Arc<AtomicBool>,
) -> impl Stream<Item = Result<String, TooMuch>> {
    let reading = Reading {
        stdout,
        printed: Printed::new(MAIL_LINE_MAX_BYTES),
        ready: VecDeque::new(),
        too_much,
    };
    futures_util::stream::unfold(reading, |mut reading| async move {
        let mut bytes = vec![0; 64 * 1024];
        loop {
            if let Some(line) = reading.ready.pop_front() {
                return Some((Ok(line), reading));
            }
            let Ok(read @ 1..) = reading.stdout.read(&mut bytes).await else {
                return None;
            };
            let printed = bytes.get(..read).unwrap_or_default();
            let Ok(lines) = reading.printed.take(printed) else {
                reading.too_much.store(true, Ordering::Relaxed);
                return Some((Err(TooMuch), reading));
            };
            reading.ready.extend(lines);
        }
    })
}

impl Call {
    /// Runs `line`, the talk over ssh's other pipes, until it ends. What ssh complains of is read
    /// beside it, as an ssh that can't write that stops.
    pub(super) async fn carries(&mut self, line: impl Future<Output = Ended>) -> Ended {
        let mut line = std::pin::pin!(line);
        loop {
            tokio::select! {
                ended = line.as_mut() => return ended,
                () = self.hear() => {}
            }
        }
    }

    /// How the try went whose line `ended` so and is dropped, `stood` if it ever stood. Where the
    /// other end just went, ssh's exit says why, which is waited for until `by`.
    pub(super) async fn went(&mut self, ended: &Ended, stood: bool, by: Instant) -> Went {
        if self.too_much.load(Ordering::Relaxed) {
            return (How::Held(AwayHeld::Refused), None);
        }
        let code = if matches!(ended, Ended::Gone) {
            self.ends(by).await
        } else {
            None
        };
        let complaint = String::from_utf8_lossy(self.complaint.make_contiguous()).into_owned();
        how(ended, stood, code, &complaint)
    }

    /// Waits until ssh has ended, or until `by`: its exit code, where it has one.
    pub(super) async fn ends(&mut self, by: Instant) -> Option<i32> {
        let status = loop {
            tokio::select! {
                // What it wrote last is read, then, below.
                biased;
                status = self.child.wait() => break status.ok()?,
                () = tokio::time::sleep_until(by) => return None,
                () = hear(&mut self.stderr, &mut self.complaint) => {}
            }
        };
        let rest = async {
            while self.stderr.is_some() {
                self.hear().await;
            }
        };
        let _ = timeout(LAST_WORDS, rest).await;
        status.code()
    }

    async fn hear(&mut self) {
        hear(&mut self.stderr, &mut self.complaint).await;
    }
}

/// Adds what `stderr` says next to `complaint`, of which the last is kept; never ends once `stderr`
/// has.
async fn hear(stderr: &mut Option<ChildStderr>, complaint: &mut VecDeque<u8>) {
    let Some(from) = stderr else {
        return std::future::pending().await;
    };
    let mut bytes = [0; COMPLAINT_MAX];
    if let Ok(read @ 1..) = from.read(&mut bytes).await {
        complaint.extend(bytes.get(..read).unwrap_or_default());
        complaint.drain(..complaint.len().saturating_sub(COMPLAINT_MAX));
    } else {
        *stderr = None;
    }
}

/// How a try went whose talk `ended` so: where the other end just went, by ssh's exit `code` and
/// what it complained of.
fn how(ended: &Ended, stood: bool, code: Option<i32>, complaint: &str) -> Went {
    let held = |held| (How::Held(held), None);
    match ended {
        Ended::OtherVersion(theirs) if *theirs > MAIL_LINE_VERSION => held(AwayHeld::OlderHere),
        Ended::OtherVersion(_) => held(AwayHeld::OlderThere),
        Ended::Refused(why) | Ended::TheyRefused(why) if why.code == "connected_already" => {
            (How::ConnectedAlready, None)
        }
        Ended::TheyRefused(why) => held(match why.code.as_str() {
            "not_running" => AwayHeld::NotRunning,
            "name_taken" => AwayHeld::NameTaken,
            // Its own daemon couldn't be asked just then.
            "failed" => AwayHeld::Unreachable,
            _ => AwayHeld::Refused,
        }),
        Ended::Refused(why) => held(match why.code.as_str() {
            "another_computer" => AwayHeld::AnotherComputer,
            _ => AwayHeld::Refused,
        }),
        Ended::Silent | Ended::Behind | Ended::Stopping | Ended::Failed(_) => {
            held(AwayHeld::Unreachable)
        }
        // It is said anew at once.
        Ended::Anew => (How::Ended, None),
        Ended::Gone => match code {
            Some(SSH_FAILED) => failed(complaint),
            Some(NOT_RUNNING) => held(AwayHeld::NotRunning),
            _ if stood => (How::Ended, None),
            Some(NOT_FOUND) => held(AwayHeld::NoBazhen),
            Some(NOT_KNOWN) => held(AwayHeld::OlderThere),
            _ => (How::Held(AwayHeld::Unreachable), last_line(complaint)),
        },
    }
}

/// How ssh's line ends where the program that holds a key refused to use it.
const KEY_REFUSED: &str = "agent refused operation";

/// Why ssh itself failed, by what it complained of.
fn failed(complaint: &str) -> Went {
    let why = |line: &str| {
        // The person's own user and host may stand before it.
        let said = line.split_once(": ").map_or(line, |(_, said)| said);
        let refused = |line: &str| line.starts_with("Permission denied (");
        if line.starts_with("Host key verification failed") {
            Some(AwayHeld::HostUnknown)
        } else if refused(line)
            || refused(said)
            || line.contains("Too many authentication failures")
        {
            Some(AwayHeld::NotLetIn)
        } else {
            None
        }
    };
    let found = shown_lines(complaint).find_map(|line| Some((why(&line)?, line)));
    // Said just before: the key is there, and the program that holds it said no.
    let kept = |line: &String| line.ends_with(KEY_REFUSED);
    match found {
        Some((held @ AwayHeld::NotLetIn, line)) => {
            let said = shown_lines(complaint).find(kept).unwrap_or(line);
            (How::Held(held), Some(said))
        }
        Some((held, line)) => (How::Held(held), Some(line)),
        None => (How::Held(AwayHeld::Unreachable), last_line(complaint)),
    }
}

fn last_line(complaint: &str) -> Option<String> {
    shown_lines(complaint).last()
}

/// Each line of `complaint` that isn't blank, as it can be shown.
fn shown_lines(complaint: &str) -> impl Iterator<Item = String> {
    complaint
        .split(['\r', '\n'])
        .map(|line| one_line(line).chars().take(SAID_MAX_CHARS).collect())
        .filter(|line: &String| !line.is_empty())
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use bazhen_protocol::remote::RemoteRefusal;
    use futures_util::{SinkExt as _, StreamExt as _};

    use super::*;
    use crate::testing::TempDir;

    /// An environment in `dir`, where `ssh` is a program that does `script`, or isn't there.
    fn with_ssh(dir: &TempDir, script: Option<&str>) -> Env {
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        if let Some(script) = script {
            let ssh = bin.join("ssh");
            std::fs::write(&ssh, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = if script.is_some() {
            format!("{}:/usr/bin:/bin", bin.display())
        } else {
            bin.display().to_string()
        };
        [
            ("PATH", path.as_str()),
            ("HOME", dir.path().to_str().unwrap()),
            ("SSH_AUTH_SOCK", "/agent"),
            ("BAZHEN_HOME", "/secret"),
        ]
        .map(|(name, value)| (name.into(), value.into()))
        .into()
    }

    fn read(dir: &TempDir, file: &str) -> String {
        std::fs::read_to_string(Path::new(dir.path()).join(file)).unwrap()
    }

    /// Runs `ssh` as `script` says, answers each line it carries with itself, and says how it went
    /// once it ended by itself, with those lines.
    fn runs(script: &str) -> (Vec<String>, Went) {
        let dir = TempDir::new("away-ssh");
        let env = with_ssh(&dir, Some(script));
        crate::testing::runtime().block_on(async {
            let (mut call, says, lines) = call(&env, "my-mac").unwrap();
            let mut heard = Vec::new();
            let ended = call
                .carries(async {
                    let (mut says, mut lines) = (std::pin::pin!(says), std::pin::pin!(lines));
                    while let Some(Ok(line)) = lines.next().await {
                        heard.push(line.clone());
                        // One that has ended reads no more.
                        let _ = says.send(line).await;
                    }
                    Ended::Gone
                })
                .await;
            let by = Instant::now() + Duration::from_secs(8);
            let went = call.went(&ended, !heard.is_empty(), by).await;
            (heard, went)
        })
    }

    fn held(held: AwayHeld, said: Option<&str>) -> Went {
        (How::Held(held), said.map(str::to_owned))
    }

    #[test]
    fn runs_the_persons_ssh_with_its_own_options_and_nothing_of_bazhens_own() {
        let dir = TempDir::new("away-ssh-as");
        let env = with_ssh(
            &dir,
            Some("printf '%s\\n' \"$@\" > args; env > env; pwd > cwd; exit 3"),
        );
        crate::testing::runtime().block_on(async {
            let (mut call, says, lines) = call(&env, "me@my-mac").unwrap();
            drop((says, lines));
            assert_eq!(
                call.ends(Instant::now() + Duration::from_secs(8)).await,
                Some(3)
            );
        });
        // As docs/remote.md has it.
        let command = "-T -o IgnoreUnknown=* -o BatchMode=yes -o StrictHostKeyChecking=yes \
             -o ConnectTimeout=10 -o ServerAliveInterval=5 -o ServerAliveCountMax=2 \
             -o ForwardAgent=no -o ForwardX11=no -o Tunnel=no -o PermitLocalCommand=no \
             -o RemoteCommand=none -o ControlMaster=no -o ControlPath=none \
             -o ClearAllForwardings=yes -o SessionType=default -o StdinNull=no \
             -o ForkAfterAuthentication=no -o LogLevel=INFO -- me@my-mac \
             command -v bazhen > /dev/null && exec bazhen remote mail; \
             exec \"$SHELL\" -lc \"exec bazhen remote mail\"";
        let args = read(&dir, "args");
        assert_eq!(args.lines().collect::<Vec<_>>().join(" "), command);
        let env = read(&dir, "env");
        let has = |line: &str| env.lines().any(|set| set == line);
        assert!(
            has("SSH_AUTH_SOCK=/agent") && has("SSH_ASKPASS_REQUIRE=never"),
            "{env}"
        );
        assert!(!env.contains("BAZHEN_"), "{env}");
        let home = dir.path().canonicalize().unwrap();
        assert_eq!(read(&dir, "cwd").trim_end(), home.to_str().unwrap());
    }

    /// The pipe is open to children, as macOS has it between its opening and its marking. ssh runs
    /// for as long as its line stands, and whoever reads that pipe would wait for it.
    #[test]
    #[cfg(target_os = "macos")]
    fn holds_no_pipe_another_start_was_opening() {
        use std::io::Read as _;
        let dir = TempDir::new("away-ssh-pipe");
        let env = with_ssh(&dir, Some("cat > /dev/null"));
        let (mut ours, theirs) = std::io::pipe().unwrap();
        rustix::io::fcntl_setfd(&theirs, rustix::io::FdFlags::empty()).unwrap();
        crate::testing::runtime().block_on(async {
            let (mut call, says, lines) = call(&env, "my-mac").unwrap();
            drop(theirs);
            let (done, is_done) = std::sync::mpsc::channel();
            std::thread::spawn(move || done.send(ours.read_to_end(&mut Vec::new()).is_ok()));
            assert_eq!(is_done.recv_timeout(Duration::from_secs(3)), Ok(true));
            drop((says, lines));
            call.ends(Instant::now() + Duration::from_secs(8)).await;
        });
    }

    #[test]
    fn carries_lines_both_ways_past_what_a_login_prints() {
        let (heard, went) = runs(
            "printf 'Welcome bazhen-remote one\\nnoise\\nbazhen-remote two\\n'\n\
             read a; read b; echo \"bazhen-remote $a $b\"",
        );
        assert_eq!(heard, ["one", "two", "one two"]);
        assert_eq!(went, (How::Ended, None));
    }

    #[test]
    fn an_ssh_that_complains_without_end_is_still_heard_and_only_its_last_words_are_kept() {
        let (heard, went) = runs(
            "i=0; while [ $i -lt 3000 ]; do echo 'debug1: a line of forty characters or so' >&2; \
             i=$((i+1)); done\necho 'bazhen-remote one'; read a\n\
             echo 'ssh: connect to host my-mac port 22: Connection refused' >&2; exit 255",
        );
        assert_eq!(heard, ["one"]);
        let said = "ssh: connect to host my-mac port 22: Connection refused";
        assert_eq!(went, held(AwayHeld::Unreachable, Some(said)));
    }

    #[test]
    fn says_why_ssh_failed_by_its_exit_and_what_it_complained_of() {
        let gone = |stood, code, complaint: &str| how(&Ended::Gone, stood, code, complaint);
        let ssh = |complaint| gone(false, Some(255), complaint);
        for (complaint, why, said) in [
            (
                "me@my-mac: Permission denied (publickey).\r\n",
                AwayHeld::NotLetIn,
                "me@my-mac: Permission denied (publickey).",
            ),
            (
                "Permission denied (publickey,password).\n",
                AwayHeld::NotLetIn,
                "Permission denied (publickey,password).",
            ),
            (
                "Received disconnect from 10.0.0.2: 2: Too many authentication failures\nDisconnected\n",
                AwayHeld::NotLetIn,
                "Received disconnect from 10.0.0.2: 2: Too many authentication failures",
            ),
            (
                "@@@@@\nIt is also possible that a host key has just been changed.\n\
                 Host key verification failed.\r\n",
                AwayHeld::HostUnknown,
                "Host key verification failed.",
            ),
            (
                "banner\nssh: Could not resolve hostname my-mac: Name or service not known\n\n",
                AwayHeld::Unreachable,
                "ssh: Could not resolve hostname my-mac: Name or service not known",
            ),
            (
                "\u{1b}[31mred\u{1b}[0m\u{202e}\n",
                AwayHeld::Unreachable,
                "[31mred [0m",
            ),
        ] {
            assert_eq!(ssh(complaint), held(why, Some(said)), "{complaint}");
        }
        assert_eq!(ssh(""), held(AwayHeld::Unreachable, None));
        let long = ssh(&"a".repeat(4000)).1.unwrap();
        assert_eq!(long.len(), 300);
        // A line that stood and that ssh lost is lost, not ended by the other side.
        assert_eq!(
            gone(true, Some(255), "").0,
            How::Held(AwayHeld::Unreachable)
        );
    }

    #[test]
    fn says_what_the_other_side_lacks_by_how_its_command_ended() {
        let gone = |stood, code| how(&Ended::Gone, stood, code, "noise\n").0;
        assert_eq!(
            [
                gone(false, Some(127)),
                gone(false, Some(2)),
                gone(false, Some(3)),
                gone(true, Some(3)),
                gone(false, Some(0)),
                gone(false, None),
            ],
            [
                AwayHeld::NoBazhen,
                AwayHeld::OlderThere,
                AwayHeld::NotRunning,
                AwayHeld::NotRunning,
                AwayHeld::Unreachable,
                AwayHeld::Unreachable,
            ]
            .map(How::Held)
        );
        assert_eq!(
            [Some(0), Some(127), None].map(|code| gone(true, code)),
            [How::Ended; 3]
        );
    }

    #[test]
    fn says_which_of_the_two_bazhens_ended_the_talk_and_why() {
        let refused = |code: &str| RemoteRefusal {
            code: code.to_owned(),
            message: "theirs".to_owned(),
        };
        let went = |ended: Ended| {
            let (went, said) = how(&ended, false, None, "ssh's\n");
            assert_eq!(said, None, "{ended}: its words aren't ssh's");
            went
        };
        let ours = |code: &str| went(Ended::Refused(refused(code)));
        let theirs = |code: &str| went(Ended::TheyRefused(refused(code)));
        assert_eq!(
            [
                ours("another_computer"),
                ours("bad_line"),
                theirs("not_running"),
                theirs("name_taken"),
                theirs("failed"),
                theirs("what a later build says"),
                went(Ended::OtherVersion(MAIL_LINE_VERSION + 1)),
                went(Ended::OtherVersion(0)),
                went(Ended::Silent),
            ],
            [
                AwayHeld::AnotherComputer,
                AwayHeld::Refused,
                AwayHeld::NotRunning,
                AwayHeld::NameTaken,
                AwayHeld::Unreachable,
                AwayHeld::Refused,
                AwayHeld::OlderHere,
                AwayHeld::OlderThere,
                AwayHeld::Unreachable,
            ]
            .map(How::Held)
        );
        for already in [ours("connected_already"), theirs("connected_already")] {
            assert_eq!(already, How::ConnectedAlready);
        }
    }

    #[test]
    fn a_login_that_prints_without_end_is_given_up_on() {
        let (heard, went) = runs("yes | head -c 400000; echo 'bazhen-remote {}'");
        assert_eq!((heard, went), (vec![], held(AwayHeld::Refused, None)));
    }

    #[test]
    fn no_ssh_and_no_destination_are_said_and_start_nothing() {
        let dir = TempDir::new("away-no-ssh");
        let env = with_ssh(&dir, None);
        // Pipes are the runtime's to drive.
        crate::testing::runtime().block_on(async {
            let went = |to: &str| call(&env, to).err().unwrap();
            assert_eq!(went("my-mac"), held(AwayHeld::NoSsh, None));
            assert_eq!(went("-oProxyCommand=x").0, How::Held(AwayHeld::Unreachable));
        });
    }

    #[test]
    fn an_ssh_that_hangs_is_waited_for_no_longer_than_asked_and_ends_as_its_pipes_close() {
        let dir = TempDir::new("away-ssh-hangs");
        let env = with_ssh(&dir, Some("cat > /dev/null; echo over > over"));
        crate::testing::runtime().block_on(async {
            let (mut call, says, lines) = call(&env, "my-mac").unwrap();
            let soon = Instant::now() + Duration::from_millis(200);
            assert_eq!(call.ends(soon).await, None);
            assert!(Instant::now() >= soon);
            drop((says, lines));
            let by = Instant::now() + Duration::from_secs(8);
            assert_eq!(call.ends(by).await, Some(0));
        });
        assert_eq!(read(&dir, "over"), "over\n");
    }

    #[test]
    fn says_that_the_program_that_holds_the_key_refused_where_ssh_said_so_before() {
        let refused = "sign_and_send_pubkey: signing failed for ED25519 \"/home/me/.ssh/id\" from \
                       agent: agent refused operation";
        let denied = "me@mac: Permission denied (publickey).";
        let said = |complaint: &str| how(&Ended::Gone, false, Some(SSH_FAILED), complaint);
        let not_let_in = |line: &str| (How::Held(AwayHeld::NotLetIn), Some(line.to_owned()));
        assert_eq!(
            said(&format!("{refused}\r\n{denied}\r\n")),
            not_let_in(refused)
        );
        assert_eq!(said(denied), not_let_in(denied));
        // It got further with another key.
        let (held, _) = said(&format!("{refused}\nssh: connect to host mac: timed out"));
        assert_eq!(held, How::Held(AwayHeld::Unreachable));
    }
}
