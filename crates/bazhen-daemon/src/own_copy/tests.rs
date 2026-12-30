use std::os::unix::fs::symlink;

use super::*;
use crate::testing::TempDir;

const RUN: &str = "#!/bin/sh\necho one\n";

/// A program, and a text in a folder below it.
const FILES: [CopyFile<'static>; 2] = [
    CopyFile {
        path: "run.sh",
        text: RUN,
        is_program: true,
    },
    CopyFile {
        path: "lib/words.txt",
        text: "words",
        is_program: false,
    },
];

const fn meant(is_closed: bool) -> Meant<'static> {
    Meant {
        name: "tickets",
        folder: "digest",
        files: &FILES,
        is_closed,
    }
}

/// Copies in a folder of the test's own.
struct Fixture {
    copies: Copies,
    dir: TempDir,
}

impl Fixture {
    fn new(name: &str) -> Self {
        Self::within(name, Env::default())
    }

    /// The same, of a user whose variables are `env`.
    fn within(name: &str, env: Env) -> Self {
        let dir = TempDir::new(name);
        let uid = rustix::process::getuid().as_raw();
        let copies = Copies::new(dir.path().join("copies"), uid, env);
        Self { copies, dir }
    }

    /// How a run of the script `text` ended.
    fn runs(&self, text: &str) -> Outcome {
        let files = [CopyFile {
            path: "run.sh",
            text,
            is_program: true,
        }];
        let meant = Meant {
            files: &files,
            ..meant(true)
        };
        let ready = async || Ok::<_, CopyError>(self.copies.ready(&meant)?.folder.join("run.sh"));
        let ran = self.copies.run(b"", Duration::from_secs(60), 4096, ready);
        crate::testing::runtime().block_on(ran).unwrap()
    }
}

/// `TempDir` can't remove what is in a folder that is closed.
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = clear(self.dir.path());
    }
}

/// What is in `folder` and below it, by path, each with its mode, and its text where it is a file.
fn within(folder: &Path) -> BTreeMap<String, (u32, Option<String>)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            let meta = symlink_metadata(&path).unwrap();
            let text = meta
                .is_file()
                .then(|| std::fs::read_to_string(&path).unwrap());
            if meta.is_dir() {
                folders.push(path.clone());
            }
            let below = path.strip_prefix(folder).unwrap();
            found.insert(below.display().to_string(), (mode(&meta), text));
        }
    }
    found
}

/// What a copy of [`FILES`] holds, its folders of mode `folder`.
fn as_meant(folder: u32) -> BTreeMap<String, (u32, Option<String>)> {
    [
        ("lib", (folder, None)),
        ("lib/words.txt", (0o400, Some("words"))),
        ("run.sh", (0o500, Some(RUN))),
    ]
    .map(|(path, (mode, text))| (path.to_owned(), (mode, text.map(str::to_owned))))
    .into()
}

fn mode_of(path: &Path) -> u32 {
    mode(&symlink_metadata(path).unwrap())
}

/// Which files the ones of the copy in `folder` are.
fn inodes(folder: &Path) -> [u64; 2] {
    FILES.map(|file| symlink_metadata(folder.join(file.path)).unwrap().ino())
}

#[test]
fn a_copy_holds_each_file_with_its_mark_in_folders_that_are_closed_where_they_should_be() {
    for (is_closed, folder_mode) in [(true, 0o500), (false, 0o700)] {
        let w = Fixture::new("own-copy");
        let made = w.copies.ready(&meant(is_closed)).unwrap();
        assert!(made.written);
        assert_eq!(mode_of(&made.folder), folder_mode);
        assert_eq!(within(&made.folder), as_meant(folder_mode));
    }
}

#[test]
fn what_lies_beside_a_good_copy_goes_and_its_files_are_not_written_again() {
    let w = Fixture::new("own-copy-beside");
    let folder = w.copies.ready(&meant(true)).unwrap().folder;
    let before = inodes(&folder);
    for path in [&folder, &folder.join("lib")] {
        set_mode(path, 0o700).unwrap();
        std::fs::write(path.join("json.py"), "planted").unwrap();
        std::fs::create_dir(path.join("made")).unwrap();
        std::fs::write(path.join("made/x"), "").unwrap();
        set_mode(&path.join("made"), 0o500).unwrap();
        symlink(w.dir.path(), path.join("link")).unwrap();
    }
    let again = w.copies.ready(&meant(true)).unwrap();
    assert_eq!((again.written, inodes(&folder)), (false, before));
    assert_eq!(mode_of(&folder), 0o500);
    assert_eq!(within(&folder), as_meant(0o500));
    assert!(w.dir.path().join("copies").is_dir());
}

#[test]
fn a_folder_of_a_good_copy_gets_its_mode_back_and_no_file_is_written_again() {
    for (is_closed, right) in [(true, 0o500), (false, 0o700)] {
        let w = Fixture::new("own-copy-modes");
        let folder = w.copies.ready(&meant(is_closed)).unwrap().folder;
        let before = inodes(&folder);
        for wrong in [0o755, 0o100] {
            for path in [&folder.join("lib"), &folder] {
                set_mode(path, wrong).unwrap();
            }
            let again = w.copies.ready(&meant(is_closed)).unwrap();
            assert_eq!((again.written, inodes(&folder)), (false, before));
            assert_eq!(mode_of(&folder), right);
            assert_eq!(within(&folder), as_meant(right));
        }
    }
}

#[test]
fn a_copy_that_differs_in_anything_is_written_anew() {
    let w = Fixture::new("own-copy-differs");
    let folder = w.copies.ready(&meant(true)).unwrap().folder;
    let (words, run) = (folder.join("lib/words.txt"), folder.join("run.sh"));
    let spoils: [(&str, &dyn Fn()); 8] = [
        ("a text", &|| {
            set_mode(&words, 0o600).unwrap();
            std::fs::write(&words, "other").unwrap();
            set_mode(&words, 0o400).unwrap();
        }),
        ("a file that can be written", &|| {
            set_mode(&words, 0o600).unwrap();
        }),
        ("a program that isn't one", &|| {
            set_mode(&run, 0o400).unwrap();
        }),
        ("a text that is a program", &|| {
            set_mode(&words, 0o500).unwrap();
        }),
        ("a link to a file that is as it should be", &|| {
            set_mode(words.parent().unwrap(), 0o700).unwrap();
            std::fs::rename(&words, w.dir.path().join("words.txt")).unwrap();
            symlink(w.dir.path().join("words.txt"), &words).unwrap();
        }),
        ("a file gone", &|| std::fs::remove_file(&run).unwrap()),
        ("a folder gone", &|| clear(&folder.join("lib")).unwrap()),
        ("all of it gone", &|| clear(&folder).unwrap()),
    ];
    for (how, spoil) in spoils {
        set_mode(&folder, 0o700).unwrap();
        spoil();
        assert!(w.copies.ready(&meant(true)).unwrap().written, "{how}");
        assert_eq!(within(&folder), as_meant(0o500), "{how}");
    }
}

#[test]
fn a_link_in_place_of_a_folder_is_replaced_and_nothing_changes_where_it_leads() {
    for below in ["", "lib"] {
        let w = Fixture::new("own-copy-link");
        let folder = w.copies.ready(&meant(true)).unwrap().folder;
        // Where it leads holds all that the copy should.
        let place = in_folder(&folder, Path::new(below));
        let elsewhere = w.dir.path().join("mine");
        // One that is closed can't be moved.
        for path in [&folder, &place] {
            set_mode(path, 0o700).unwrap();
        }
        std::fs::rename(&place, &elsewhere).unwrap();
        set_mode(&elsewhere, 0o755).unwrap();
        std::fs::write(elsewhere.join("notes"), "mine").unwrap();
        symlink(&elsewhere, &place).unwrap();
        let before = within(&elsewhere);

        assert!(w.copies.ready(&meant(true)).unwrap().written, "{below}");
        assert_eq!(within(&folder), as_meant(0o500), "{below}");
        assert!(symlink_metadata(&folder).unwrap().is_dir(), "{below}");
        assert_eq!(mode_of(&elsewhere), 0o755, "{below}");
        assert_eq!(within(&elsewhere), before, "{below}");
    }
}

#[test]
fn a_copy_that_is_another_users_is_refused() {
    let mut w = Fixture::new("own-copy-owner");
    let folder = w.copies.ready(&meant(true)).unwrap().folder;
    w.copies.uid += 1;
    assert!(!w.copies.holds(&folder, &meant(true)), "whose files are");
    let refused = w.copies.ready(&meant(true));
    assert!(matches!(refused, Err(CopyError::Folder(_))), "{refused:?}");
    assert_eq!(within(&folder), as_meant(0o500));
}

#[test]
fn a_link_in_place_of_the_folder_of_copies_is_refused_and_nothing_changes_where_it_leads() {
    for mode in [0o500, 0o755] {
        let w = Fixture::new("own-copy-linked");
        let copy = w.copies.ready(&meant(true)).unwrap().folder;
        set_mode(&copy, 0o700).unwrap();
        std::fs::write(copy.join("notes"), "mine").unwrap();
        set_mode(&copy, mode).unwrap();
        let (place, elsewhere) = (w.dir.path().join("copies"), w.dir.path().join("mine"));
        std::fs::rename(&place, &elsewhere).unwrap();
        set_mode(&elsewhere, 0o755).unwrap();
        symlink(&elsewhere, &place).unwrap();
        let before = within(&elsewhere);

        let refused = w.copies.ready(&meant(true));
        assert!(matches!(refused, Err(CopyError::Folder(_))), "{refused:?}");
        assert_eq!(mode_of(&elsewhere), 0o755);
        assert_eq!(within(&elsewhere), before);
    }
}

#[test]
fn a_file_whose_path_leads_out_of_the_copy_is_refused_and_nothing_is_written() {
    let w = Fixture::new("own-copy-outside");
    let out = w.dir.path().join("out.sh");
    let absolute = out.to_str().unwrap();
    for path in [
        absolute,
        "../../out.sh",
        "lib/../../../out.sh",
        "..",
        "./a",
        "a//b",
        "",
    ] {
        let files = [CopyFile {
            path,
            text: RUN,
            is_program: true,
        }];
        let refused = w.copies.ready(&Meant {
            files: &files,
            ..meant(true)
        });
        assert!(
            matches!(&refused, Err(CopyError::Outside(name)) if name == "tickets"),
            "{path}: {refused:?}"
        );
    }
    assert!(!out.exists());
    assert!(!w.dir.path().join("copies").exists());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_run_is_given_these_of_the_users_variables_and_no_others() {
    bazhen_test_signal::require_sandbox().unwrap();
    let kept = [
        "PATH",
        "HOME",
        "USER",
        "LOGNAME",
        "SHELL",
        "LANG",
        "TZ",
        "TMPDIR",
        "LC_ALL",
        "XDG_CACHE_HOME",
    ];
    let left = ["API_KEY", "BAZHEN_HOME", "EDITOR", "https_proxy", "PATHS"];
    let is_set = |name: &str| format!("[ -n \"${{{name}+set}}\" ] && echo {name}\n");
    let script = kept.into_iter().chain(left).map(is_set);
    let script = format!("#!/bin/sh\n{}cat\nexit 3\n", script.collect::<String>());
    let value = |name: &str| if name == "PATH" { "/usr/bin:/bin" } else { "x" };
    let env = kept.into_iter().chain(left);
    let env = env.map(|name| (name.into(), value(name).into()));
    let f = Fixture::within("own-copy-env", env.collect());
    let ran = f.runs(&script);
    assert_eq!((ran.exit_code, ran.problem), (Some(3), None));
    assert_eq!(ran.stdout.lines().collect::<Vec<_>>(), kept);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_script_whose_interpreter_is_missing_says_it_couldnt_start() {
    bazhen_test_signal::require_sandbox().unwrap();
    let ran = Fixture::new("own-copy-unstarted").runs("#!/no/such\n");
    assert_eq!(
        (ran.exit_code, ran.problem.as_deref()),
        (None, Some("it couldn't start: ENOENT"))
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_copy_open_to_write_is_tried_again_once_it_is_closed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = Fixture::new("own-copy-open");
    let meant = meant(true);
    let copy = f.copies.ready(&meant).unwrap().folder.join("run.sh");
    set_mode(&copy, 0o700).unwrap();
    let open = std::fs::OpenOptions::new().write(true).open(&copy).unwrap();
    set_mode(&copy, 0o500).unwrap();
    let ready = async || Ok::<_, CopyError>(f.copies.ready(&meant)?.folder.join("run.sh"));
    let ran = crate::testing::runtime().block_on(async {
        let run = f.copies.run(b"", Duration::from_secs(60), 4096, ready);
        let closed = async {
            tokio::time::sleep(BUSY / 2).await;
            drop(open);
        };
        tokio::join!(run, closed).0.unwrap()
    });
    assert_eq!((ran.problem, ran.stdout.as_str()), (None, "one\n"));
}

#[test]
fn how_a_run_ended_shows_lengths_but_never_what_was_printed() {
    let ran = Outcome {
        exit_code: Some(3),
        problem: None,
        stdout: "s3cret".to_owned(),
        stderr: "s3cret".to_owned(),
    };
    let shown = format!("{ran:?}");
    assert!(!shown.contains("s3cret"), "{shown}");
    assert!(shown.contains("stdout: 6"), "{shown}");
}
