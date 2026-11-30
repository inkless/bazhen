//! `scripts/xtask.sh bench-hook`: what the hook client adds to every hook a harness runs. It
//! times `sh -c '<client> PreToolUse'` against a stub daemon socket, minus a bare `sh -c true`
//! (foundation-design §5.6 sets the budget at under 10 ms). Harnesses run each hook through a
//! shell, so both sides pay for it. With a path, it times that client; with `--check`, it judges
//! the release hook client and CLI, and that a client slowed past the budget fails.

mod verdict;

use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::{Duration, Instant};

use bazhen_rails::{Env, remove_own_link, root_of};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::Command;
use tokio::task::JoinSet;

use verdict::{
    BUDGET_MS, MEASURE_SECS, PAIRS, Pairs, Samples, Verdict, failure, inconclusive, judge,
    overloaded, report,
};

/// A timed run taking longer than this has hung: the client's own deadline is 10 min. Only a
/// backstop; one slow run (an exec this machine stalled) is an outlier the verdict ignores.
const HANG: Duration = Duration::from_secs(30);
/// The client's first run after a build pays the OS's one-time check of the new binary (on
/// macOS, seconds under load), so it runs once, untimed and with room to spare, before any pair.
const PRIME: Duration = Duration::from_secs(60);
/// Pairs run and thrown away first: the first runs pay for cold caches, not for the client.
const WARM_UP: usize = 5;
/// A hook's input, as a harness sends it for a Bash tool call.
const PAYLOAD: &str = concat!(
    r#"{"session_id":"3f0c1a4e-5b6d-4c7e-8f90-a1b2c3d4e5f6","#,
    r#""prompt_id":"9a8b7c6d-5e4f-4a3b-2c1d-0e9f8a7b6c5d","hook_event_name":"PreToolUse","#,
    r#""tool_name":"Bash","tool_input":{"command":"ls -la","description":"List files"}}"#
);
/// The daemon's reply to a hook it lets through, with nothing to print.
const QUIET: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-type: application/vnd.bazhen.hook-reply\r\n\
content-length: 0\r\nbazhen-exit-code: 0\r\nbazhen-offered: \r\nbazhen-stdout-bytes: 0\r\n\r\n";

/// Whether `request` has arrived whole: its head, and as many body bytes as it declares.
fn whole(request: &[u8]) -> bool {
    let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(request.get(..end).unwrap_or_default()).to_lowercase();
    let length = head
        .split("\r\n")
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|n| n.trim().parse::<usize>().ok())
        .unwrap_or(0);
    request.len() >= end + 4 + length
}

/// Answers once the whole request has arrived, as the daemon does.
async fn answer(mut conn: UnixStream) {
    let mut request = Vec::new();
    let mut chunk = [0_u8; 4096];
    while !whole(&request) {
        match conn.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => request.extend_from_slice(chunk.get(..n).unwrap_or_default()),
        }
    }
    // A client gone before its answer is the client's to report.
    conn.write_all(QUIET).await.ok();
    conn.shutdown().await.ok();
}

/// Answers each connection until it is dropped, which ends every answer still running.
async fn serve(listener: UnixListener) {
    let mut answers = JoinSet::new();
    while let Ok((conn, _)) = listener.accept().await {
        while answers.try_join_next().is_some() {}
        answers.spawn(answer(conn));
    }
}

/// Runs `argv` with `env` and the payload on its stdin, and returns its wall time in ms, or None
/// when the measurement's own deadline (`left`) cut it short.
async fn time(
    argv: &[&str],
    env: &[(&str, OsString)],
    left: Duration,
    hang: Duration,
) -> Result<Option<f64>, String> {
    let (program, rest) = argv.split_first().ok_or("nothing to run")?;
    let start = Instant::now();
    let mut child = Command::new(program)
        .args(rest)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    let mut stdin = child.stdin.take();
    let ran = async {
        if let Some(input) = stdin.as_mut() {
            // `sh -c true` exits without reading its input, so the write can find the pipe closed.
            match input.write_all(PAYLOAD.as_bytes()).await {
                Err(e) if e.kind() != io::ErrorKind::BrokenPipe => return Err(e),
                _ => {}
            }
        }
        drop(stdin.take());
        child.wait().await
    };
    let limit = hang.min(left);
    let shown = argv.join(" ");
    match tokio::time::timeout(limit, ran).await {
        Ok(Ok(status)) if status.code().is_some() => Ok(Some(start.elapsed().as_secs_f64() * 1e3)),
        Ok(Err(e)) => Err(format!("{shown}: {e}")),
        // Timed out, or a signal from elsewhere ended it.
        ended => {
            if ended.is_err() {
                child.kill().await.map_err(|e| format!("{shown}: {e}"))?;
            }
            if left < hang {
                Ok(None)
            } else {
                Err(format!("{shown} hung, and was killed"))
            }
        }
    }
}

/// A folder of its own under /tmp, short enough for a socket path on macOS.
fn scratch(name: &str) -> io::Result<PathBuf> {
    let dir = Path::new("/tmp").join(format!("bz-bench-{}-{name}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&dir)?;
    Ok(dir)
}

/// Times `client`, given `argument`, and the floor alternately, so a change in the machine's
/// load hits both sides alike, until the samples settle the verdict or the measurement's time
/// runs out.
async fn measure(client: &Path, argument: &str, pairs: Pairs) -> Result<Verdict, String> {
    let deadline = Instant::now() + Duration::from_secs(MEASURE_SECS);
    let left = || deadline.saturating_duration_since(Instant::now());
    let dir = scratch("stub").map_err(|e| format!("/tmp: {e}"))?;
    let socket = dir.join("bazhen.sock");
    let measured = async {
        let listener =
            UnixListener::bind(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
        let mut server = JoinSet::new();
        server.spawn(serve(listener));
        let env = [
            ("PATH", std::env::var_os("PATH").unwrap_or_default()),
            ("BAZHEN_AGENT_ID", "agent_bench".into()),
            ("BAZHEN_SOCKET", socket.clone().into_os_string()),
            ("BZ_HOOK_CLIENT", client.as_os_str().to_owned()),
            ("BZ_HOOK_EVENT", argument.into()),
        ];
        let run = ["sh", "-c", r#""$BZ_HOOK_CLIENT" "$BZ_HOOK_EVENT""#];
        let floor = ["sh", "-c", "true"];
        let mut samples = Samples::default();
        let mut in_time = time(&run, &env, left(), PRIME).await?.is_some();
        let mut i = 0;
        while in_time && (i < WARM_UP || !judge(&samples, pairs).conclusive) {
            let floor_ms = time(&floor, &env, left(), HANG).await?;
            let client_ms = match floor_ms {
                Some(_) => time(&run, &env, left(), HANG).await?,
                None => None,
            };
            match (floor_ms, client_ms) {
                (Some(f), Some(c)) if i >= WARM_UP => {
                    samples.floor.push(f);
                    samples.client.push(c);
                }
                (Some(_), Some(_)) => {}
                _ => in_time = false,
            }
            i += 1;
        }
        server.abort_all();
        Ok(judge(&samples, pairs))
    }
    .await;
    // A folder left in /tmp is no reason to fail the verdict.
    fs::remove_dir_all(&dir).ok();
    measured
}

/// The 1-minute load average, from `/proc/loadavg`'s text or `sysctl -n vm.loadavg`'s
/// (`{ 1.23 1.45 1.67 }`).
fn first_load(text: &str) -> Option<f64> {
    text.split_whitespace()
        .find(|word| *word != "{")
        .and_then(|word| word.parse().ok())
}

fn load_average() -> f64 {
    let text = fs::read_to_string("/proc/loadavg").ok().or_else(|| {
        std::process::Command::new("sysctl")
            .args(["-n", "vm.loadavg"])
            .stdin(Stdio::null())
            .output()
            .ok()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
    });
    text.as_deref().and_then(first_load).unwrap_or(0.0)
}

fn host_overloaded(on_ci: bool) -> Option<String> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    overloaded(on_ci, load_average(), cores)
}

/// How one check came out: passed, skipped with the excuse, or failed with what it judged.
#[derive(Debug, PartialEq)]
enum Outcome {
    Passed,
    Skipped(String),
    Failed(String),
}

/// Judges `client` within budget, unless this machine is excused from timing it.
async fn within_budget(client: &Path, argument: &str, on_ci: bool) -> Result<Outcome, String> {
    if let Some(why) = host_overloaded(on_ci) {
        return Ok(Outcome::Skipped(why));
    }
    let v = measure(client, argument, PAIRS).await?;
    if let Some(why) = inconclusive(&v, on_ci) {
        return Ok(Outcome::Skipped(why));
    }
    Ok(failure(&v).map_or(Outcome::Passed, Outcome::Failed))
}

/// Judges a client 20 ms slower than `client` over budget.
async fn catches_a_slow_client(client: &Path) -> Result<Outcome, String> {
    let dir = scratch("slow").map_err(|e| format!("/tmp: {e}"))?;
    let slow = dir.join("slow");
    let script = format!(
        "#!/bin/sh\nsleep 0.02\nexec '{}' \"$@\"\n",
        client.display()
    );
    let judged = async {
        fs::write(&slow, script).map_err(|e| format!("{}: {e}", slow.display()))?;
        fs::set_permissions(&slow, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", slow.display()))?;
        measure(&slow, "PreToolUse", Pairs { min: 5, max: 20 }).await
    }
    .await;
    fs::remove_dir_all(&dir).ok();
    let v = judged?;
    Ok(if v.within_budget {
        Outcome::Failed(format!("a client 20 ms slower passed: {}", report(&v)))
    } else {
        Outcome::Passed
    })
}

/// The `--check` run: each check's name and outcome.
async fn check(root: &Path, on_ci: bool) -> Result<Vec<(String, Outcome)>, String> {
    let release = root.join("target").join("release");
    let hook = release.join("bazhen-hook");
    // The CLI agents run on nearly every turn, against the hook's stub daemon: one call over the
    // socket, and an answer it refuses, so what is timed is its start, the exchange and its exit.
    let cli = release.join("bazhen");
    let under = format!("adds under {BUDGET_MS} ms over a bare sh -c true");
    Ok(vec![
        (
            format!("hook client {under}"),
            within_budget(&hook, "PreToolUse", on_ci).await?,
        ),
        (
            "catches a client over budget".to_owned(),
            catches_a_slow_client(&hook).await?,
        ),
        (
            format!("CLI {under}"),
            within_budget(&cli, "agents", on_ci).await?,
        ),
    ])
}

fn shown(outcomes: &[(String, Outcome)]) -> (String, bool) {
    let mut lines = Vec::new();
    let mut failed = false;
    for (name, outcome) in outcomes {
        lines.push(match outcome {
            Outcome::Passed => format!("ok {name}\n"),
            Outcome::Skipped(why) => format!("skip {name}: {why}\n"),
            Outcome::Failed(why) => {
                failed = true;
                format!("FAIL {name}: {why}\n")
            }
        });
    }
    (lines.concat(), failed)
}

fn run(root: &Path, args: &[OsString], on_ci: bool) -> Result<(String, bool), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("tokio: {e}"))?;
    match args {
        [flag] if flag == "--check" => Ok(shown(&runtime.block_on(check(root, on_ci))?)),
        [] | [_] => {
            let client = args.first().map_or_else(
                || root.join("target").join("release").join("bazhen-hook"),
                PathBuf::from,
            );
            let v = runtime.block_on(measure(&client, "PreToolUse", PAIRS))?;
            Ok((format!("{}\n", report(&v)), failure(&v).is_some()))
        }
        _ => Err("takes a client's path, --check, or nothing.".to_owned()),
    }
}

fn main() -> ExitCode {
    let env: Env = std::env::vars_os().collect();
    let mut stderr = io::stderr().lock();
    let Some(root) = root_of(&env) else {
        // Nowhere left to report a write to stderr that failed.
        writeln!(stderr, "bench-hook: run it as make bench-hook.").ok();
        return ExitCode::from(2);
    };
    remove_own_link(&env, &root);
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match run(&root, &args, env.contains_key(OsStr::new("CI"))) {
        Ok((said, failed)) => {
            write!(io::stdout().lock(), "{said}").ok();
            if failed {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(why) => {
            writeln!(stderr, "bench-hook: {why}").ok();
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_tokio<T>(run: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(run)
    }

    #[test]
    fn a_run_is_timed_with_the_payload_on_its_stdin_or_none_read() {
        let dir = scratch("payload").unwrap();
        let out = dir.join("payload");
        let env = [
            ("PATH", std::env::var_os("PATH").unwrap()),
            ("OUT", out.clone().into_os_string()),
        ];
        let long = Duration::from_secs(60);
        let read = on_tokio(time(&["sh", "-c", r#"cat > "$OUT""#], &env, long, long));
        let unread = on_tokio(time(&["sh", "-c", "true"], &env, long, long));
        let got = fs::read_to_string(&out);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            (
                read.map(|ms| ms.is_some()),
                unread.map(|ms| ms.is_some()),
                got.unwrap()
            ),
            (Ok(true), Ok(true), PAYLOAD.to_owned())
        );
    }

    #[test]
    fn a_run_past_its_hang_limit_is_killed_and_fails_the_measurement() {
        let env = [("PATH", std::env::var_os("PATH").unwrap())];
        let start = Instant::now();
        let ran = on_tokio(time(
            &["sh", "-c", "exec sleep 20"],
            &env,
            Duration::from_secs(60),
            Duration::from_millis(200),
        ));
        assert_eq!(
            (ran, start.elapsed() < Duration::from_secs(10)),
            (
                Err("sh -c exec sleep 20 hung, and was killed".to_owned()),
                true
            )
        );
    }

    #[test]
    fn a_run_the_measurement_s_deadline_cuts_short_is_no_sample_and_no_failure() {
        let env = [("PATH", std::env::var_os("PATH").unwrap())];
        let start = Instant::now();
        let ran = on_tokio(time(
            &["sh", "-c", "exec sleep 20"],
            &env,
            Duration::from_millis(200),
            Duration::from_secs(30),
        ));
        assert_eq!(
            (ran, start.elapsed() < Duration::from_secs(10)),
            (Ok(None), true)
        );
    }

    #[test]
    fn judges_a_client_twenty_ms_slower_than_a_quick_one_over_budget() {
        let quick = Path::new("true");
        let v = on_tokio(measure(quick, "PreToolUse", Pairs { min: 5, max: 20 })).unwrap();
        let caught = on_tokio(catches_a_slow_client(quick)).unwrap();
        assert_eq!(
            (v.within_budget, caught),
            (true, Outcome::Passed),
            "{}",
            report(&v)
        );
    }

    #[test]
    fn the_stub_answers_as_the_daemon_does_a_hook_it_lets_through_quietly() {
        assert_eq!(
            format!("{:?}", bazhen_hook::parse_reply(QUIET)),
            "Some(Reply { exit_code: 0, offered: [], stdout: [], stderr: [] })"
        );
    }

    #[test]
    fn a_request_is_whole_once_its_head_and_declared_body_have_arrived() {
        let head = b"POST /hook HTTP/1.1\r\nContent-Length: 3\r\n\r\n".to_vec();
        let with = |body: &[u8]| [head.as_slice(), body].concat();
        assert_eq!(
            [
                whole(&head[..head.len() - 1]),
                whole(&with(b"ab")),
                whole(&with(b"abc")),
                whole(b"GET / HTTP/1.1\r\n\r\n"),
            ],
            [false, false, true, true]
        );
    }

    #[test]
    fn reads_the_one_minute_load_from_linux_and_macos() {
        assert_eq!(
            [
                first_load("0.52 0.58 0.59 1/987 12345\n"),
                first_load("{ 1.23 1.45 1.67 }\n"),
                first_load(""),
            ],
            [Some(0.52), Some(1.23), None]
        );
    }

    #[test]
    fn a_check_fails_only_on_a_failed_case_and_shows_each() {
        let outcomes = |last| {
            vec![
                ("a".to_owned(), Outcome::Passed),
                ("b".to_owned(), Outcome::Skipped("load".to_owned())),
                ("c".to_owned(), last),
            ]
        };
        assert_eq!(
            [
                shown(&outcomes(Outcome::Passed)),
                shown(&outcomes(Outcome::Failed("slow".to_owned())))
            ],
            [
                ("ok a\nskip b: load\nok c\n".to_owned(), false),
                ("ok a\nskip b: load\nFAIL c: slow\n".to_owned(), true),
            ]
        );
    }

    mod properties {
        use proptest::prelude::*;

        use super::super::whole;

        proptest! {
            // Whatever a client sends, the stub reads it without a panic, and waits for exactly
            // the body a well-formed head declares.
            #[test]
            fn a_request_is_whole_exactly_once_its_declared_body_has_arrived(
                junk in proptest::collection::vec(any::<u8>(), 0..256),
                declared in 0_usize..64,
                sent in 0_usize..64,
            ) {
                whole(&junk);
                let head = format!("POST /hook HTTP/1.1\r\nContent-Length: {declared}\r\n\r\n");
                let request = [head.as_bytes(), &vec![b'x'; sent]].concat();
                prop_assert_eq!(whole(&request), sent >= declared);
            }
        }
    }
}
