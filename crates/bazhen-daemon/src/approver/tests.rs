//! A stand-in script, confirmed as the approver and switched on, for the tests of who asks it.

use std::path::Path;

use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::programs::APPROVER;
use bazhen_store::{Confirmation, NewDevice};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::in_force::Live;
use crate::programs::{Programs, World};
use crate::routes::Shared;
use crate::writer::Writer;

/// `shared` with programs of its own under `dir`, where a phone has confirmed `text` as the
/// approver, which a run may take `seconds` over, and switched it on.
pub(crate) async fn put_on(shared: &Shared, dir: &Path, text: &str, seconds: u32) -> Shared {
    confirmed(&shared.store, text, seconds).await;
    switched(&shared.store, true).await;
    shared
        .clone()
        .with_programs(programs(dir, NamedPrograms::default()))
}

/// Programs under `dir`, of which `config.toml` names those `named`.
pub(crate) fn programs(dir: &Path, named: NamedPrograms) -> Programs {
    Programs::new(
        Live::new(InForce {
            programs: named,
            ..InForce::default()
        }),
        World {
            home: dir.join("home"),
            config: None,
            folder: dir.join("programs"),
            uid: rustix::process::getuid().as_raw(),
            env: [("PATH".into(), "/usr/bin:/bin".into())].into(),
            origin: None,
            asked: None,
            tracker: TaskTracker::new(),
            stop: CancellationToken::new(),
        },
    )
}

/// Has a phone confirm `text` as the approver.
pub(crate) async fn confirmed(store: &Writer, text: &str, seconds: u32) {
    let confirmed = Confirmation {
        name: APPROVER.to_owned(),
        file: "~/bin/approver".to_owned(),
        time_limit_seconds: seconds,
        sha256: crate::devices::sha256_hex(text),
        text: text.to_owned(),
    };
    let phone = phone(store).await;
    let done = store.run(move |store| store.confirm_program(&confirmed, &phone));
    done.await.unwrap().unwrap();
}

pub(crate) async fn switched(store: &Writer, on: bool) {
    let phone = phone(store).await;
    let done = store.run(move |store| store.switch_approver(on.then_some(&phone)));
    done.await.unwrap().unwrap();
}

pub(crate) async fn stopped(store: &Writer) {
    let phone = phone(store).await;
    let done = store.run(move |store| store.stop_program(APPROVER, &phone));
    done.await.unwrap().unwrap();
}

async fn phone(store: &Writer) -> DeviceId {
    let phone = NewDevice {
        name: "Phone".to_owned(),
        token_hash: bazhen_store::mint_attention().unwrap().to_string(),
        secure: true,
        origin: "https://h".to_owned(),
        address: None,
        forwarded: false,
    };
    let paired = store.run(move |store| store.pair_device(&phone)).await;
    paired.unwrap().unwrap().device_id
}
