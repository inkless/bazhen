//! A folder's past conversations, as a harness keeps them.

use std::fmt;

/// The most past conversations a folder lists.
pub const PAST_SESSIONS_MAX: usize = 50;

/// The most characters of a past conversation's title a listing gives.
pub const PAST_TITLE_MAX: usize = 200;

/// A title as a listing gives it: trimmed, at most [`PAST_TITLE_MAX`] characters, none when blank.
pub(crate) fn title(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(PAST_TITLE_MAX).collect())
}

/// One past conversation of a folder's.
#[derive(Clone, PartialEq, Eq)]
pub struct PastSession {
    /// The harness's own id for it, as a fork names it.
    pub id: String,
    /// Its title, the user's own before the harness's; none without one.
    pub title: Option<String>,
    /// When it was last written to, as `Date.prototype.toISOString` writes it.
    pub updated_at: String,
}

impl fmt::Debug for PastSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PastSession")
            .field("id", &self.id)
            .field("title_len", &self.title.as_ref().map(String::len))
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// One file of a folder, as [`ListDir`] gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    /// When it was last written to, in ms since the epoch.
    pub modified_ms: i64,
}

/// The regular files directly in a folder, or none for a folder that can't be read.
pub type ListDir = dyn Fn(&str) -> Vec<Listed> + Send + Sync;

#[cfg(test)]
mod tests {
    use super::PastSession;

    #[test]
    fn shows_a_title_by_its_length_alone() {
        let session = PastSession {
            id: "s-1".to_owned(),
            title: Some("my secret plan".to_owned()),
            updated_at: "2026-12-13T00:00:00.000Z".to_owned(),
        };
        let shown = format!("{session:?}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(shown.contains("title_len: Some(14)"), "{shown}");
    }
}
