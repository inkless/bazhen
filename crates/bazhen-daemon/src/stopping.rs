//! The steps a daemon's stop goes through, each logged as it begins, so a stop that is slow or stuck
//! says what it waits for.

/// A step of the stop, in the order they come.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Step {
    Connections,
    Terminals,
    Work,
    Store,
}

impl Step {
    /// Logs that the step begins.
    pub(crate) fn begins(self) {
        let name = match self {
            Self::Connections => "waiting for its connections",
            Self::Terminals => "letting go of its terminals",
            Self::Work => "ending its work",
            Self::Store => "closing its store",
        };
        tracing::info!("bazhen: stopping: {name}");
    }
}
