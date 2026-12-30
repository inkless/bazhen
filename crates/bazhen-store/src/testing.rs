//! What the store's tests share.

use std::path::{Path, PathBuf};

use bazhen_protocol::events::NoticeOpened;
use bazhen_protocol::ids::NoticeId;

/// A directory of the test's own, removed when the test ends, whether or not it passed.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("bz-store-{name}-{}-{n}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn db(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A directory left in the temp dir costs nothing a test would see.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

/// Opens a notice, as a daemon does; its id.
pub(crate) fn notice(store: &mut crate::Store) -> String {
    let id = NoticeId::mint(crate::now_ms(), crate::urandom().unwrap());
    store
        .write(|w| {
            w.append(&crate::events::NewEvent::NoticeOpened {
                notice: id.clone(),
                payload: NoticeOpened {
                    kind: "update".to_owned(),
                    summary: "s".to_owned(),
                    device: None,
                },
            })
        })
        .unwrap();
    id.to_string()
}

/// Nothing can be done about any item.
pub(crate) struct NoActions;

impl crate::AttentionView for NoActions {
    fn attention_actions(
        &self,
        _: &crate::OpenAttention<'_>,
    ) -> Vec<bazhen_protocol::mail::AttentionAction> {
        Vec::new()
    }
}

/// What a snapshot is told of the daemon in a test.
pub(crate) fn view() -> crate::SnapshotView {
    crate::SnapshotView {
        host: "testhost".to_owned(),
        restart_holders: std::collections::HashMap::new(),
        shells_report: false,
        opening_give_up: None,
    }
}

/// A stand-in for the work layer in the store's replay of the agents fixture: the event types the
/// work layer registers, and nothing else. It owns no table and
/// projects nothing, so the replay keeps each task event's id without the core judging it; the
/// work crate replays the fixture through the work layer itself.
pub(crate) const FIXTURE_TASKS: crate::Segment = crate::Segment {
    name: "fixture-tasks",
    owns: &[],
    adopts: &[],
    migrations: &[],
    events: bazhen_protocol::events::WORK_EVENT_KINDS,
    attention: &[],
};
