//! A terminal's live views: one stream from the terminal's holder shared by every view on it, each
//! view opened on a snapshot seamed to the output that follows, the lease over who drives, and the
//! size the driver's window sets.

pub(crate) mod closing;
pub(crate) mod holder;
pub(crate) mod hub;
pub(crate) mod lease;
pub(crate) mod log;
pub(crate) mod route;
pub mod said;
pub(crate) mod screen;
pub(crate) mod seam;
#[cfg(test)]
pub(crate) mod testing;
pub(crate) mod view;
