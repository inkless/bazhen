//! A stand-in `claude`, asked by an approver that is switched on, for the tests of who asks it.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bazhen_protocol::ids::DeviceId;
use bazhen_store::NewDevice;
use serde_json::json;

use super::Own;
use crate::agents_shared::AgentsShared;
use crate::commands::Commands;
use crate::config::ApproverSettings;
use crate::in_force::{InForce, Live};
use crate::launchers::Launchers;
use crate::writer::Writer;

/// How the approver is set up beside the stand-in.
pub(crate) struct Setup {
    pub(crate) settings: ApproverSettings,
    pub(crate) launchers: Launchers,
    pub(crate) seconds: u64,
    /// The file name of the stand-in.
    pub(crate) program: &'static str,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            settings: ApproverSettings::default(),
            launchers: Launchers::default(),
            seconds: 10,
            program: "claude",
        }
    }
}

/// What Claude Code prints of a run that answers `result`.
pub(crate) fn prints(result: &str) -> String {
    let said = json!({ "is_error": false, "result": result });
    format!("cat > /dev/null; printf '%s' '{said}'")
}

/// `shared` with the approver switched on by a phone, its config folder `dir`, and on its `PATH` a
/// `claude` that does `does`, or none at all.
pub(crate) async fn put_on(
    shared: &AgentsShared,
    dir: &Path,
    does: Option<&str>,
    setup: Setup,
) -> AgentsShared {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    if let Some(does) = does {
        let claude = bin.join(setup.program);
        std::fs::write(&claude, format!("#!/bin/sh\n{does}\n")).unwrap();
        let runs = std::os::unix::fs::PermissionsExt::from_mode(0o700);
        std::fs::set_permissions(&claude, runs).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = [("PATH".into(), path.into())].into();
    let live = Live::new(InForce {
        approver: setup.settings,
        launchers: setup.launchers,
        ..InForce::default()
    });
    let own = Own::new(
        dir,
        dir,
        dir.join("empty"),
        live,
        Arc::new(Commands::new(env)),
    );
    switched(&shared.store, true).await;
    let mut shared = shared.clone();
    shared.own = Some(Arc::new(own.within(Duration::from_secs(setup.seconds))));
    shared
}

/// Has a phone put the switch `on`, or off.
pub(crate) async fn switched(store: &Writer, on: bool) {
    let phone = phone(store).await;
    let done = store.run(move |store| store.switch_approver(on.then_some(&phone)));
    done.await.unwrap().unwrap();
}

async fn phone(store: &Writer) -> DeviceId {
    let phone = NewDevice {
        name: "Phone".to_owned(),
        public_key: crate::agents_testing::a_key(),
        origin: "https://h".to_owned(),
    };
    let paired = store.run(move |store| store.pair_device(&phone)).await;
    paired.unwrap().unwrap().device_id
}
