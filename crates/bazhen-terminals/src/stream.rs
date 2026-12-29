//! A terminal's live views: one stream from the terminal's holder shared by every view on it, each
//! view opened on a snapshot seamed to the output that follows, the lease over who drives, and the
//! size the driver's window sets.

pub mod closing;
pub mod holder;
pub mod hub;
pub(crate) mod lease;
pub mod log;
pub mod said;
pub(crate) mod screen;
pub(crate) mod seam;
#[cfg(feature = "testing")]
pub mod testing;
pub mod view;
