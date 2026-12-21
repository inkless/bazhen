//! The views' builders: each reads what one screen draws from the store, its rows worked out,
//! for the caller to read in one transaction so its lists agree.

pub(crate) mod agent_list;
pub(crate) mod needs_you;

/// Who a view is built for, which decides what of it they are shown. A view is for the human
/// only: no agent is served one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewerClass {
    /// The owner, on this machine.
    Owner,
    /// A paired device: it is shown what the owner is, but a notice is the owner's to dismiss.
    Device,
}

impl crate::Reads<'_> {
    /// `read`, in one transaction, given the id of the latest event as of it: every view `read`
    /// builds is as of that event, and their lists agree.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, beginning or ending the transaction or reading the latest event.
    pub fn as_of<T>(self, read: impl FnOnce(u64, crate::Reads<'_>) -> T) -> rusqlite::Result<T> {
        let tx = self.0.unchecked_transaction()?;
        let reads = crate::Reads(&tx);
        let read = read(reads.latest_event_id()?, reads);
        tx.finish()?;
        Ok(read)
    }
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
