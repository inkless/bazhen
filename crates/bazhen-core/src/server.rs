//! Which of a harness's servers an agent is on. A harness that runs one runs its own, and one more
//! for each launcher its agents start through: the launcher's command may give it another home,
//! login and account, so what one server says is never taken for another's.

use std::fmt;

use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::names::LauncherName;

/// A harness's server: its own, or the one the agents started through `launcher` are on. An agent
/// of a harness that runs none has one too, which nothing answers for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerId {
    pub harness: HarnessId,
    pub launcher: Option<LauncherName>,
}

impl ServerId {
    /// The one `harness` runs for the agents started by its own command.
    #[must_use]
    pub const fn own(harness: HarnessId) -> Self {
        Self {
            harness,
            launcher: None,
        }
    }

    /// The one an agent of `harness` started through `launcher`, or by its own command, is on.
    #[must_use]
    pub const fn of(harness: HarnessId, launcher: Option<LauncherName>) -> Self {
        Self { harness, launcher }
    }

    /// The same, by the launcher's name as the store keeps it: none for a name that is no
    /// launcher's, which mustn't pass for the harness's own command.
    #[must_use]
    pub fn named(harness: HarnessId, launcher: Option<&str>) -> Option<Self> {
        match launcher {
            None => Some(Self::own(harness)),
            Some(name) => Some(Self::of(harness, Some(LauncherName::parse(name)?))),
        }
    }
}

/// As a log names it.
impl fmt::Display for ServerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.harness.as_str())?;
        match &self.launcher {
            Some(launcher) => write!(f, " through {launcher}"),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_launcher_of_a_server_started_through_one() {
        let gateway = LauncherName::parse("gateway");
        assert_eq!(
            [
                ServerId::own(HarnessId::Codex).to_string(),
                ServerId::of(HarnessId::Codex, gateway).to_string(),
            ],
            ["codex", "codex through gateway"]
        );
    }
}
