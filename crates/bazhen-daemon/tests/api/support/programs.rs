//! Stand-in programs: a `claude` on the daemon's PATH and a `$SHELL`, each of which runs a program a
//! test queued in place of Claude Code or the user's shell, once.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use super::{Res, wait_until};

/// `arg` quoted for sh, as one word.
pub(crate) fn shell_word(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', r"'\''"))
}

/// The shell a login session's `$SHELL` names, as the daemon would run it: `/bin/sh` if none.
pub(crate) fn login_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| shell.starts_with('/'))
        .unwrap_or_else(|| "/bin/sh".to_owned())
}

/// The directory of stand-ins under a daemon's home, with the queue they take programs from.
#[derive(Debug, Clone)]
pub(crate) struct Programs {
    dir: PathBuf,
}

impl Programs {
    /// Writes the stand-ins under `home`: a `claude` that runs a queued program as an agent's
    /// process or else `claude`, and a `shell` that runs one as a shell terminal's process or else
    /// `shell`. A queued script is claimed by a rename, which only one launch can win, under the id
    /// of the agent or terminal that won it. Only an agent claims a `claude` script, and only a
    /// shell terminal a shell's: an agent's process, or a shell started outside a terminal, runs
    /// `shell`.
    pub(crate) fn lay_out(home: &Path, claude: &str, shell: &str) -> Res<Self> {
        let dir = home.join("programs");
        fs::create_dir_all(&dir)?;
        let at = |name: &str| shell_word(&dir.join(name).display().to_string());
        let quoted = shell_word(&dir.display().to_string());
        write_script(
            &dir.join("claude"),
            &format!(
                "#!/bin/sh\n\
                 if [ -n \"${{BAZHEN_AGENT_ID-}}\" ] &&\n\
                 \x20 mv {next} {quoted}\"/taken-$BAZHEN_AGENT_ID\" 2>/dev/null; then\n\
                 \x20 exec /bin/sh {quoted}\"/taken-$BAZHEN_AGENT_ID\" \"$@\"\n\
                 fi\n\
                 exec {claude} \"$@\"\n",
                next = at("next"),
                claude = shell_word(claude),
            ),
        )?;
        let taken = format!("{quoted}\"/taken-$BAZHEN_TERMINAL_ID\"");
        write_script(
            &dir.join("shell"),
            &format!(
                "#!/bin/sh\n\
                 if [ -n \"${{BAZHEN_TERMINAL_ID-}}\" ] && [ -z \"${{BAZHEN_AGENT_ID-}}\" ] &&\n\
                 \x20 mv {next} {taken} 2>/dev/null; then\n\
                 \x20 exec /bin/sh {taken}\n\
                 fi\n\
                 exec {shell} \"$@\"\n",
                next = at("next-shell"),
                shell = shell_word(shell),
            ),
        )?;
        Ok(Self { dir })
    }

    /// The directory to put first on the daemon's PATH.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The `$SHELL` to give the daemon.
    pub(crate) fn shell(&self) -> PathBuf {
        self.dir.join("shell")
    }

    /// Queues `argv` for the next agent the daemon launches; `launch` launches one and answers its
    /// id, which must be the agent that took it.
    pub(crate) fn as_next_agent(
        &self,
        argv: &[&str],
        launch: impl FnOnce() -> Res<String>,
    ) -> Res<String> {
        self.queued("next", "", argv, launch)
    }

    /// As `as_next_agent`, with the program first telling the daemon, through `hook`, that a
    /// prompt was submitted in the session the launch gave it, as Claude Code's hook does from
    /// inside its terminal: the sign of life that makes the agent run.
    pub(crate) fn as_next_running_agent(
        &self,
        hook: &Path,
        argv: &[&str],
        launch: impl FnOnce() -> Res<String>,
    ) -> Res<String> {
        let report = format!(
            "for arg; do [ \"${{prev-}}\" = --session-id ] && session=$arg; prev=$arg; done\n\
             printf '{{\"session_id\":\"%s\",\"prompt\":\"\",\"prompt_id\":\"p-0\"}}' \"$session\" |\n\
             \x20 {} UserPromptSubmit\n",
            shell_word(&hook.display().to_string())
        );
        self.queued("next", &report, argv, launch)
    }

    /// Queues `argv` for the next shell the daemon opens, which runs it in place of the shell;
    /// `open` opens it and answers its terminal's id, which must be the terminal that took it.
    pub(crate) fn as_next_shell(
        &self,
        argv: &[&str],
        open: impl FnOnce() -> Res<String>,
    ) -> Res<String> {
        self.queued("next-shell", "", argv, open)
    }

    /// Queues `argv` in `queue`, after `prelude`, runs `open`, and answers the id it answered once
    /// the program has gone to it. The stand-in runs the queued script with the arguments it was
    /// given, which `prelude` may read. If it went nowhere the queue is emptied, since a program
    /// left queued would run in place of the next Claude Code or shell.
    fn queued(
        &self,
        queue: &str,
        prelude: &str,
        argv: &[&str],
        open: impl FnOnce() -> Res<String>,
    ) -> Res<String> {
        let next = self.dir.join(queue);
        let words: Vec<String> = argv.iter().map(|arg| shell_word(arg)).collect();
        fs::write(&next, format!("{prelude}exec {}\n", words.join(" ")))?;
        let id = open().and_then(|id| {
            wait_until("a launch to take the program", || Ok(!next.exists()))?;
            Ok(id)
        });
        let id = match id {
            Ok(id) => id,
            Err(e) => {
                let _ = fs::remove_file(&next);
                return Err(e);
            }
        };
        if !self.dir.join(format!("taken-{id}")).exists() {
            return Err(format!("another launch took the program meant for {id}").into());
        }
        Ok(id)
    }
}

fn write_script(path: &Path, text: &str) -> Res<()> {
    fs::write(path, text)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}
