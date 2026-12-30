//! The unit's file: written whole from the program and the settings it starts with, and read back
//! for those two. A file without our first line is somebody else's, and nothing here changes it.

use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

/// What begins the first line of a file Bazhen wrote; the number of its form follows.
const MARK: &str = "# Written by `bazhen service install`, form ";
/// The form this build writes. One that writes another file for the same program and settings has
/// the next number.
pub const FORM: u32 = 1;

const EXEC: &str = "ExecStart=";
const ENVIRONMENT: &str = "Environment=";

/// The variables a unit carries where they are set: where the home is, and how Bazhen itself is set.
/// A start by hand hands on the same.
pub const CARRIED: [&str; 9] = [
    "BAZHEN_HOME",
    "BAZHEN_NOTEBOOK",
    "BAZHEN_PORT",
    "BAZHEN_EXTERNAL_ORIGINS",
    "BAZHEN_CLAUDE_PERMISSION_MODE",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];

/// What the unit starts, and with which variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub program: String,
    pub env: Vec<(String, String)>,
}

/// What a unit's file can't hold.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unwritable {
    #[error("{0} holds a control character, which a service can't be given")]
    Control(String),
    #[error("systemd starts no program whose path has a quote or a backslash in it, as {0} has")]
    Program(String),
}

/// What systemd takes in no program's path, however it is escaped.
const NOT_IN_A_PROGRAM: [char; 3] = ['\'', '"', '\\'];

/// A file at the unit's place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Nothing,
    /// One Bazhen didn't write, or not a file.
    Theirs,
    /// Bazhen's, of this form.
    Ours(Unit, u32),
}

impl Unit {
    /// The variable `name` it carries.
    pub fn variable(&self, name: &str) -> Option<&str> {
        let found = self.env.iter().find(|(carried, _)| carried == name);
        found.map(|(_, value)| value.as_str())
    }

    /// The file's text.
    ///
    /// # Errors
    ///
    /// [`Unwritable`] when the program's path or a variable holds a control character, and when
    /// systemd wouldn't start such a program.
    pub fn text(&self) -> Result<String, Unwritable> {
        let program =
            quoted(&self.program).ok_or_else(|| Unwritable::Control(self.program.clone()))?;
        if self.program.contains(NOT_IN_A_PROGRAM) {
            return Err(Unwritable::Program(self.program.clone()));
        }
        let [service, run] = crate::RUN;
        let environment = self.env.iter().map(|(name, value)| {
            quoted(&format!("{name}={value}"))
                .map(|given| format!("{ENVIRONMENT}{given}\n"))
                .ok_or_else(|| Unwritable::Control(name.clone()))
        });
        let environment = environment.collect::<Result<String, _>>()?;
        // KillMode: by its default systemd ends all the service ever started. OOMPolicy: by its
        // default, a server of a harness's that ran out of memory would take Bazhen along.
        // ManagedOOMPreference: systemd-oomd ends a whole cgroup, and under memory pressure in what
        // this user's manager holds it takes this one last. When swap runs out it heeds the line
        // only for root's cgroups. Up to 251 oomd passes over it, and before 248 systemd does.
        // 75 is a daemon that found another one there. RuntimeDirectory would take away the
        // terminals' sockets at each stop, so the unit doesn't name the folder.
        Ok(format!(
            "{MARK}{FORM}
# Your own additions belong in: systemctl --user edit bazhen
[Unit]
Description=Bazhen
StartLimitIntervalSec=60
StartLimitBurst=4

[Service]
Type=exec
ExecStart={program} {service} {run}
{environment}Restart=on-abnormal
RestartSec=1
KillMode=process
OOMPolicy=continue
ManagedOOMPreference=avoid
SuccessExitStatus=75

[Install]
WantedBy=default.target
"
        ))
    }

    /// What `text`, a file's, says of a unit of ours, and its form.
    fn read(text: &str) -> Option<(Self, u32)> {
        let form = text.lines().next()?.strip_prefix(MARK)?.parse().ok()?;
        let exec = text.lines().find_map(|line| line.strip_prefix(EXEC))?;
        let program = unquoted(exec).filter(|program| !program.contains(NOT_IN_A_PROGRAM))?;
        let env = text
            .lines()
            .filter_map(|line| line.strip_prefix(ENVIRONMENT))
            .map(|given| {
                let (name, value) = unquoted(given)?.split_once('=').map(owned)?;
                Some((name, value))
            })
            .collect::<Option<Vec<_>>>()?;
        Some((Self { program, env }, form))
    }

    /// Puts this unit at `path`, whole or not at all.
    ///
    /// # Errors
    ///
    /// When it can't be written there, or can't be written at all.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let text = self
            .text()
            .map_err(|why| io::Error::new(io::ErrorKind::InvalidInput, why))?;
        put(path, &text)
    }
}

fn owned((name, value): (&str, &str)) -> (String, String) {
    (name.to_owned(), value.to_owned())
}

/// What is at `path`.
///
/// # Errors
///
/// When it can't be read.
pub fn found(path: &Path) -> io::Result<Found> {
    match path.symlink_metadata() {
        Ok(at) if at.is_file() => {}
        Ok(_) => return Ok(Found::Theirs),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Found::Nothing),
        Err(err) => return Err(err),
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::InvalidData => return Ok(Found::Theirs),
        Err(err) => return Err(err),
    };
    Ok(Unit::read(&text).map_or(Found::Theirs, |(unit, form)| Found::Ours(unit, form)))
}

/// What a Bazhen that still runs as a service without a file is kept by: it starts nothing, and has
/// a stop end Bazhen alone, where systemd's default would end all it ever started.
const KEEPER: &str = "[Unit]
Description=Bazhen, until it is stopped

[Service]
Type=exec
ExecStart=/bin/false
KillMode=process
OOMPolicy=continue
ManagedOOMPreference=avoid
SuccessExitStatus=75
";

/// Copies the unit at `from` to `to`, whole or not at all; where there is none, puts one there that
/// only has a stop end Bazhen alone.
///
/// # Errors
///
/// When it can't be read or written.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    match std::fs::read_to_string(from) {
        Ok(text) => put(to, &text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => put(to, KEEPER),
        Err(err) => Err(err),
    }
}

/// Writes `text` to `path`, its folder made, by a file beside it that takes its place.
fn put(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial: PathBuf = path.with_extension("service.new");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(&partial)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&partial, path)
}

/// `text` as systemd reads one word back: in quotes, its own signs escaped. None where it holds a
/// control character, which would end the line.
fn quoted(text: &str) -> Option<String> {
    let mut quoted = String::from('"');
    for c in text.chars() {
        match c {
            c if c.is_control() => return None,
            '"' | '\\' => quoted.extend(['\\', c]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    Some(quoted)
}

/// The word that begins `line`, as [`quoted`] wrote it; none for one it didn't write.
fn unquoted(line: &str) -> Option<String> {
    let mut chars = line.strip_prefix('"')?.chars();
    let mut text = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(text),
            '\\' => text.push(chars.next().filter(|c| matches!(c, '"' | '\\'))?),
            '%' => text.push(chars.next().filter(|c| *c == '%')?),
            c => text.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn unit(program: &str, env: &[(&str, &str)]) -> Unit {
        Unit {
            program: program.to_owned(),
            env: env.iter().map(|&pair| owned(pair)).collect(),
        }
    }

    #[test]
    fn writes_a_unit_that_ends_bazhen_alone_and_brings_a_crashed_one_back() {
        let text = unit("/opt/b/bazhen", &[("BAZHEN_PORT", "7950")])
            .text()
            .unwrap();
        assert_eq!(
            text,
            "# Written by `bazhen service install`, form 1
# Your own additions belong in: systemctl --user edit bazhen
[Unit]
Description=Bazhen
StartLimitIntervalSec=60
StartLimitBurst=4

[Service]
Type=exec
ExecStart=\"/opt/b/bazhen\" service run
Environment=\"BAZHEN_PORT=7950\"
Restart=on-abnormal
RestartSec=1
KillMode=process
OOMPolicy=continue
ManagedOOMPreference=avoid
SuccessExitStatus=75

[Install]
WantedBy=default.target
"
        );
    }

    /// As systemd.syntax(7) and systemd.unit(5) have them written.
    #[test]
    fn escapes_what_systemd_would_read_as_its_own() {
        let text = unit("/a b/50%/$x", &[("BAZHEN_HOME", "/\"x\\y'%")]);
        let text = text.text().unwrap();
        for line in [
            r#"ExecStart="/a b/50%%/$x" service run"#,
            r#"Environment="BAZHEN_HOME=/\"x\\y'%%""#,
        ] {
            assert!(text.lines().any(|l| l == line), "no {line} in\n{text}");
        }
    }

    /// systemd 255 says "Executable name contains special characters" of each, however escaped.
    #[test]
    fn refuses_a_program_that_systemd_wouldnt_start() {
        for path in ["/o'brien/b", "/a\"/b", "/a\\/b"] {
            assert_eq!(
                unit(path, &[]).text(),
                Err(Unwritable::Program(path.to_owned()))
            );
        }
    }

    /// A Bazhen that runs on without its file has a stop end it alone, and nothing starts it.
    #[test]
    fn keeps_a_running_bazhen_whose_file_is_gone_by_a_unit_that_ends_it_alone() {
        let lines: Vec<&str> = KEEPER.lines().collect();
        for line in [
            "KillMode=process",
            "OOMPolicy=continue",
            "ExecStart=/bin/false",
        ] {
            assert!(lines.contains(&line), "no {line} in\n{KEEPER}");
        }
        assert!(!KEEPER.contains("Restart="), "{KEEPER}");
    }

    #[test]
    fn refuses_a_control_character_which_would_begin_a_line_of_its_own() {
        assert_eq!(
            [
                unit("/a\nExecStartPre=/x", &[]).text(),
                unit("/a", &[("BAZHEN_HOME", "/h\nUser=root")]).text(),
            ],
            [
                Err(Unwritable::Control("/a\nExecStartPre=/x".to_owned())),
                Err(Unwritable::Control("BAZHEN_HOME".to_owned())),
            ]
        );
    }

    #[test]
    fn takes_a_file_for_its_own_only_by_its_first_line_and_a_program_it_can_read() {
        let ours = unit("/a", &[]).text().unwrap();
        let newer = ours.replacen("form 1", "form 12", 1);
        assert_eq!(Unit::read(&newer), Some((unit("/a", &[]), 12)));
        let theirs = [
            "",
            "[Service]\nExecStart=\"/a\" service run\n",
            &format!("\n{ours}"),
            &ours.replacen("form 1", "form x", 1),
            &ours.replace("ExecStart=\"/a\"", "ExecStart=/a"),
            &ours.replace("ExecStart=\"/a\"", "ExecStart=\"/%h/a\""),
        ];
        for text in theirs {
            assert_eq!(Unit::read(text), None, "{text}");
        }
    }

    proptest! {
        #[test]
        fn reads_back_the_program_and_the_variables_it_wrote(
            program in "/[^\\p{Cc}'\"\\\\]{0,40}",
            values in proptest::collection::vec("[^\\p{Cc}]{0,40}", 0..4),
        ) {
            let env = CARRIED.iter().zip(values).map(|(name, value)| ((*name).to_owned(), value));
            let unit = Unit { program, env: env.collect() };
            prop_assert_eq!(Unit::read(&unit.text().unwrap()), Some((unit, FORM)));
        }

        /// Nor does it take from a file what it couldn't write there itself.
        #[test]
        fn writes_again_whatever_it_reads(
            lines in proptest::collection::vec(
                "(ExecStart=|Environment=\"A=)?\"?[a/%\\\\]{0,6}\"?( .)?", 0..5,
            ),
        ) {
            let text = format!("{MARK}{FORM}\nExecStart=\"/%%{}", lines.join("\n"));
            if let Some(read) = Unit::read(&text) {
                prop_assert_eq!(Unit::read(&read.0.text().unwrap()), Some(read));
            }
        }
    }
}
