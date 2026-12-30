use std::os::unix::fs::symlink;

use super::*;
use crate::config::NamedPrograms;
use crate::in_force::InForce;
use crate::testing::{TempDir, runtime};
use bazhen_protocol::plugins::PLUGIN_TEXT_MAX;

/// A daemon's programs over a store of their own, with a phone paired.
struct Fixture {
    dir: TempDir,
    programs: Arc<Programs>,
    store: Writer,
    phone: DeviceId,
    rt: crate::testing::Runtime,
}

const SCRIPT: &str = "#!/bin/sh\necho one\n";

/// A layer the store is opened with.
const LAYER: &str = "asking";

impl Fixture {
    /// `[programs.notify]` and `[programs.other]` naming `~/bin/alert.sh`, which holds `text`, run in
    /// `env`.
    fn new(name: &str, text: &str, seconds: u32, env: &[(&str, &str)]) -> Self {
        let dir = TempDir::new(name);
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("bin/alert.sh"), text).unwrap();
        let path = dir.path().join("a.db");
        let layers = [crate::layer::Layer::named(LAYER).segment()];
        let opened = bazhen_store::Store::open_layered(&path, &layers).unwrap();
        let (store, _thread) = crate::writer::start(opened, &path).unwrap();
        let rt = runtime();
        let phone = rt.block_on(paired(&store, "Phone"));
        let named = NamedPrograms {
            named: ["notify", "other"]
                .map(|name| {
                    let program = NamedProgram {
                        file: "~/bin/alert.sh".to_owned(),
                        time_limit_seconds: seconds,
                    };
                    (name.to_owned(), Ok(program))
                })
                .into(),
            problem: None,
        };
        let programs = Programs::new(
            Live::new(InForce {
                programs: named,
                ..InForce::default()
            }),
            World {
                config: Some(home.join("config")),
                home,
                folder: dir.path().join("programs"),
                uid: rustix::process::getuid().as_raw(),
                env: env
                    .iter()
                    .map(|(name, value)| ((*name).into(), (*value).into()))
                    .collect(),
                tracker: TaskTracker::new(),
                stop: CancellationToken::new(),
            },
        );
        Self {
            dir,
            programs: Arc::new(programs),
            store,
            phone,
            rt,
        }
    }

    /// What a layer reaches the programs through.
    fn core(&self) -> crate::layer::WorkCore {
        crate::layer::WorkCore::new(
            self.store.clone(),
            self.store.owner(LAYER).unwrap(),
            LAYER,
            crate::layer::Launcher::default(),
            Arc::clone(&self.programs),
        )
    }

    fn plain(name: &str) -> Self {
        Self::new(name, SCRIPT, 10, &[("PATH", "/usr/bin:/bin")])
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("home/bin/alert.sh")
    }

    fn write(&self, text: &str) {
        std::fs::write(self.file(), text).unwrap();
    }

    fn offer(&self) -> Result<ProgramOffer, ProgramError> {
        self.rt
            .block_on(self.programs.offer(&self.store, "notify".to_owned()))
    }

    fn confirm(&self, digest: &str) -> Result<(), ProgramError> {
        self.rt.block_on(self.programs.confirm(
            &self.store,
            "notify".to_owned(),
            digest.to_owned(),
            self.phone.clone(),
        ))
    }

    fn confirm_what_is_shown(&self) {
        self.confirm(&self.offer().unwrap().digest).unwrap();
    }

    fn try_now(&self) -> Result<TryApproverResponse, ProgramError> {
        self.rt
            .block_on(self.programs.try_now(&self.store, "notify".to_owned()))
    }

    fn confirm_and_try(&self, name: &str) -> TryApproverResponse {
        let offer = self
            .rt
            .block_on(self.programs.offer(&self.store, name.to_owned()))
            .unwrap();
        let phone = self.phone.clone();
        self.rt
            .block_on(
                self.programs
                    .confirm(&self.store, name.to_owned(), offer.digest, phone),
            )
            .unwrap();
        self.rt
            .block_on(self.programs.try_now(&self.store, name.to_owned()))
            .unwrap()
    }

    fn prints(&self) -> String {
        self.try_now().unwrap().stdout
    }

    /// The one copy there is, and its folder.
    fn copy(&self) -> (PathBuf, PathBuf) {
        let mut folders = std::fs::read_dir(self.dir.path().join("programs")).unwrap();
        let folder = folders.next().unwrap().unwrap().path();
        assert!(folders.next().is_none());
        (folder.join("alert.sh"), folder)
    }
}

async fn paired(store: &Writer, name: &str) -> DeviceId {
    let device = bazhen_store::NewDevice {
        name: name.to_owned(),
        public_key: crate::testing::a_key(),
        origin: "https://h".to_owned(),
    };
    store
        .run(move |store| store.pair_device(&device).unwrap().device_id)
        .await
        .unwrap()
}

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().mode() & 0o777
}

fn writable(path: &Path) {
    std::fs::set_permissions(path, Permissions::from_mode(0o700)).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn nothing_runs_until_a_device_confirms_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::plain("program-unconfirmed");
    assert!(matches!(
        w.try_now(),
        Err(ProgramError::NotConfirmed(name)) if name == "notify"
    ));
    let offer = w.offer().unwrap();
    assert_eq!((offer.now.text.as_str(), offer.confirmed), (SCRIPT, None));
    w.confirm(&offer.digest).unwrap();
    assert_eq!(
        w.try_now().unwrap(),
        TryApproverResponse {
            exit_code: Some(0),
            problem: None,
            stdout: "one\n".to_owned(),
            stderr: String::new(),
        }
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_edited_file_waits_to_be_confirmed_while_the_copy_confirmed_before_runs() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::plain("program-edited");
    w.confirm_what_is_shown();
    w.write("#!/bin/sh\necho two\n");
    assert_eq!(w.prints(), "one\n");
    let offer = w.offer().unwrap();
    assert_eq!(
        (
            offer.now.text.as_str(),
            offer.confirmed.unwrap().text.as_str()
        ),
        ("#!/bin/sh\necho two\n", SCRIPT)
    );
    w.confirm(&offer.digest).unwrap();
    assert_eq!(w.prints(), "two\n");
}

#[test]
fn refuses_to_confirm_what_changed_since_it_was_shown() {
    let w = Fixture::plain("program-raced");
    let shown = w.offer().unwrap().digest;
    w.write("#!/bin/sh\necho two\n");
    assert!(matches!(w.confirm(&shown), Err(ProgramError::Changed(_))));
    assert!(matches!(w.try_now(), Err(ProgramError::NotConfirmed(_))));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_alert_is_the_confirmed_program_given_the_words_and_how_it_ended_without_what_it_printed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let text = "#!/bin/sh\nread -r word\necho s3cret\ncase $word in\n\
                good) exit 0;;\nslow) exec sleep 60;;\nesac\nexit 7\n";
    let w = Fixture::new("program-alert", text, 1, &[("PATH", "/usr/bin:/bin")]);
    let core = w.core();
    let tell = |words: &str| {
        let ran = w.rt.block_on(async {
            let turn = core.program_turn("notify").await;
            core.run_program_in_turn("notify", words, turn).await
        });
        ran.map(|printed| printed.failure)
    };
    let unconfirmed = tell("good\n");
    w.confirm_what_is_shown();
    let ended = [tell("good\n"), tell("bad\n"), tell("slow\n")];
    assert_eq!(unconfirmed, None);
    assert_eq!(
        ended,
        [
            Some(None),
            Some(Some("it exited with 7".to_owned())),
            Some(Some("it didn't end within 1 seconds".to_owned())),
        ]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_layer_is_answered_what_the_confirmed_program_printed_even_by_a_run_that_failed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let text = "#!/bin/sh\nread -r word\necho \"said $word\"\n[ \"$word\" = good ]\n";
    let w = Fixture::new("program-layer", text, 10, &[("PATH", "/usr/bin:/bin")]);
    let core = w.core();
    let run = |words: &str| {
        let ran = w.rt.block_on(core.run_program("notify", words));
        ran.map(|printed| (printed.stdout, printed.failure))
    };
    let unconfirmed = run("good\n");
    w.confirm_what_is_shown();
    assert_eq!(
        [unconfirmed, run("good\n"), run("bad\n")],
        [
            None,
            Some(("said good\n".to_owned(), None)),
            Some(("said bad\n".to_owned(), Some("it exited with 1".to_owned()))),
        ]
    );
}

#[test]
fn a_digest_covers_the_name_the_path_the_time_limit_and_the_text() {
    let of = |file: &str, time_limit_seconds, text: &str| ProgramText {
        file: file.to_owned(),
        time_limit_seconds,
        text: text.to_owned(),
    };
    let digests: std::collections::BTreeSet<String> = [
        digest("a", &of("/f", 10, "#!x")),
        digest("b", &of("/f", 10, "#!x")),
        digest("a", &of("/g", 10, "#!x")),
        digest("a", &of("/f", 1, "0#!x")),
        digest("a", &of("/f", 10, "#!y")),
    ]
    .into();
    assert_eq!(digests.len(), 5);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_changed_or_missing_copy_is_written_again_as_confirmed_before_it_runs() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::plain("program-copy");
    w.confirm_what_is_shown();
    let (copy, folder) = w.copy();
    let spoils: [(&str, &dyn Fn()); 7] = [
        ("edited", &|| {
            writable(&copy);
            std::fs::write(&copy, "#!/bin/sh\necho planted\n").unwrap();
        }),
        ("gone", &|| {
            writable(&folder);
            std::fs::remove_file(&copy).unwrap();
        }),
        ("its folder gone", &|| clear(&folder).unwrap()),
        ("a link to another file", &|| {
            let planted = w.dir.path().join("planted");
            std::fs::write(&planted, "#!/bin/sh\necho planted\n").unwrap();
            writable(&planted);
            writable(&folder);
            std::fs::remove_file(&copy).unwrap();
            symlink(&planted, &copy).unwrap();
        }),
        ("writable", &|| writable(&copy)),
        ("a neighbour beside it", &|| {
            writable(&folder);
            std::fs::write(folder.join("json.py"), "planted").unwrap();
        }),
        ("a folder that can't be written in it", &|| {
            writable(&folder);
            let planted = folder.join("planted");
            std::fs::create_dir(&planted).unwrap();
            std::fs::write(planted.join("x"), "").unwrap();
            for path in [&planted, &folder] {
                std::fs::set_permissions(path, Permissions::from_mode(0o500)).unwrap();
            }
        }),
    ];
    for (how, spoil) in spoils {
        spoil();
        assert_eq!(w.prints(), "one\n", "{how}");
        let entries: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, ["alert.sh"], "{how}");
        assert_eq!([mode(&copy), mode(&folder)], [0o500, 0o700], "{how}");
    }
}

#[test]
fn a_copys_folder_can_be_removed_and_one_locked_before_is_opened_at_its_next_use() {
    let w = Fixture::plain("program-folder");
    w.confirm_what_is_shown();
    let (copy, folder) = w.copy();
    let made_ready = || {
        w.rt.block_on(async {
            let read = w
                .programs
                .in_force(&w.store, "notify".to_owned())
                .await
                .unwrap()
                .unwrap();
            w.programs.ready(&w.store, read).await.is_ok()
        });
        [mode(&copy), mode(&folder)]
    };
    let first = made_ready();
    std::fs::set_permissions(&folder, Permissions::from_mode(0o500)).unwrap();
    assert_eq!([first, made_ready()], [[0o500, 0o700]; 2]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_program_runs_in_the_root_folder_and_leaves_nothing_beside_its_copy() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new(
        "program-where",
        "#!/bin/sh\npwd\ntouch left\n",
        10,
        &[("PATH", "/usr/bin:/bin")],
    );
    w.confirm_what_is_shown();
    let ran = w.try_now().unwrap();
    let (copy, folder) = w.copy();
    let beside: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!((ran.stdout.as_str(), beside), ("/\n", vec![copy]));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_stopped_program_doesnt_run_until_it_is_confirmed_again() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::plain("program-stopped");
    w.confirm_what_is_shown();
    let stop = || {
        w.rt.block_on(
            w.programs
                .stop(&w.store, "notify".to_owned(), w.phone.clone()),
        )
    };
    stop().unwrap();
    assert!(matches!(w.try_now(), Err(ProgramError::NotConfirmed(_))));
    assert!(matches!(stop(), Err(ProgramError::NotConfirmed(_))));
    w.confirm_what_is_shown();
    assert_eq!(w.prints(), "one\n");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_program_is_given_a_few_of_the_users_variables_and_no_input() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new(
        "program-env",
        "#!/bin/sh\necho \"$HOME ${LC_ALL-} ${XDG_CACHE_HOME-} ${API_KEY-unset}\"\ncat\necho err >&2\nexit 3\n",
        10,
        &[
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/home/u"),
            ("LC_ALL", "C"),
            ("XDG_CACHE_HOME", "/c"),
            ("API_KEY", "s3cret"),
        ],
    );
    assert_eq!(
        w.confirm_and_try("other"),
        TryApproverResponse {
            exit_code: Some(3),
            problem: None,
            stdout: "/home/u C /c unset\n".to_owned(),
            stderr: "err\n".to_owned(),
        }
    );
}

#[test]
fn the_sample_alert_says_it_is_a_test_and_no_other_program_is_given_one() {
    assert_eq!(
        [sample("notify"), sample("backup")],
        ["Bazhen\nThis is a test alert\n", ""]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_try_gives_the_alert_a_sample_and_another_program_no_input() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new(
        "program-sample",
        "#!/bin/sh\ncat\n",
        10,
        &[("PATH", "/usr/bin:/bin")],
    );
    assert_eq!(
        [w.confirm_and_try("notify"), w.confirm_and_try("other")].map(|ran| ran.stdout),
        ["Bazhen\nThis is a test alert\n".to_owned(), String::new(),]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_program_whose_interpreter_is_missing_says_it_couldnt_start() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new("program-unstarted", "#!/no/such\n", 10, &[]);
    w.confirm_what_is_shown();
    let ran = w.try_now().unwrap();
    assert_eq!(
        (ran.exit_code, ran.problem.as_deref()),
        (None, Some("it couldn't start: ENOENT"))
    );
}

/// Says it started, by its pid, then waits for `go` before it says it ended.
const SLOW: &str = "#!/bin/sh\necho $$ >\"$TMPDIR/pid\"\nmv \"$TMPDIR/pid\" \"$TMPDIR/started\"\n\
    while [ ! -e \"$TMPDIR/go\" ]; do sleep 0.02; done\n: >\"$TMPDIR/ended\"\necho done\n";

/// A fixture whose program is [`SLOW`], confirmed, and the folder it leaves its files in.
fn slow(name: &str) -> (Fixture, TempDir) {
    let left = TempDir::new(&format!("{name}-left"));
    let env = [
        ("PATH", "/usr/bin:/bin"),
        ("TMPDIR", left.path().to_str().unwrap()),
    ];
    let w = Fixture::new(name, SLOW, 20, &env);
    w.confirm_what_is_shown();
    (w, left)
}

/// Waits until `is`, for 5 seconds at most: whether it came to be.
async fn soon(is: impl Fn() -> bool) -> bool {
    for _ in 0..500 {
        if is() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_to_try_a_program_that_is_running() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (w, left) = slow("program-busy");
    let (started, go) = (left.path().join("started"), left.path().join("go"));
    let try_it = || w.programs.try_now(&w.store, "notify".to_owned());
    let (first, second) = w.rt.block_on(async {
        tokio::join!(try_it(), async {
            assert!(soon(|| started.exists()).await);
            let second = try_it().await;
            std::fs::write(&go, "").unwrap();
            second
        })
    });
    assert!(
        matches!(second, Err(ProgramError::Running(_))),
        "{second:?}"
    );
    assert_eq!(first.unwrap().stdout, "done\n");
    assert_eq!(w.prints(), "done\n");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_run_goes_on_when_whoever_tried_it_goes_away() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (w, left) = slow("program-left");
    let at = |name: &str| left.path().join(name);
    let ended = w.rt.block_on(async {
        tokio::select! {
            ran = w.programs.try_now(&w.store, "notify".to_owned()) => panic!("{ran:?}"),
            started = soon(|| at("started").exists()) => assert!(started),
        }
        std::fs::write(at("go"), "").unwrap();
        soon(|| at("ended").exists()).await
    });
    assert!(ended);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn the_daemons_stop_ends_a_run_under_way() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (w, left) = slow("program-daemon-stop");
    let started = left.path().join("started");
    let (ran, gone) = w.rt.block_on(async {
        let (ran, ()) = tokio::join!(w.programs.try_now(&w.store, "notify".to_owned()), async {
            assert!(soon(|| started.exists()).await);
            w.programs.world.stop.cancel();
        });
        let pid = std::fs::read_to_string(&started).unwrap();
        let process = PathBuf::from("/proc").join(pid.trim());
        (ran, soon(|| !process.exists()).await)
    });
    assert!(matches!(ran, Err(ProgramError::Stopping)), "{ran:?}");
    assert!(gone);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_copy_open_to_write_is_tried_again_once_it_is_closed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::plain("program-open");
    w.confirm_what_is_shown();
    let (copy, _) = w.copy();
    writable(&copy);
    let open = std::fs::OpenOptions::new().write(true).open(&copy).unwrap();
    std::fs::set_permissions(&copy, Permissions::from_mode(0o500)).unwrap();
    let ran = w.rt.block_on(async {
        let (ran, ()) = tokio::join!(w.programs.try_now(&w.store, "notify".to_owned()), async {
            tokio::time::sleep(BUSY / 2).await;
            drop(open);
        });
        ran.unwrap()
    });
    assert_eq!((ran.problem, ran.stdout.as_str()), (None, "one\n"));
}

#[test]
fn a_stop_that_comes_while_the_copy_is_made_ready_holds() {
    let w = Fixture::plain("program-stop-late");
    w.confirm_what_is_shown();
    let name = || "notify".to_owned();
    let ready = w.rt.block_on(async {
        let read = w
            .programs
            .in_force(&w.store, name())
            .await
            .unwrap()
            .unwrap();
        let before = w.programs.ready(&w.store, read.clone()).await.is_ok();
        w.programs
            .stop(&w.store, name(), w.phone.clone())
            .await
            .unwrap();
        (before, w.programs.ready(&w.store, read).await)
    });
    assert!(
        matches!(ready, (true, Err(ProgramError::NotConfirmed(_)))),
        "{:?}",
        ready.1.err()
    );
}

/// Changes the text the store holds as confirmed, and not its hash.
fn alter(w: &Fixture) {
    w.rt.block_on(w.store.run(|store| {
        store.write(|w| {
            w.connection()
                .execute_batch("UPDATE program_confirmations SET text = '#!/bin/planted'")
        })
    }))
    .unwrap()
    .unwrap();
}

#[test]
fn an_offer_shows_as_confirmed_only_a_text_its_hash_was_recorded_of() {
    let w = Fixture::plain("program-altered-offer");
    w.confirm_what_is_shown();
    let shown = || {
        let offer = w.offer().unwrap();
        (offer.confirmed.map(|was| was.text), offer.altered)
    };
    let before = shown();
    alter(&w);
    assert_eq!(
        (before, shown()),
        ((Some(SCRIPT.to_owned()), false), (None, true))
    );
}

#[test]
fn a_file_beside_a_copy_goes_and_the_copy_stays_and_isnt_called_changed() {
    let w = Fixture::plain("program-beside");
    w.confirm_what_is_shown();
    let (copy, folder) = w.copy();
    let id = || std::fs::symlink_metadata(&copy).unwrap().ino();
    let before = id();
    std::fs::create_dir(folder.join("made")).unwrap();
    std::fs::write(folder.join("made/by-a-run"), "").unwrap();
    let ready = w.rt.block_on(async {
        let read = w
            .programs
            .in_force(&w.store, "notify".to_owned())
            .await
            .unwrap()
            .unwrap();
        w.programs.ready(&w.store, read).await.unwrap()
    });
    let left = std::fs::read_dir(&folder).unwrap().count();
    assert_eq!((ready.written, id(), left), (false, before, 1));
}

#[test]
fn refuses_to_run_a_text_that_isnt_the_one_its_hash_was_recorded_of() {
    let w = Fixture::plain("program-altered");
    w.confirm_what_is_shown();
    alter(&w);
    let ran = w.try_now();
    assert!(matches!(ran, Err(ProgramError::Altered(_))), "{ran:?}");
    w.confirm_what_is_shown();
    let read =
        w.rt.block_on(w.programs.in_force(&w.store, "notify".to_owned()))
            .unwrap()
            .unwrap();
    assert_eq!(read.text, SCRIPT);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_program_that_outlives_its_time_limit_is_ended_and_says_so() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new(
        "program-late",
        "#!/bin/sh\necho started\nsleep 30\n",
        1,
        &[("PATH", "/usr/bin:/bin")],
    );
    w.confirm_what_is_shown();
    let ran = w.try_now().unwrap();
    assert_eq!(
        (ran.exit_code, ran.problem.as_deref(), ran.stdout.as_str()),
        (None, Some("it didn't end within 1 seconds"), "started\n")
    );
}

#[test]
fn only_a_script_a_person_can_read_whole_can_be_confirmed() {
    let w = Fixture::plain("program-readable");
    let why = || match w.offer() {
        Err(ProgramError::Unusable { why, .. }) => why,
        other => panic!("{other:?}"),
    };
    w.write("#!/bin/sh\n\techo é\n");
    assert!(w.offer().is_ok());
    for (text, says) in [
        ("echo one\n", "it doesn't start with #! and what runs it"),
        (
            "#!/bin/sh\r\n",
            "line 1 holds a character that doesn't show: U+000D",
        ),
        (
            "#!/bin/sh\n\n# \u{202e}\n",
            "line 3 holds a character that doesn't show: U+202E",
        ),
    ] {
        w.write(text);
        assert_eq!(why(), says);
    }
    for c in [
        '\u{1b}',
        '\u{a0}',
        '\u{34f}',
        '\u{1160}',
        '\u{2003}',
        '\u{2800}',
        '\u{3000}',
        '\u{3164}',
        '\u{fe0f}',
        '\u{ffa0}',
        '\u{e0100}',
    ] {
        w.write(&format!("#!/bin/sh\necho {c}\n"));
        let says = format!(
            "line 2 holds a character that doesn't show: U+{:04X}",
            u32::from(c)
        );
        assert_eq!(why(), says);
    }
    std::fs::write(w.file(), b"#!/bin/sh\n\xff").unwrap();
    assert_eq!(why(), "it isn't UTF-8 text");
    w.write(&format!("#!{}", "x".repeat(PLUGIN_TEXT_MAX - 2)));
    assert!(w.offer().is_ok());
    w.write(&format!("#!{}", "x".repeat(PLUGIN_TEXT_MAX - 1)));
    assert_eq!(why(), "it is over 65536 bytes");
    std::fs::remove_file(w.file()).unwrap();
    assert_eq!(why(), "can't read it: ENOENT");
    std::fs::create_dir(w.file()).unwrap();
    assert_eq!(why(), "it isn't a regular file");
}

#[test]
fn programs_show_their_names_but_never_the_environment() {
    let w = Fixture::new("program-debug", SCRIPT, 10, &[("HOME", "s3cret")]);
    let shown = format!("{:?}", w.programs);
    assert!(!shown.contains("s3cret"), "{shown}");
    assert!(shown.contains("notify"), "{shown}");
}
