//! What becomes of a close that couldn't be finished at once. It is recorded before its terminal is
//! touched and never taken back, so its answer says that it stands and what finishes it: the
//! agents' watch, or the shells' tick.

use std::fmt;

use bazhen_protocol::ids::TerminalId;

use crate::terminals::TerminalError;

/// What finishes most closes, said by itself or after why it wasn't yet.
const ANSWERS: &str = "Bazhen finishes the close by itself once the terminal answers.";
/// The same, where nothing shows whether the terminal started.
const ANSWERS_OR_UNSTARTED: &str = "Bazhen finishes the close by itself once the terminal answers, \
                                    or once it is clear that it never started.";
const RETRIED: &str = "Bazhen tries again every few seconds.";
const FORCE: &str = "To record it closed now anyway, close it with force.";

/// How a close that stands is finished. Where force may record it closed meanwhile, `shell` is the
/// shell's id, or none for an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stays {
    /// By a later try, once what runs the terminal answers.
    Answers,
    /// The same, or by force.
    AnswersOrForced { shell: Option<TerminalId> },
    /// The same, where nothing shows whether the terminal started at all.
    AnswersOrUnstarted { shell: Option<TerminalId> },
    /// Only once what runs the terminal has ended: no try gets past it.
    Ends,
    /// By a later try, after a failure of the daemon's own.
    Retried,
    /// As `Answers`, of the shells of an agent that has closed.
    ShellsAnswer,
    /// As `Retried`, of the shells of an agent that has closed.
    ShellsRetried,
    /// As `Answers`, told to an agent, which can neither force it nor end a process.
    AsksHuman,
}

impl Stays {
    /// How the close of `shell`, or of an agent for none, whose terminal couldn't be closed for
    /// `cause` is finished. A shell is closed only where it was recorded to run, so one whose
    /// holder has changed waits for that to end; an agent is closed wherever the runtime finds it.
    pub(crate) fn after(shell: Option<&TerminalId>, cause: &TerminalError) -> Self {
        match (shell, cause) {
            (_, TerminalError::Unservable { .. })
            | (
                Some(_),
                TerminalError::Stale(_) | TerminalError::Gone(_) | TerminalError::ProcessState(_),
            ) => Self::Ends,
            (_, TerminalError::Unconfirmed(_)) => Self::AnswersOrForced {
                shell: shell.cloned(),
            },
            _ => Self::Answers,
        }
    }

    /// What finishes the close, for a page that says by itself that it is still closing and leaves
    /// out why. A page has a way to force an agent's close, but not every shell's, so it names the
    /// command for those.
    pub(crate) fn alone(&self) -> String {
        let forced = |shell: &Option<TerminalId>| match shell {
            None => FORCE.to_owned(),
            Some(id) => format!(
                "To record it closed now anyway: bazhen shells close {} --force",
                id.as_str()
            ),
        };
        match self {
            Self::Answers | Self::AsksHuman => ANSWERS.to_owned(),
            Self::AnswersOrForced { shell } => format!("{ANSWERS} {}", forced(shell)),
            Self::AnswersOrUnstarted { shell } => {
                format!("{ANSWERS_OR_UNSTARTED} {}", forced(shell))
            }
            Self::Ends => {
                "Bazhen records it closed once the process that runs it has ended.".to_owned()
            }
            Self::Retried | Self::ShellsRetried => RETRIED.to_owned(),
            Self::ShellsAnswer => {
                "Bazhen finishes the close by itself once its shells' terminals answer.".to_owned()
            }
        }
    }
}

/// As the answer says it after why the close wasn't finished yet.
impl fmt::Display for Stays {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Answers => write!(f, "It stays closing. {ANSWERS}"),
            Self::AnswersOrForced { .. } => write!(f, "It stays closing. {ANSWERS} {FORCE}"),
            Self::AnswersOrUnstarted { .. } => {
                write!(f, "It stays closing. {ANSWERS_OR_UNSTARTED} {FORCE}")
            }
            Self::Ends => f.write_str(
                "It stays closing. Bazhen records it closed once that process has ended.",
            ),
            Self::Retried => write!(f, "It stays closing: {RETRIED}"),
            Self::ShellsAnswer => f.write_str(
                "They stay closing. Bazhen finishes that by itself once their terminals answer.",
            ),
            Self::ShellsRetried => f.write_str(RETRIED),
            Self::AsksHuman => write!(
                f,
                "{ANSWERS} If it stays so, only the human can settle it: ask them."
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";

    #[test]
    fn says_of_each_failure_after_which_a_close_stands_what_finishes_it() {
        let id = TerminalId::parse(ID).unwrap();
        let causes = || {
            [
                TerminalError::Unreachable("x".to_owned()),
                TerminalError::Unconfirmed("x".to_owned()),
                TerminalError::Unservable {
                    protocol: Vec::new(),
                    holder_pid: None,
                },
                TerminalError::Stale("x".to_owned()),
            ]
        };
        let said = |shell| causes().map(|cause| Stays::after(shell, &cause).to_string());
        let answers =
            "It stays closing. Bazhen finishes the close by itself once the terminal answers.";
        let forced = format!("{answers} To record it closed now anyway, close it with force.");
        let ends = "It stays closing. Bazhen records it closed once that process has ended.";
        assert_eq!(
            [said(None), said(Some(&id))],
            [
                [answers, &forced, ends, answers].map(str::to_owned),
                [answers, &forced, ends, ends].map(str::to_owned),
            ]
        );
    }

    #[test]
    fn says_alone_how_to_force_a_close_naming_the_command_for_a_shell() {
        let id = TerminalId::parse(ID).unwrap();
        let answers = "Bazhen finishes the close by itself once the terminal answers";
        let said = [None, Some(id)].map(|shell| {
            [
                Stays::AnswersOrForced {
                    shell: shell.clone(),
                }
                .alone(),
                Stays::AnswersOrUnstarted { shell }.alone(),
            ]
        });
        let forces = [
            "To record it closed now anyway, close it with force.".to_owned(),
            format!("To record it closed now anyway: bazhen shells close {ID} --force"),
        ];
        assert_eq!(
            said,
            forces.map(|force| [
                format!("{answers}. {force}"),
                format!("{answers}, or once it is clear that it never started. {force}"),
            ])
        );
    }
}
