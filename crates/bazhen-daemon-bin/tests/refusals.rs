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
        "{shown}:2: daemon.port: Too small: expected number to be >=1\n{shown}:4: web.pairing: Invalid option: expected one of \"auto\"|\"always\"\n"
    );
    assert_eq!(check(), (Some(1), two));
    std::fs::write(&file, "[daemon]\nport = 7901\n").unwrap();
    assert_eq!(check(), (Some(0), format!("{shown}: no mistakes\n")));
    let names = |dir: &std::path::Path| {
        let entries = std::fs::read_dir(dir).unwrap();
        let mut names: Vec<_> = entries.map(|e| e.unwrap().file_name()).collect();
        names.sort();
        names
    };
    assert_eq!(names(&home.0), ["config", "run"]);
    assert_eq!(names(&config), ["config.toml"]);
}
