//! The daemon as a process, refusing before it serves or only checking its config. Its home's run directory is a file, so a
//! daemon that went on past the refusal would fail to start, saying something else, rather than
//! serve.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// A home of the test's own, removed when this drops.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Res<Self> {
        let dir = std::env::temp_dir().join(format!("bz-refusal-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("run"), "not a directory")?;
        Ok(Self(dir))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The daemon run with `args` and `port` as `BAZHEN_PORT` on `home`, to its end.
fn daemon(home: &Home, args: &[&str], port: &OsStr) -> Res<Output> {
    Ok(Command::new(env!("CARGO_BIN_EXE_bazhen-daemon"))
        .args(args)
        .env_clear()
        .env("HOME", &home.0)
        .env("BAZHEN_HOME", &home.0)
        .env("BAZHEN_PORT", port)
        .stdin(Stdio::null())
        .output()?)
}

fn said(output: &Output) -> (Option<i32>, String) {
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn refuses_to_serve_detached_unless_it_leads_a_session_of_its_own() {
    let home = Home::new("detached").unwrap();
    let (code, stderr) = said(&daemon(&home, &["--session"], OsStr::new("7999")).unwrap());
    assert_eq!(code, Some(1));
    assert!(stderr.contains("leads a session of its own"), "{stderr}");
}

#[test]
fn refuses_a_port_that_isnt_text_as_the_typescript_daemon_does_not_reading_it_as_unset() {
    let home = Home::new("port").unwrap();
    let (code, stderr) = said(&daemon(&home, &[], OsStr::from_bytes(b"79\xff0")).unwrap());
    assert_eq!(code, Some(1));
    assert!(stderr.contains("BAZHEN_PORT"), "{stderr}");
}

/// What `check-links` says on stdout of `printed`, given on its stdin, and how it exits.
fn check_links(home: &Home, printed: &str) -> Res<(Option<i32>, String)> {
    let file = home.0.join("printed");
    std::fs::write(&file, printed)?;
    let output = Command::new(env!("CARGO_BIN_EXE_bazhen-daemon"))
        .arg("check-links")
        .env_clear()
        .env("BAZHEN_HOME", &home.0)
        .stdin(std::fs::File::open(file)?)
        .output()?;
    Ok((output.status.code(), String::from_utf8(output.stdout)?))
}

#[test]
fn check_links_names_the_lines_on_stdin_no_link_can_take_and_fails_only_if_there_is_one() {
    let home = Home::new("links").unwrap();
    let line = |tone: &str| {
        format!(
            "{{\"id\":\"link_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d\",\"labels\":[{{\"text\":\"a\",\"tone\":\"{tone}\"}}]}}\n"
        )
    };
    let good = line("danger");
    let why = "line 2: \"tone\" is \"red\"; use neutral, accent, positive, caution, attention or \
               danger.\n";
    assert_eq!(
        [good.clone(), good + &line("red"), String::new()]
            .map(|printed| check_links(&home, &printed).unwrap()),
        [
            (Some(0), "lines that can be used: 1\n".to_owned()),
            (Some(1), why.to_owned()),
            (Some(0), "lines that can be used: 0\n".to_owned()),
        ]
    );
}

#[test]
fn check_names_every_mistake_in_the_config_and_makes_nothing_in_the_home() {
    let home = Home::new("check").unwrap();
    let port = OsStr::new("7999");
    let config = home.0.join("config");
    let file = config.join("config.toml");
    let check = || {
        let output = daemon(&home, &["check"], port).unwrap();
        assert_eq!(said(&output).1, "");
        let said = String::from_utf8(output.stdout).unwrap();
        (output.status.code(), said)
    };
    let shown = file.display();
    let none = format!("{shown}: no such file, so every setting has its default\n");
    assert_eq!(check(), (Some(0), none));
    std::fs::create_dir(&config).unwrap();
    std::fs::write(&file, "[daemon]\nport = 0\n[web]\npairing = 1\n").unwrap();
    let two = format!(
        "{shown}:2: daemon.port: Too small: expected number to be >=1\n{shown}:4: web.pairing: every browser pairs now, so there is nothing to set. Delete this line.\n"
    );
    assert_eq!(check(), (Some(1), two));
    std::fs::write(&file, "[daemon]\nport = 7901\n").unwrap();
    assert_eq!(check(), (Some(0), format!("{shown}: no mistakes\n")));
    std::fs::write(config.join("keys.toml"), "[app]\ngoto = 1\n").unwrap();
    let left = "keys.toml isn't read any more. Move its tables to [keys] in config.toml, for \
                example [terminal] to [keys.terminal].";
    let said = format!("{shown}: no mistakes\n{left}\n");
    assert_eq!(check(), (Some(0), said));
    let names = |dir: &std::path::Path| {
        let entries = std::fs::read_dir(dir).unwrap();
        let mut names: Vec<_> = entries.map(|e| e.unwrap().file_name()).collect();
        names.sort();
        names
    };
    assert_eq!(names(&home.0), ["config", "run"]);
    assert_eq!(names(&config), ["config.toml", "keys.toml"]);
}

/// What the example plugin jira-links prints where Jira names a ticket's status `status`, by a curl
/// that stands in for the real one.
fn labelled(home: &Home, status: &str) -> Res<String> {
    use std::os::unix::fs::PermissionsExt as _;
    let private = |path: &std::path::Path, text: &str, mode: u32| -> Res<()> {
        std::fs::write(path, text)?;
        Ok(std::fs::set_permissions(
            path,
            std::fs::Permissions::from_mode(mode),
        )?)
    };
    let config = home.0.join(".config");
    std::fs::create_dir_all(&config)?;
    let key = config.join("jira-links");
    private(&key, "user = \"me@example.com:made-up-token\"\n", 0o600)?;
    let issue = serde_json::json!({"key": "LK-1", "fields": {"status": {"name": status}}});
    let answer = serde_json::json!({"issues": [issue]});
    std::fs::write(home.0.join("answer"), answer.to_string())?;
    let curl = "#!/bin/sh\ncat >/dev/null\ncat \"${0%/*}/answer\"\n";
    private(&home.0.join("curl"), curl, 0o755)?;
    let link = home.0.join("given");
    let id = "link_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    let address = "https://tickets.example.com/browse/LK-1";
    let given = serde_json::json!({"id": id, "address": address});
    std::fs::write(&link, given.to_string())?;
    let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/examples/plugins/jira-links/links.sh");
    // It asks nothing of the site it comes with.
    let text = std::fs::read_to_string(shipped)?;
    let script = home.0.join("links.sh");
    let own = "\nsite=https://tickets.example.com\n";
    let text = text.replace("\nsite=https://example.atlassian.net\n", own);
    private(&script, &text, 0o755)?;
    let path = format!("{}:{}", home.0.display(), std::env::var("PATH")?);
    let output = Command::new(script)
        .env_clear()
        .env("HOME", &home.0)
        .env("PATH", path)
        .stdin(std::fs::File::open(link)?)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8(output.stderr)?.into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[test]
fn check_links_takes_what_jira_links_prints_of_a_status_of_any_name() {
    let home = Home::new("jira").unwrap();
    let text = |status: &str| {
        let printed = labelled(&home, status).unwrap();
        let (code, said) = check_links(&home, &printed).unwrap();
        let usable = format!("lines that can be used: {}\n", printed.lines().count());
        assert_eq!((code, said), (Some(0), usable), "{status:?}: {printed}");
        let line = printed.lines().next()?;
        let line: serde_json::Value = serde_json::from_str(line).unwrap();
        Some(line["labels"][0]["text"].as_str().unwrap().to_owned())
    };
    for (status, label) in [
        ("In progress", "In progress"),
        ("\"Won't\" fix \\ $(x) `y`", "\"Won't\" fix \\ $(x) `y`"),
        (
            "Pr\u{fc}fung \u{2705}\u{fe0f}",
            "Pr\u{fc}fung \u{2705}\u{fe0f}",
        ),
        (
            " a\nb\t\u{202e}c\u{2028}d\u{200b}e\u{a0}f\u{e0041}g",
            "a b c d e f g",
        ),
        (&"x".repeat(41), &"x".repeat(40)),
        (&"\u{1f600}".repeat(41), &"\u{1f600}".repeat(40)),
        (
            &format!("{} yz", "x".repeat(39)),
            &format!("{} ", "x".repeat(39)),
        ),
    ] {
        assert_eq!(text(status).as_deref(), Some(label), "{status:?}");
    }
    assert_eq!(text(" \u{200b}\n"), None);
}

#[test]
fn says_whether_it_can_go_on_with_the_database_there_and_starts_nothing() {
    let home = Home::new("fits").unwrap();
    let asked = || {
        let output = daemon(&home, &["fits"], OsStr::new("7999")).unwrap();
        let (code, stderr) = said(&output);
        let stdout = String::from_utf8(output.stdout).unwrap();
        let fits = serde_json::from_str::<serde_json::Value>(&stdout).unwrap_or_default();
        (code, fits, stderr)
    };
    let (code, fits, stderr) = asked();
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    assert_eq!(fits["database"], "new");
    assert_eq!(
        fits["holder"],
        serde_json::json!([bazhen_holder_proto::PROTOCOL_VERSION])
    );
    assert!(
        fits["version"].as_str().unwrap().starts_with("0."),
        "{fits}"
    );
    assert!(!home.0.join("data/bazhen.db").exists());
    std::fs::create_dir_all(home.0.join("data")).unwrap();
    std::fs::write(home.0.join("data/bazhen.db"), "no database").unwrap();
    let (code, _, stderr) = asked();
    assert_eq!(code, Some(1));
    assert!(
        stderr.contains("data/bazhen.db can't be read: "),
        "{stderr}"
    );
}

/// A home whose database a newer build changed, after a copy: the home, the database and the copy.
fn changed_by_a_newer(name: &str) -> Res<(Home, PathBuf, PathBuf)> {
    let home = Home::new(name)?;
    let run = home.0.join("run");
    std::fs::remove_file(&run)?;
    std::fs::create_dir(&run)?;
    std::fs::set_permissions(&run, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    let database = home.0.join("data/bazhen.db");
    std::fs::create_dir(home.0.join("data"))?;
    let copy = home
        .0
        .join("data/bazhen-before-upgrade-20270214T091200000Z.db");
    drop(bazhen_store::Store::open_layered(
        &database,
        &[bazhen_work::layer().segment()],
    )?);
    let db = rusqlite::Connection::open(&database)?;
    db.execute("VACUUM INTO ?1", [copy.to_str().ok_or("not text")?])?;
    db.execute_batch("CREATE TABLE newer (id INTEGER) STRICT;")?;
    db.execute(
        "INSERT INTO migrations VALUES ('2999-01-01-newer', '2999-01-01T00:00:00.000Z')",
        (),
    )?;
    Ok((home, database, copy))
}

fn fit_of(home: &Home) -> Res<String> {
    let output = daemon(home, &["fits"], OsStr::new("7999"))?;
    let fits: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let said = fits.get("database").and_then(|said| said.as_str());
    Ok(said.unwrap_or_default().to_owned())
}

#[test]
fn puts_the_copy_from_before_a_newer_build_back_and_says_where_the_newer_ones_database_is() {
    let (home, database, copy) = changed_by_a_newer("back").unwrap();
    assert_eq!(fit_of(&home).unwrap(), "tooNew");
    let args = ["put-back", copy.to_str().unwrap()];
    let output = daemon(&home, &args, OsStr::new("7999")).unwrap();
    assert_eq!(said(&output), (Some(0), String::new()));
    let told: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let aside = PathBuf::from(told["aside"].as_str().unwrap());
    assert_eq!(aside.parent(), database.parent());
    let is_newer = |path: &PathBuf| {
        let db = rusqlite::Connection::open(path).unwrap();
        db.prepare("SELECT id FROM newer").is_ok()
    };
    assert!(is_newer(&aside) && !is_newer(&database) && !copy.exists());
    assert_eq!(fit_of(&home).unwrap(), "opens");
}

#[test]
fn puts_nothing_back_while_a_bazhen_holds_the_data_folder_and_says_so_by_its_exit_code() {
    let (home, database, copy) = changed_by_a_newer("back-held").unwrap();
    // As one that answers on a socket of its own, so it isn't waited for.
    let socket = home.0.join("own.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        for asked in listener.incoming().flatten() {
            let mut asked = asked;
            let _ = std::io::Read::read(&mut asked, &mut [0; 1024]);
            let health = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 11\r\n\r\n{\"ok\":true}";
            let _ = std::io::Write::write_all(&mut asked, health.as_bytes());
        }
    });
    let mut lock = std::fs::File::create(home.0.join("data/bazhen.lock")).unwrap();
    std::io::Write::write_all(&mut lock, format!("{}\n", socket.display()).as_bytes()).unwrap();
    lock.lock().unwrap();
    let args = ["put-back", copy.to_str().unwrap()];
    let (code, stderr) = said(&daemon(&home, &args, OsStr::new("7999")).unwrap());
    assert_eq!(code, Some(75), "{stderr}");
    assert!(stderr.contains("uses the data folder"), "{stderr}");
    assert!(database.exists() && copy.exists());
    assert_eq!(fit_of(&home).unwrap(), "tooNew");
}

#[test]
fn moves_nothing_where_it_can_open_the_database_or_there_is_none_or_it_cant_tell() {
    let (home, database, copy) = changed_by_a_newer("back-opens").unwrap();
    let put = |args: &[&str]| daemon(&home, args, OsStr::new("7999")).unwrap();
    let copied = copy.to_str().unwrap();
    assert_eq!(said(&put(&["put-back"])).0, Some(1), "it needs a copy");
    assert_eq!(said(&put(&["put-back", copied])).0, Some(0));
    // It opens it now. Another copy beside it stays where it is.
    std::fs::copy(&database, &copy).unwrap();
    let opens = put(&["put-back", copied]);
    assert_eq!(said(&opens), (Some(0), String::new()));
    assert_eq!(opens.stdout, b"{\"aside\":null}\n");
    assert!(copy.exists());
    std::fs::write(&database, "no database").unwrap();
    let (code, stderr) = said(&put(&["put-back", copied]));
    assert_eq!(code, Some(1));
    assert!(
        stderr.contains("data/bazhen.db can't be read: "),
        "{stderr}"
    );
    assert!(copy.exists());
    std::fs::remove_file(&database).unwrap();
    assert_eq!(put(&["put-back", copied]).stdout, b"{\"aside\":null}\n");
    assert!(!database.exists() && copy.exists());
}

#[test]
fn waits_for_another_that_has_the_database_open_and_then_puts_the_copy_back() {
    let (home, database, copy) = changed_by_a_newer("back-open").unwrap();
    let other = rusqlite::Connection::open(&database).unwrap();
    let count: i64 = other
        .query_row("SELECT count(*) FROM newer", (), |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
    std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(3));
            drop(other);
        });
        let args = ["put-back", copy.to_str().unwrap()];
        let begun = std::time::Instant::now();
        let output = daemon(&home, &args, OsStr::new("7999")).unwrap();
        assert_eq!(said(&output), (Some(0), String::new()));
        assert!(begun.elapsed() > std::time::Duration::from_secs(2));
    });
    assert_eq!(fit_of(&home).unwrap(), "opens");
}

#[test]
fn waits_for_another_that_has_the_database_for_itself_before_it_looks_at_it() {
    let (home, database, copy) = changed_by_a_newer("back-alone").unwrap();
    let other = rusqlite::Connection::open(&database).unwrap();
    other
        .execute_batch("PRAGMA locking_mode = EXCLUSIVE; INSERT INTO newer VALUES (1);")
        .unwrap();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            // Longer than SQLite itself waits.
            std::thread::sleep(std::time::Duration::from_secs(6));
            drop(other);
        });
        let args = ["put-back", copy.to_str().unwrap()];
        let output = daemon(&home, &args, OsStr::new("7999")).unwrap();
        assert_eq!(said(&output), (Some(0), String::new()));
    });
    assert_eq!(fit_of(&home).unwrap(), "opens");
}

#[test]
fn tells_what_a_copy_doesnt_hold_and_goes_back_to_it_with_what_was_taken_away() {
    let (home, database, copy) = changed_by_a_newer("carry").unwrap();
    let db = rusqlite::Connection::open(&database).unwrap();
    db.execute_batch(
        "UPDATE updates SET look = 0; UPDATE task_prefixes SET last = 12 WHERE prefix = 'T';
         INSERT INTO tasks (id, title, brief, state, created_event_id, updated_event_id, created_by,
           short_prefix, short_number) VALUES ('task_1', 'A title', '', 'open', 1, 1, 'human', 'T', 12);",
    )
    .unwrap();
    let ran = |verb: &str| -> serde_json::Value {
        let args = [verb, copy.to_str().unwrap()];
        let output = daemon(&home, &args, OsStr::new("7999")).unwrap();
        assert_eq!(said(&output), (Some(0), String::new()), "{verb}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let fits = daemon(&home, &["fits"], OsStr::new("7999")).unwrap();
    let fits: serde_json::Value = serde_json::from_slice(&fits.stdout).unwrap();
    assert_eq!(fits["copy"].as_str(), copy.to_str());
    assert_eq!(
        ran("since"),
        serde_json::json!({
            "tasks": [{ "id": "T-12", "title": "A title" }],
            "core": { "agents": 0, "messages": 0, "devices": 0, "opened": [] }
        })
    );
    // While a Bazhen has the database open.
    let second = PathBuf::from(ran("try-carry")["second"].as_str().unwrap());
    assert!(second.exists());
    drop(db);
    let untouched = PathBuf::from(ran("carry")["untouched"].as_str().unwrap());
    assert!(untouched.exists() && second.exists());
    ran("put-back");
    let back = rusqlite::Connection::open(&database).unwrap();
    let kept: (i64, i64, i64) = back
        .query_row(
            "SELECT look, (SELECT last FROM task_prefixes WHERE prefix = 'T'),
               (SELECT count(*) FROM tasks) FROM updates",
            (),
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(kept, (0, 12, 0));
}

/// The error of a start in `home`, which refuses the database there.
fn refused_start(home: &Home) -> Res<String> {
    let run = home.0.join("run");
    let _ = std::fs::remove_file(&run);
    std::fs::create_dir_all(&run)?;
    std::fs::set_permissions(&run, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    let (code, stderr) = said(&daemon(home, &[], OsStr::new("7999"))?);
    assert_ne!(code, Some(0), "{stderr}");
    Ok(stderr)
}

#[test]
fn a_start_that_refuses_the_database_never_names_the_copy_a_revoked_device_is_let_in_by() {
    let (home, _, copy) = changed_by_a_newer("untouched").unwrap();
    let name = |path: &std::path::Path| path.file_name().unwrap().to_str().unwrap().to_owned();
    let said = refused_start(&home).unwrap();
    assert!(said.contains(&name(&copy)), "{said}");
    let args = ["carry", copy.to_str().unwrap()];
    let output = daemon(&home, &args, OsStr::new("7999")).unwrap();
    let told: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let untouched = PathBuf::from(told["untouched"].as_str().unwrap());
    let said = refused_start(&home).unwrap();
    assert!(said.contains(&name(&copy)), "{said}");
    assert!(!said.contains(&name(&untouched)), "{said}");
    std::fs::remove_file(&copy).unwrap();
    let said = refused_start(&home).unwrap();
    assert!(said.contains("newer"), "{said}");
    assert!(
        untouched.exists() && !said.contains(&name(&untouched)),
        "{said}"
    );
}

/// An install in `home` whose link leads to 0.2.0, the daemon's program there one that prints what it was
/// given, and this daemon's program as 0.1.0. The home's database can't be read, so that a daemon that
/// went on would fail rather than serve.
fn another_installed(home: &Home) -> Res<PathBuf> {
    let run = home.0.join("run");
    std::fs::remove_file(&run)?;
    std::fs::create_dir(&run)?;
    std::fs::set_permissions(&run, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    std::fs::create_dir(home.0.join("data"))?;
    std::fs::write(home.0.join("data/bazhen.db"), "no database")?;
    let versions = home.0.join("share/bazhen-versions");
    for version in ["0.1.0", "0.2.0"] {
        std::fs::create_dir_all(versions.join(version))?;
    }
    let own = versions.join("0.1.0/bazhen-daemon");
    std::fs::copy(env!("CARGO_BIN_EXE_bazhen-daemon"), &own)?;
    let other = versions.join("0.2.0/bazhen-daemon");
    std::fs::write(&other, "#!/bin/sh\necho \"0.2.0 with $*\"\n")?;
    std::fs::set_permissions(&other, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    std::os::unix::fs::symlink("0.2.0", versions.join("current"))?;
    Ok(own)
}

#[test]
fn becomes_the_version_that_is_installed_once_it_has_the_locks_and_only_once() {
    let home = Home::new("instead").unwrap();
    let own = another_installed(&home).unwrap();
    let run = |args: &[&str]| {
        Command::new(&own)
            .args(args)
            .env_clear()
            .envs([("HOME", &home.0), ("BAZHEN_HOME", &home.0)])
            .env("BAZHEN_PORT", "7999")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let became = run(&[]);
    assert_eq!(became.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&became.stdout),
        "0.2.0 with --instead\n"
    );
    let (_, log) = said(&became);
    assert!(
        log.contains("this daemon of 0.1.0 becomes that one"),
        "{log}"
    );
    // Another version became this one, and by now a third is installed.
    let again = run(&["--instead"]);
    let (code, stderr) = said(&again);
    assert_eq!((code, again.stdout.as_slice()), (Some(1), b"".as_slice()));
    assert!(stderr.contains("by now 0.2.0 is installed"), "{stderr}");
}
