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
