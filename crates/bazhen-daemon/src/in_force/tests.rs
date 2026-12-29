use std::path::PathBuf;

use super::*;
use crate::config::load_settings;
use crate::env::Env;
use crate::shells::tests::Said;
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

    fn now(&self) -> Arc<InForce> {
        self.applier.live.now()
    }

    /// The command launcher `name` runs now, or why none can be started through it.
    fn command(&self, name: &str, tool: HarnessId) -> Result<Vec<String>, String> {
        let name = LauncherName::parse(name).unwrap();
        let found = self.now().launchers.find(&name, tool);
        found.map(|found| found.launcher.command)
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

const BEFORE: &str = r#"
[memory]
remind_at = "100k"
shorten_at = "300k"
[programs.gone]
file = "~/gone.sh"
[programs.kept]
file = "~/kept.sh"
[computers.gone]
ssh = "gone"
[computers.moved]
ssh = "there"
[computers.kept]
ssh = "kept"
[launchers.gone]
tool = "claude-code"
command = ["gone"]
[launchers.kept]
tool = "claude-code"
command = ["kept"]
"#;

const AFTER: &str = r#"
[memory]
shorten_at = "400k"
[notifications]
desktop = false
[programs.kept]
file = "~/kept.sh"
[programs.new]
file = "~/new.sh"
[computers.moved]
ssh = "elsewhere"
[computers.kept]
ssh = "kept"
[launchers.kept]
tool = "claude-code"
command = ["kept", "now"]
"#;

#[test]
fn puts_every_setting_that_counts_at_once_into_force_and_names_those_that_changed() {
    let home = Home::started_on("apply-now", BEFORE);
    let before = home.now();
    assert_eq!(
        home.applying(AFTER),
        answer(
            &[
                "memory.remind_at",
                "memory.shorten_at",
                "notifications.desktop",
                "programs.gone",
                "programs.new",
                "computers.gone",
                "computers.moved",
                "launchers.gone",
                "launchers.kept",
            ],
            &[]
        )
    );
    let now = home.now();
    let programs: Vec<_> = now.programs.named.keys().map(String::as_str).collect();
    assert_eq!(
        (now.remind_at, now.shorten_at, now.desktop_notifications),
        (RemindAt::default(), Some(400_000), false)
    );
    assert_eq!(programs, ["kept", "new"]);
    assert_eq!(
        home.command("kept", HarnessId::ClaudeCode),
        Ok(vec!["kept".to_owned(), "now".to_owned()])
    );
    assert!(home.command("gone", HarnessId::ClaudeCode).is_err());
    assert_eq!(
        (before.remind_at, before.programs.named.len()),
        (RemindAt::Tokens(100_000), 2),
        "one that was reading them reads on as they were"
    );
    assert_eq!(home.applying(AFTER), answer(&[], &[]), "applied already");
}

#[test]
fn puts_a_changed_name_of_this_computer_into_force_at_once() {
    let home = Home::started_on("apply-computer", "[computer]\nname = \"PC\"\n");
    let was = home.now().computer_name.clone();
    let applied = home.applying("[computer]\nname = \"Desk\"\n");
    assert_eq!(applied, answer(&["computer.name"], &[]));
    assert_eq!(
        [was, home.now().computer_name.clone()],
        ["PC", "Desk"].map(|name| Some(name.to_owned()))
    );
}

#[test]
fn applies_the_key_bindings_unless_one_has_a_mistake_which_holds_the_whole_file_back() {
    let home = Home::started_on(
        "apply-keys",
        "[keys.app]\ngoto = \"mod+j\"\nGoto = \"mod+x\"\n",
    );
    let bound = || {
        let keys = Arc::clone(&home.now().keys);
        let app = keys.app.iter();
        let app: Vec<_> = app.map(|key| key.chords.join(" ")).collect();
        (app, keys.problems.len())
    };
    let at_start = bound();
    let applied = home.applying("[keys.app]\ngoto = \"mod+p\"\n");
    let changed = bound();
    let wrong = "[memory]\nshorten_at = \"400k\"\n[keys.app]\ngoto = \"mod+o\"\n\
                 [keys.terminal]\n\"ctrl+a\" = 1\n";
    let refused = home.applying(wrong);
    assert_eq!(
        [at_start, changed, bound()],
        [
            (vec!["mod+j".to_owned()], 1),
            (vec!["mod+p".to_owned()], 0),
            (vec!["mod+p".to_owned()], 0),
        ]
    );
    assert_eq!(applied, answer(&["keys"], &[]));
    let why = format!(
        "{}:6: keys.terminal.\"ctrl+a\": a chord takes the text it sends, or false to unbind it",
        home.file.display()
    );
    assert_eq!((refused.applied, refused.mistakes), (vec![], vec![why]));
    assert_eq!(home.now().shorten_at, None);
}

#[test]
fn changes_nothing_with_a_mistake_in_the_file_saying_it_and_logging_no_value() {
    let home = Home::started_on("apply-mistake", BEFORE);
    let before = home.now();
    let said = Said::default();
    let _logging = said.logging_everything();
    let wrong = [
        "[memory]\nremind_at = \"SECRET\"\n",
        "[launchers.kept]\ntool = \"SECRET\"\ncommand = [\"x\"]\n",
        "[programs.kept]\nfile = \"SECRET\"\n",
        "[launchers.kept]\ncommand = [\"SECRET\n",
    ];
    for tail in wrong {
        let answer = home.applying(&format!("[notifications]\ndesktop = false\n{tail}"));
        assert_eq!(answer.mistakes.len(), 1, "{answer:?}");
        assert!(
            answer.mistakes[0].starts_with(&*home.file.to_string_lossy()),
            "{answer:?}"
        );
        assert_eq!(
            answer.mistakes[0].contains("SECRET"),
            tail.starts_with("[memory]"),
            "only a size is quoted, and to the caller alone: {answer:?}"
        );
        assert_eq!((answer.applied.len(), answer.after_restart.len()), (0, 0));
        assert!(Arc::ptr_eq(&before, &home.now()));
    }
    assert_eq!(
        (
            said.times("nothing of it was applied"),
            said.times("SECRET")
        ),
        (wrong.len(), 0)
    );
}

#[test]
fn keeps_old_versions_by_the_rules_applied_and_none_where_the_file_has_none() {
    const MINE: &str = "[[keep]]\nfiles = \"a.md\"\nto = \"mine/{date}.md\"\nwhen = \"daily\"\n";
    let home = Home::started_on("apply-keep", "");
    let rules = home.applier.live.clone().keeping();
    let mut kept_by = vec![rules().to_vec()];
    let changed: &[&str] = &["keep"];
    for (toml, applied) in [
        (MINE, changed),
        (MINE, &[]),
        ("keep = []\n", changed),
        ("", &[]),
    ] {
        assert_eq!(home.applying(toml), answer(applied, &[]), "{toml}");
        kept_by.push(rules().to_vec());
    }
    let mine = || vec![Rule::new("a.md", "mine/{date}.md", crate::keep::When::Daily).unwrap()];
    assert_eq!(kept_by, [vec![], mine(), mine(), vec![], vec![]]);
}

/// A pipe never ends, and a read of one would hold up every apply after it, and the daemon's stop.
#[test]
fn refuses_a_file_that_isnt_one_at_once() {
    let home = Home::started_on("apply-pipe", BEFORE);
    let most = usize::try_from(crate::config::APPLIED_MAX).unwrap();
    let mistakes = |size| home.applying(&"#".repeat(size)).mistakes.len();
    assert_eq!([most, most + 1].map(mistakes), [0, 1]);
    let before = home.now();
    std::fs::remove_file(&home.file).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(&home.file)
        .status()
        .unwrap();
    assert!(made.success(), "mkfifo: {made}");
    let answer = home.applier.apply();
    assert_eq!(answer.mistakes.len(), 1, "{answer:?}");
    assert!(answer.mistakes[0].starts_with(&*home.file.to_string_lossy()));
    assert!(Arc::ptr_eq(&before, &home.now()));
}

#[test]
fn names_each_setting_that_waits_for_a_restart_until_it_is_as_the_daemon_started() {
    let home = Home::started_on("apply-waits", "");
    let notebook = home.dir.path().join("notes");
    let cases = [
        ("daemon.port", "[daemon]\nport = 7001".to_owned()),
        ("notebook.path", format!("[notebook]\npath = {notebook:?}")),
        ("agents.env", "[agents.env]\ndeny = [\"FOO\"]".to_owned()),
        ("agents.shell", "[agents]\nshell = \"login\"".to_owned()),
        (
            "agents.start_deadline_seconds",
            "[agents]\nstart_deadline_seconds = 77".to_owned(),
        ),
        ("terminals.max_open", "[terminals]\nmax_open = 7".to_owned()),
        (
            "terminals.memory_max",
            "[terminals]\nmemory_max = \"3G\"".to_owned(),
        ),
        (
            "terminals.total_memory_max",
            "[terminals]\ntotal_memory_max = \"33%\"".to_owned(),
        ),
        (
            "terminals.swap_max",
            "[terminals]\nswap_max = \"3G\"".to_owned(),
        ),
        (
            "terminals.history_lines",
            "[terminals]\nhistory_lines = 1234".to_owned(),
        ),
        (
            "web.external_origins",
            "[web]\nexternal_origins = [\"https://b.example.com\"]".to_owned(),
        ),
        (
            "shells.retype_last_command",
            "[shells]\nretype_last_command = true".to_owned(),
        ),
    ];
    for (name, toml) in &cases {
        assert_eq!(home.applying(toml), answer(&[], &[name]), "{toml}");
        assert_eq!(home.applying(toml), answer(&[], &[name]), "again: {toml}");
    }
    assert_eq!(home.applying(""), answer(&[], &[]));
}

const CODEX: &str = "[launchers.gate]\ntool = \"codex\"\ncommand = [\"started\"]\n";

#[test]
fn holds_a_codex_launcher_back_whole_for_the_server_its_first_command_started() {
    let home = Home::started_on("apply-codex", CODEX);
    let started = Ok(vec!["started".to_owned()]);
    for changed in [
        "[launchers.gate]\ntool = \"codex\"\ncommand = [\"other\"]\n",
        "[launchers.gate]\ntool = \"claude-code\"\ncommand = [\"other\"]\n",
        "",
    ] {
        assert_eq!(
            (
                home.applying(changed),
                home.command("gate", HarnessId::Codex)
            ),
            (answer(&[], &["launchers.gate"]), started.clone()),
            "{changed}"
        );
    }
    assert_eq!(home.applying(CODEX), answer(&[], &[]));
}

#[test]
fn a_codex_launcher_s_model_and_effort_count_at_once_as_its_server_runs_the_same() {
    let home = Home::started_on("apply-codex-model", CODEX);
    let on = format!("{CODEX}model = \"maker-big-5\"\neffort = \"high\"\n");
    assert_eq!(home.applying(&on), answer(&["launchers.gate"], &[]));
}

#[test]
fn starts_no_codex_agent_through_a_launcher_the_daemon_has_no_server_of() {
    let claude = CODEX.replace("codex", "claude-code");
    for (name, before) in [("apply-codex-new", ""), ("apply-codex-was", &claude)] {
        let home = Home::started_on(name, before);
        assert_eq!(home.applying(CODEX), answer(&[], &["launchers.gate"]));
        for tool in [HarnessId::Codex, HarnessId::ClaudeCode] {
            assert_eq!(
                home.command("gate", tool),
                Err(
                    "the launcher gate in config.toml can't be used: it counts once Bazhen is \
                     started again"
                        .to_owned()
                )
            );
        }
    }
}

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
fn a_kept_port_waits_for_no_restart_until_the_file_names_another() {
    let mut home = Home::started_on("apply-kept-port", "");
    // As the daemon has it once a first start chose its port.
    home.applier.started.unnamed_port = 7910;
    let waits = |toml: &str| home.applying(toml).after_restart;
    let port = ["daemon.port".to_owned()];
    assert_eq!(waits(""), [""; 0]);
    assert_eq!(waits("[daemon]\nport = 7910\n"), [""; 0]);
    assert_eq!(waits("[daemon]\nport = 7900\n"), port);
}

#[test]
fn keeps_what_doesnt_count_as_the_last_apply_found_it() {
    let home = Home::started_on("apply-pending", "");
    let place = |line, setting: Option<&str>| Place {
        line: Some(line),
        setting: setting.map(str::to_owned),
    };
    let after = |toml: &str| {
        home.applying(toml);
        home.applier.pending()
    };
    assert_eq!(home.applier.pending(), Pending::default());
    assert_eq!(
        after("[memory]\nremind_at = \"SECRET\"\nSECRET = 1\n[daemon]\nport = 7000\n"),
        Pending {
            mistakes: vec![place(2, Some("memory.remind_at")), place(3, None)],
            ..Pending::default()
        }
    );
    let waits = Pending {
        after_restart: vec!["daemon.port".to_owned()],
        ..Pending::default()
    };
    assert_eq!(after("[daemon]\nport = 7000\n"), waits);
    assert_eq!(after(""), Pending::default());
    std::fs::remove_file(&home.file).unwrap();
    std::fs::create_dir(&home.file).unwrap();
    home.applier.apply();
    let unread = Pending {
        unread: true,
        ..Pending::default()
    };
    assert_eq!(home.applier.pending(), unread);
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
    let own =
        crate::approver::Own::new(home.dir.path(), empty, home.applier.live.clone(), commands);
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

#[test]
fn counts_the_minutes_until_a_no_once_they_are_applied_and_not_once_they_are_gone() {
    let home = Home::started_on("apply-deny-after", "");
    let after = || home.applier.live.now().deny_after;
    let changed = || answer(&["permissions.deny_after_minutes"], &[]);
    let before = after();
    let set = home.applying("[permissions]\ndeny_after_minutes = 30\n");
    let then = after();
    let gone = home.applying("");
    assert_eq!((set, gone), (changed(), changed()));
    assert_eq!(
        [before, then, after()],
        [None, Some(std::time::Duration::from_mins(30)), None]
    );
}
