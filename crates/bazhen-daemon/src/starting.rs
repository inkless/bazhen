//! The steps a daemon's start-up goes through, each logged as it begins, so a start that is slow or
//! stuck says where it is.

/// What begins a step's line in the daemon's log; its name is the rest of the line.
const BEGINS: &str = "bazhen: starting: ";

/// A step of the start-up, by a fixed name: what `bazhen start` repeats of the log is only ever
/// one of these, never a line some other code logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Lock,
    Store,
    Environment,
    Holder,
    Terminals,
    Agents,
    Layers,
}

impl Step {
    const ALL: [Self; 7] = [
        Self::Lock,
        Self::Store,
        Self::Environment,
        Self::Holder,
        Self::Terminals,
        Self::Agents,
        Self::Layers,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Lock => "taking the start-up lock",
            Self::Store => "opening its store",
            Self::Environment => "asking your login shell for its environment",
            Self::Holder => "installing its holder build",
            Self::Terminals => "resuming its terminals",
            Self::Agents => "resuming its agents' mail",
            Self::Layers => "starting its layers",
        }
    }

    /// Logs that the step begins.
    pub(crate) fn begins(self) {
        tracing::info!("{BEGINS}{}", self.name());
    }

    /// The last step `log` says began: only a whole line that names a step counts.
    pub(crate) fn last_in(log: &str) -> Option<Self> {
        log.lines().rev().find_map(|line| {
            let name = line.strip_prefix(BEGINS)?;
            Self::ALL.into_iter().find(|step| step.name() == name)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(step: Step) -> String {
        format!("{BEGINS}{}\n", step.name())
    }

    #[test]
    fn the_last_step_is_the_latest_line_naming_one() {
        let log = format!(
            "{}{}bazhen: a warning between steps\n",
            line(Step::Lock),
            line(Step::Holder)
        );
        assert_eq!(
            [
                Step::last_in(&log),
                Step::last_in(""),
                Step::last_in("no step\n")
            ],
            [Some(Step::Holder), None, None]
        );
    }

    #[test]
    fn names_no_step_from_a_line_that_only_looks_like_one() {
        let log = format!(
            "{}{BEGINS}/home/someone/secret\nsaid: {}{BEGINS}opening its store, and more\n",
            line(Step::Lock),
            line(Step::Store).trim_end()
        );
        assert_eq!(Step::last_in(&log), Some(Step::Lock));
    }

    #[test]
    fn every_step_is_read_back_from_its_own_line() {
        assert_eq!(
            Step::ALL.map(|step| Step::last_in(&line(step))),
            Step::ALL.map(Some)
        );
    }
}
