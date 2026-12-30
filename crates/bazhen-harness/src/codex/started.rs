//! Where the server is that a launcher's command started: only the command knows the Codex home it
//! gives Codex, so it is read from what Codex's own start prints.

use serde_json::Value;

/// The end of a control socket's path, after the Codex home it is of.
const SOCKET: &str = "/app-server-control/app-server-control.sock";

/// What the start is to print, for a refusal to say; what it did print may hold anything of the
/// user's, so none of it is quoted.
pub(super) const EXPECTED: &str = "its output isn't the one line of JSON with Codex's \
     `socketPath` that `codex app-server daemon start` prints";

/// What Codex says of a start by the `codex` program alone, as its releases have it too, without the
/// package around it that the server is installed from.
const ALONE: &str = "no complete local package";

/// Why Codex's server can't start, from what its failed start printed on `stderr`, in one line: its
/// error and what caused it, without the log of the start before it. None where it names no error.
pub(super) fn read_refused(stderr: &str) -> Option<String> {
    let mut lines = stderr
        .lines()
        .skip_while(|line| !line.starts_with("Error: "));
    let error = lines.next()?.strip_prefix("Error: ")?;
    let causes = lines
        .map(str::trim)
        .take_while(|line| *line != "Stack backtrace:")
        .filter(|line| !line.is_empty() && *line != "Caused by:")
        .map(|line| match line.split_once(": ") {
            // Several causes are numbered.
            Some((n, cause)) if n.bytes().all(|b| b.is_ascii_digit()) => cause,
            _ => line,
        });
    let why = std::iter::once(error).chain(causes).collect::<Vec<_>>();
    let why = why.join(": ");
    let advice = if why.contains(ALONE) {
        ". This is the `codex` program alone: install Codex with npm, Homebrew or its own installer \
         in its place"
    } else {
        ""
    };
    Some(format!("Codex's server can't start: {why}{advice}"))
}

/// What a start's output says of the server.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Started {
    /// Its Codex home.
    pub(super) home: String,
    /// Whether this start started it, rather than found it running.
    pub(super) new: bool,
}

/// What a start's output, `stdout`, says, or none where it is anything but that one line.
pub(super) fn read_started(stdout: &str) -> Option<Started> {
    let line = stdout.trim_end();
    if line.contains('\n') {
        return None;
    }
    let answer: Value = serde_json::from_str(line).ok()?;
    let home = home_of(answer.get("socketPath")?.as_str()?)?.to_owned();
    let new = answer.get("status").and_then(Value::as_str) == Some("started");
    Some(Started { home, new })
}

/// The Codex home whose server listens on `socket`, none for a path no Codex home has.
pub(super) fn home_of(socket: &str) -> Option<&str> {
    let home = socket.strip_suffix(SOCKET)?;
    let plain = !home.contains(char::is_control);
    (home.starts_with('/') && plain).then_some(home)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::launch::control_socket;

    #[test]
    fn reads_the_codex_home_from_the_one_line_a_start_prints() {
        let line = r#"{"status":"started","socketPath":"/w/codex/app-server-control/app-server-control.sock"}"#;
        let found = line.replace("started", "alreadyRunning");
        let read = [line.to_owned(), format!("{line}\n"), found].map(|out| read_started(&out));
        let of = |new| {
            let home = "/w/codex".to_owned();
            Some(Started { home, new })
        };
        assert_eq!(read, [of(true), of(true), of(false)]);
    }

    #[test]
    fn reads_no_home_from_anything_a_command_prints_around_or_in_place_of_that_line() {
        let line = r#"{"socketPath":"/w/app-server-control/app-server-control.sock"}"#;
        let outputs = [
            String::new(),
            "ready".to_owned(),
            format!("logging in\n{line}\n"),
            format!("{line}\n{line}\n"),
            format!("{line}\ndone"),
            r#"{"socketPath":7}"#.to_owned(),
            r#"{"socketPath":"/w/other.sock"}"#.to_owned(),
            r#"{"socketPath":"w/app-server-control/app-server-control.sock"}"#.to_owned(),
            r#"{"socketPath":"/w\n/app-server-control/app-server-control.sock"}"#.to_owned(),
        ];
        let read: Vec<_> = outputs.iter().filter_map(|out| read_started(out)).collect();
        assert_eq!(read, vec![]);
    }

    #[test]
    fn says_in_one_line_why_the_server_cant_start_leaving_out_the_starts_own_log() {
        let log = "Installing daemon from CLI version 0.180.0 into /h/packages...\n\
                   {\"stage\":\"process_spawn\",\"outcome\":\"succeeded\",\"failure\":null}\n";
        let plain = "Error: no room on the disk\n";
        let caused =
            "Error: failed to start\n\nCaused by:\n    0: can't write it\n    1: no room\n";
        let read = [plain.to_owned(), format!("{log}{plain}"), caused.to_owned()]
            .map(|stderr| read_refused(&stderr));
        let of = |why: &str| Some(format!("Codex's server can't start: {why}"));
        assert_eq!(
            read,
            [
                of("no room on the disk"),
                of("no room on the disk"),
                of("failed to start: can't write it: no room"),
            ]
        );
        assert_eq!(read_refused("killed\n"), None);
    }

    #[test]
    fn says_which_installs_have_the_package_a_codex_alone_lacks() {
        let stderr = "Error: this CLI has no complete local package; install a packaged Codex CLI \
                      or use the standalone installer\n";
        assert_eq!(
            read_refused(stderr).unwrap(),
            "Codex's server can't start: this CLI has no complete local package; install a \
             packaged Codex CLI or use the standalone installer. This is the `codex` program \
             alone: install Codex with npm, Homebrew or its own installer in its place"
        );
    }

    #[test]
    fn finds_the_home_of_the_socket_codex_has_there() {
        assert_eq!(home_of(&control_socket("/w/codex")), Some("/w/codex"));
    }
}
