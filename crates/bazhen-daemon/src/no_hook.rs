//! Why no agent can be launched, where there is no hook client.

use std::path::PathBuf;

use bazhen_client::layout::{Reader, broken};

/// Why no agent can be launched: there is no hook client for it to report through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoHook {
    /// A checkout in which it isn't built.
    Unbuilt,
    /// An install without it, which is broken: where it should be.
    Gone(PathBuf),
}

impl NoHook {
    pub(crate) fn told(&self, reader: Reader) -> String {
        let why = match self {
            Self::Unbuilt => {
                return "this daemon can't launch agents: bazhen-hook, which they report through, \
                        isn't built. Build it with make build-hook, then start the daemon again"
                    .to_owned();
            }
            Self::Gone(path) => broken(&format!("{} isn't there", path.display()), reader),
        };
        format!("this daemon can't launch agents: {why}")
    }
}
