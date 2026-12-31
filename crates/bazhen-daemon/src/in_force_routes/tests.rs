use crate::testing::Made as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bazhen_client::paths::Inputs;
use bazhen_protocol::agents::HarnessId;

use super::*;
use crate::config::load_settings;
use crate::env::Env;
use crate::in_force::{Applier, InForce, Live, Pending};
use crate::launchers::Launchers;
use crate::testing::stub_harness::production_for_test;
use crate::testing::{TempDir, runtime};

/// An environment that sets nothing of Bazhen's.
fn env(name: &str) -> Option<String> {
    (name == "SHELL").then(|| "/bin/bash".to_owned())
}

/// What applies the `config.toml` of a home of its own to a daemon started on it.
struct Home {
    dir: TempDir,
    file: PathBuf,
    applier: Applier,
}

impl Home {
    fn started_on(name: &str, toml: &str) -> Self {
        let dir = TempDir::new(name);
        let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        let inputs = Inputs {
            home_flag: Some(at("bazhen")),
            home: at("home"),
            tmp: at("tmp"),
            uid: rustix::process::getuid().as_raw(),
            ..Inputs::default()
        };
        let file = PathBuf::from(load_settings(&inputs, &env).unwrap().config_file.path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, toml).unwrap();
        let started = load_settings(&inputs, &env).unwrap();
        let harnesses = Arc::new(production_for_test());
        let launchers = Launchers::new(
            &started.config.launchers,
            &harnesses,
            &Env::new(),
            true,
            &dir.path().join("launchers"),
            inputs.uid,
        );
        let applier = Applier {
            live: Live::new(InForce::of(&started.config, true, launchers)),
            inputs,
            env,
            started,
            harnesses,
            applying: Mutex::default(),
            pending: Mutex::default(),
        };
        Self { dir, file, applier }
    }

    /// What applying `toml` answers.
    fn applying(&self, toml: &str) -> ApplyConfigResponse {
        std::fs::write(&self.file, toml).unwrap();
        self.applier.apply()
    }
}

fn answer(applied: &[&str], after_restart: &[&str]) -> ApplyConfigResponse {
    let names = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    ApplyConfigResponse {
        applied: names(applied),
        after_restart: names(after_restart),
        mistakes: Vec::new(),
    }
}

const CODEX: &str = "[launchers.gate]\ntool = \"codex\"\ncommand = [\"started\"]\n";

#[test]
fn applies_and_has_the_open_pages_read_again_where_the_daemon_runs_terminals_alone() {
    let dir = TempDir::new("apply-none");
    let path = dir.path().join("bazhen.db");
    let (store, thread) =
        crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
    let shared = Shared::new(&"f".repeat(64), crate::routes::Stop::default(), store);
    let nudge = shared.hooks.approvals.nudge.clone();
    let asked = async |shared: &Shared| {
        let status = apply(State(shared.clone())).await.status();
        (status.as_u16(), nudge.was_nudged())
    };
    let refused = runtime().block_on(asked(&shared));
    let home = Home::started_on("apply-route", "");
    let shared = shared.with_applier(home.applier);
    let applied = runtime().block_on(asked(&shared));
    thread.finish();
    assert_eq!((refused, applied), ((500, false), (200, true)));
}

/// What applies a config file of `toml` to a daemon started on it, for a test of what reads it.
pub(crate) fn applier_on(name: &str, toml: &str) -> Applier {
    Home::started_on(name, toml).applier
}

#[test]
fn reloads_for_a_paired_device_alone_saying_whether_the_file_was_applied_and_never_its_words() {
    let home = Home::started_on("reload-route", "");
    let path = home.dir.path().join("bazhen.db");
    let (store, thread) =
        crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
    let shared = Shared::new(&"f".repeat(64), crate::routes::Stop::default(), store);
    let shared = shared.with_applier(home.applier);
    let nudge = shared.hooks.approvals.nudge.clone();
    let asked = |toml: &str, device| {
        std::fs::write(&home.file, toml).unwrap();
        runtime().block_on(async {
            let answer = reload(State(shared.clone()), device).await;
            let status = answer.status().as_u16();
            let body = axum::body::to_bytes(answer.into_body(), 1024).await;
            let body: serde_json::Value = serde_json::from_slice(&body.unwrap()).unwrap();
            (status, body, nudge.was_nudged())
        })
    };
    let phone = || {
        Ok(PairedDevice(bazhen_protocol::ids::DeviceId::mint(
            1, [1; 16],
        )))
    };
    let wrong = "[memory]\nremind_at = \"SECRET\"\n";
    assert_eq!(asked("[daemon]\nport = 7000\n", Err(NotPaired)).0, 403);
    let applier = shared.applier.as_ref().unwrap();
    assert_eq!(
        applier.pending(),
        Pending::default(),
        "refused, so not read"
    );
    let answer = |applied: bool| (200, serde_json::json!({ "applied": applied }), true);
    assert_eq!(asked(wrong, phone()), answer(false));
    assert_eq!(asked("", phone()), answer(true));
    drop(shared);
    thread.finish();
}

#[test]
fn a_reload_reads_the_plugins_again_with_what_the_file_says_of_them_and_not_when_it_is_refused() {
    let home = Home::started_on("reload-plugins", "");
    let path = home.dir.path().join("bazhen.db");
    let (store, thread) =
        crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
    let shared = Shared::new(&"f".repeat(64), crate::routes::Stop::default(), store);
    let shared = shared.with_applier(home.applier);
    let reloaded = |toml: &str| {
        std::fs::write(&home.file, toml).unwrap();
        runtime().block_on(async {
            let applied = applied(shared.clone()).await.unwrap();
            (
                applied.applied,
                applied.mistakes.len(),
                shared.plugins.were_asked_for().await,
            )
        })
    };
    let wrong = "[plugins.status]\nfolder = \"work\"\n";
    assert_eq!(reloaded(wrong), (vec![], 1, false));
    let named = "[plugins.status]\nfolder = \"/work\"\n";
    let changed = vec!["plugins.status".to_owned()];
    assert_eq!(reloaded(named), (changed.clone(), 0, true));
    assert_eq!(
        reloaded(named),
        (vec![], 0, true),
        "a folder may have changed"
    );
    assert_eq!(reloaded(""), (changed, 0, true));
    drop(shared);
    thread.finish();
}

#[test]
fn asks_the_next_request_as_the_approver_s_settings_are_once_they_are_applied() {
    let gate = CODEX.replace("started", "gateway");
    let home = Home::started_on("apply-approver", &gate);
    let commands = Arc::new(crate::commands::Commands::new(Env::new()));
    let empty = home.dir.path().join("empty");
    let dir = home.dir.path();
    let own = crate::approver::Own::new(dir, dir, empty, home.applier.live.clone(), commands);
    let asked = || {
        let who = own.asked().unwrap();
        let through = who.through.map(|found| found.launcher.command);
        (who.harness, who.model, through)
    };
    let before = asked();
    let set = "[approver]\nharness = \"codex\"\nmodel = \"opus\"\nlauncher = \"gate\"\n";
    assert_eq!(
        home.applying(&format!("{set}{gate}")),
        answer(
            &["approver.harness", "approver.model", "approver.launcher"],
            &[]
        )
    );
    let first = (HarnessId::ClaudeCode, "sonnet".to_owned(), None);
    let through = Some(vec!["gateway".to_owned()]);
    assert_eq!(before, first);
    assert_eq!(asked(), (HarnessId::Codex, "opus".to_owned(), through));
}
