//! What the layer's fuzz targets drive, as values of their own: the crate's decoders read into
//! types it keeps to itself.

/// A task a `POST /v1/tasks` body asks for, as the route takes it.
#[derive(Debug)]
pub struct Asked {
    /// Its idempotency key.
    pub key: String,
    /// Its title, trimmed.
    pub title: String,
    /// The JSON a repeat of the request must match.
    pub kept: String,
}

/// The task `body` asks for, read as `POST /v1/tasks` reads it; `None` for a body the route
/// refuses.
///
/// # Errors
///
/// `serde_json`'s, should the task taken not be kept as JSON.
pub fn asked(body: &[u8]) -> serde_json::Result<Option<Asked>> {
    let Ok((task, _)) = crate::tasks::asked(body) else {
        return Ok(None);
    };
    let kept = task.request_text_assigning(None)?;
    Ok(Some(Asked {
        key: task.key,
        title: task.title,
        kept,
    }))
}
