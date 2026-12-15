//! The views' builders: each reads what one screen draws from the store, its rows worked out,
//! for the caller to read in one transaction so its lists agree.

pub(crate) mod needs_you;

/// Who a view is built for, which decides what of it they are shown. A view is for the human
/// only: no agent is served one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerClass {
    /// The owner, on this machine.
    Owner,
    /// A paired device, which can only look at what is the owner's to do.
    Device,
}

#[derive(Debug, thiserror::Error)]
pub enum ViewError {
    #[error("a stored row doesn't read as the protocol's: {0}")]
    Json(#[from] bazhen_json::Unquoted),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl From<serde_json::Error> for ViewError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}
