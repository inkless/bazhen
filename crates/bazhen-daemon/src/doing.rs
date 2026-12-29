//! What a command says when the terminal it acts on can't be reached or served: the same words for
//! an agent and for a shell.

/// What a command was doing to an agent, or to a shell, when its runtime failed, for the words
/// its answer uses.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Doing {
    /// Asking whether a shell may be closed, before its close is recorded.
    Close,
    /// Finishing a close already recorded, which stands however this goes.
    Closing,
    Signal,
    /// A respawn or a relaunch.
    Start,
    /// Taking a shell's agent off its terminal.
    Unlink,
}

/// What a command acts on, for the nouns and next steps its answer words.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Subject {
    Agent,
    Shell,
}

impl Subject {
    const fn noun(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Shell => "shell",
        }
    }
}

impl Doing {
    /// The agent, as the command would have left it: "closed".
    pub(crate) const fn done(self) -> &'static str {
        match self {
            Self::Close | Self::Closing => "closed",
            Self::Signal => "signalled",
            Self::Start => "started again",
            Self::Unlink => "unlinked",
        }
    }

    /// What may be done once its holder's process has ended, or nothing for a close, which is
    /// finished then without being asked. A shell is restarted where an agent is relaunched.
    const fn after(self, subject: Subject) -> Option<&'static str> {
        match (subject, self) {
            (_, Self::Closing) => None,
            (Subject::Agent, _) => Some("relaunch it"),
            (Subject::Shell, Self::Close) => Some("close it again, or restart it"),
            (Subject::Shell, _) => Some("restart it, or close it"),
        }
    }
}

/// Why `noun` `id`'s command can't be done: its terminal runs on a holder this version of Bazhen
/// can't serve.
pub(crate) fn unservable_words(
    subject: Subject,
    id: &str,
    doing: Doing,
    protocol: &[String],
    holder_pid: Option<u64>,
) -> String {
    let holder = holder_pid.map_or_else(
        || "its holder".to_owned(),
        |pid| format!("its holder, pid {pid},"),
    );
    let then = doing
        .after(subject)
        .map_or_else(String::new, |then| format!(". Once it has, {then}."));
    format!(
        "{} {id}'s terminal runs on a holder that speaks only {}, which this version of Bazhen doesn't, so it can't be {} from here: {holder} keeps running until its process is ended{then}",
        subject.noun(),
        protocol.join(", "),
        doing.done(),
    )
}

/// Why `noun` `id`'s command can't be done: its terminal is no longer where it ran, which may
/// still be running it.
pub(crate) fn unconfirmed_words(subject: Subject, id: &str, doing: Doing) -> String {
    let noun = subject.noun();
    match doing {
        Doing::Close => format!(
            "{noun} {id}'s terminal is no longer where it ran, but what ran it may still be running it; close it with force to record it closed anyway"
        ),
        Doing::Closing => format!(
            "{noun} {id}'s terminal is no longer where it ran, but what ran it may still be running it"
        ),
        Doing::Signal | Doing::Start | Doing::Unlink => format!(
            "{noun} {id}'s terminal is no longer where it ran, but what ran it may still be running it, so it can't be {}; close it, and if its close is refused the same way, close it with force to record it closed",
            doing.done()
        ),
    }
}
