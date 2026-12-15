//! The work layer's one reader of each config folder, shared by everything it reads there, so
//! each use sees the same last good copy of a file that broke, and each problem is logged once.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bazhen_work_config::Config;

/// The readers made in this process, by their folder.
static READERS: Mutex<Vec<(PathBuf, Arc<Config>)>> = Mutex::new(Vec::new());

/// The reader of the config folder `dir`.
pub(crate) fn at(dir: &Path) -> Arc<Config> {
    let mut readers = READERS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, config)) = readers.iter().find(|(seen, _)| seen == dir) {
        return Arc::clone(config);
    }
    let config = Arc::new(Config::new(Some(dir.to_owned())));
    readers.push((dir.to_owned(), Arc::clone(&config)));
    config
}
