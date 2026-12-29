//! `bazhen config check`: the mistakes in `config.toml`, found without a daemon.

use std::fmt;
use std::path::Path;

use bazhen_client::paths::Inputs;
use toml::de::{DeTable, DeValue};

use super::schema::{self, Issue, LAUNCHERS, PLUGINS, PROGRAMS};
use super::{
    Config, FileConfig, InvalidConfig, config_bytes, config_file, document, is_there,
    resolve_config,
};
use crate::in_force::Place;
use crate::keys::{self, KEYS_FILE};

/// What checking the config file found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Report {
    path: String,
    found: bool,
    mistakes: Vec<Mistake>,
    /// What the file sets that does nothing any more, by name, which is no mistake.
    unused: Vec<&'static str>,
    /// What to do with that, and with each file beside it that isn't read any more.
    left: Vec<&'static str>,
}

const COMPUTERS_DO_NOTHING: &str = "[computers] does nothing now, so you can delete it: messages with another computer are turned on in Settings, under Computers";

/// What to do with `setting`, which does nothing any more.
fn what_to_do(setting: &str) -> Option<&'static str> {
    (setting == schema::COMPUTERS).then_some(COMPUTERS_DO_NOTHING)
}

/// The file of the lists that said who is asked, which are no more.
const ANSWERS_FILE: &str = "answers.toml";
const ANSWERS_DO_NOTHING: &str = "answers.toml does nothing now, so you can delete it: [permissions] deny_after_minutes in config.toml is how long you are asked before the answer is no";

/// Something to put right: in the file at `line`, or in how its settings and the environment go
/// together.
#[derive(Debug, PartialEq, Eq)]
pub struct Mistake {
    /// Counted from 1.
    pub line: Option<usize>,
    /// The setting it is in, by its path; none for the whole file, or for a key that isn't one.
    pub setting: Option<String>,
    pub message: String,
}

impl Report {
    pub(crate) fn is_clean(&self) -> bool {
        self.mistakes.is_empty()
    }

    /// Where each mistake is, without its words, which may quote what the file holds.
    pub(crate) fn places(&self) -> Vec<Place> {
        let places = self.mistakes.iter().map(|mistake| Place {
            line: mistake.line,
            setting: mistake.setting.clone(),
        });
        places.collect()
    }

    /// Whether there was a file to check.
    pub(crate) fn found(&self) -> bool {
        self.found
    }
}

/// A line for each mistake, or one saying there is none. A message may hold a key or a value of the
/// file's, so what would break its line, or steer the terminal, is shown escaped.
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = &self.path;
        for Mistake { line, message, .. } in &self.mistakes {
            let message = in_one_line(message);
            match line {
                Some(line) => writeln!(f, "{path}:{line}: {message}")?,
                None => writeln!(f, "{message}")?,
            }
        }
        match (self.is_clean(), self.found) {
            (false, _) => {}
            (true, true) => writeln!(f, "{path}: no mistakes")?,
            (true, false) => writeln!(f, "{path}: no such file, so every setting has its default")?,
        }
        for what_to_do in &self.left {
            writeln!(f, "{what_to_do}")?;
        }
        Ok(())
    }
}

fn in_one_line(message: &str) -> String {
    message.chars().fold(String::new(), |mut shown, c| {
        if c.is_control() {
            shown.extend(c.escape_default());
        } else {
            shown.push(c);
        }
        shown
    })
}

/// Checks the config file as a daemon started now would read it, only reading.
///
/// # Errors
///
/// [`InvalidConfig`] when `--home` or `BAZHEN_HOME` isn't absolute, or the file can't be read.
pub(crate) fn check(
    inputs: &Inputs,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Report, InvalidConfig> {
    let (report, _) = read(inputs, env, config_bytes)?;
    let left = [
        (ANSWERS_FILE, ANSWERS_DO_NOTHING),
        (KEYS_FILE, keys::MOVE_THE_FILE),
    ];
    let left = left
        .into_iter()
        .filter(|(file, _)| is_there(&Path::new(&report.path).with_file_name(file)))
        .map(|(_, what_to_do)| what_to_do);
    let unused = report
        .unused
        .iter()
        .filter_map(|setting| what_to_do(setting));
    let left = unused.chain(left).collect();
    Ok(Report { left, ..report })
}

/// The same of what `bytes_of` reads of the file, with the settings it gives where it has no
/// mistake.
///
/// # Errors
///
/// [`check`]'s.
pub(crate) fn read(
    inputs: &Inputs,
    env: &dyn Fn(&str) -> Option<String>,
    bytes_of: fn(&str) -> Result<Option<Vec<u8>>, InvalidConfig>,
) -> Result<(Report, Option<Config>), InvalidConfig> {
    let (_, path) = config_file(inputs)?;
    let bytes = bytes_of(&path)?;
    let found = bytes.is_some();
    let bytes = bytes.unwrap_or_default();
    // Said beside a mistake too, which leaves no settings to ask.
    let unused =
        document(&String::from_utf8_lossy(&bytes)).map_or_default(|table| schema::unused(&table));
    let (config, mistakes) = match judged(&bytes, env) {
        Ok(config) => (Some(config), Vec::new()),
        Err(mistakes) => (None, mistakes),
    };
    let report = Report {
        path,
        found,
        mistakes,
        unused,
        left: Vec::new(),
    };
    Ok((report, config))
}

/// What is wrong with the config file `bytes`, by line: one mistake for each key. How its settings
/// go together is looked at only once each can be read, as a missing one would make others look
/// wrong, and only the first thing wrong with that is named.
pub fn mistakes(bytes: &[u8], env: &dyn Fn(&str) -> Option<String>) -> Vec<Mistake> {
    judged(bytes, env).err().unwrap_or_default()
}

/// The settings the config file `bytes` gives, or [`mistakes`].
fn judged(bytes: &[u8], env: &dyn Fn(&str) -> Option<String>) -> Result<Config, Vec<Mistake>> {
    let text = &String::from_utf8_lossy(bytes);
    let table = match document(text) {
        Ok(table) => table,
        // Its message alone: the error shown whole quotes the line, which may hold a secret.
        Err(err) => {
            return Err(vec![Mistake {
                line: err.span().map(|span| line(text, span.start)),
                setting: None,
                message: format!("Invalid TOML document: {}", err.message()),
            }]);
        }
    };
    let (file, mut issues) = schema::file_config(&table);
    let together = issues.is_empty().then(|| resolve_config(&file, env));
    issues.extend(unusable(&table, &file));
    issues.sort_by_key(|issue| issue.at);
    let clash = match together {
        Some(Ok(config)) if issues.is_empty() => return Ok(config),
        Some(Err(clash)) => Some(clash),
        _ => None,
    };
    Err(issues
        .into_iter()
        .map(|issue| Mistake {
            line: issue.at.map(|at| line(text, at)),
            setting: issue.setting,
            message: issue.message,
        })
        .chain(clash.map(|InvalidConfig(message)| {
            Mistake {
                line: None,
                setting: TOGETHER
                    .iter()
                    .find(|setting| message.starts_with(*setting))
                    .map(|&setting| setting.to_owned()),
                message,
            }
        }))
        .collect())
}

/// The settings [`resolve_config`] refuses for how they go with others or the environment, each of
/// which begins what it says.
const TOGETHER: [&str; 3] = ["agents.shell", "web.external_origins", "web.listen"];

/// What keeps a program, a plugin, a launcher or a key binding from being used, which stops no daemon.
fn unusable(root: &DeTable<'_>, config: &FileConfig) -> Vec<Issue> {
    let programs = config.programs.named.iter();
    let programs = programs.map(|(name, entry)| (name.as_str(), entry.as_ref().err()));
    let plugins = config.plugins.named.iter();
    let plugins = plugins.map(|(name, entry)| (name.as_str(), entry.as_ref().err()));
    let launchers = config.launchers.named.iter();
    let launchers = launchers.map(|(name, entry)| (name.as_str(), entry.as_ref().err()));
    let entries = programs
        .map(|(name, why)| (PROGRAMS, Some(name), why))
        .chain(plugins.map(|(name, why)| (PLUGINS, Some(name), why)))
        .chain(launchers.map(|(name, why)| (LAUNCHERS, Some(name), why)));
    [
        (PROGRAMS, None, config.programs.problem.as_ref()),
        (PLUGINS, None, config.plugins.problem.as_ref()),
        (LAUNCHERS, None, config.launchers.problem.as_ref()),
    ]
    .into_iter()
    .chain(entries)
    .filter_map(|(table, name, why)| {
        let path = name.map_or_else(|| table.to_owned(), |name| format!("{table}.{name}"));
        Some(Issue {
            at: start_of(root, table, name),
            message: format!("{path}: {}", why?),
            setting: Some(path),
        })
    })
    .chain(config.keys.problems.iter().map(|problem| Issue {
        at: Some(problem.at),
        message: problem.to_string(),
        setting: Some(problem.setting.to_owned()),
    }))
    .collect()
}

/// Where `table`, or its entry `name`, starts.
fn start_of(root: &DeTable<'_>, table: &str, name: Option<&str>) -> Option<usize> {
    let (key, value) = root.get_key_value(table)?;
    let key = match (name, value.get_ref()) {
        (Some(name), DeValue::Table(entries)) => entries.get_key_value(name)?.0,
        _ => key,
    };
    Some(key.span().start)
}

/// The line, from 1, that the byte `at` is on.
pub(crate) fn line(text: &str, at: usize) -> usize {
    text.bytes().take(at).filter(|&b| b == b'\n').count() + 1
}

#[cfg(test)]
mod tests {
    use bazhen_client::paths::Inputs;

    use super::{Mistake, Report, check, mistakes};

    const NO_ENV: &dyn Fn(&str) -> Option<String> = &|_| None;

    /// Each mistake in `text`, as its line and what it says.
    fn found(text: &str) -> Vec<(Option<usize>, String)> {
        let found = mistakes(text.as_bytes(), NO_ENV);
        found.into_iter().map(|m| (m.line, m.message)).collect()
    }

    fn at(line: usize, text: &str) -> (Option<usize>, String) {
        (Some(line), text.to_owned())
    }

    /// A person may have put a secret there, though docs/configuration.md says not to.
    #[test]
    fn a_mistake_in_a_launcher_a_program_or_the_environment_never_quotes_what_it_holds() {
        for (text, why) in [
            ("[launchers.mine]\ntool = \"SECRET\"", "its tool is one of"),
            (
                "[launchers.mine]\ntool = \"codex\"\ncommand = \"SECRET\"",
                "is a list of",
            ),
            (
                "[launchers.mine]\ntool = \"codex\"\ncommand = [\"-SECRET\"]",
                "starts with a program's name",
            ),
            (
                "[launchers.mine]\ntool = \"codex\"\ncommand = [\"x\", \"SECRET\\u200b\"]",
                "doesn't show: U+200B",
            ),
            (
                "[launchers.mine]\ntool = \"codex\"\ncommand = [\"x\", \"SECRET\", \"\"]",
                "each word of its command",
            ),
            (
                "[launchers.mine]\ntool = \"codex\"\ncommand = [\"x\"]\nmodels = [\"SECRET key\"]",
                "its models: ",
            ),
            (
                "[launchers.mine]\ntool = \"codex\"\ncommand = [\"x\"]\nenv = { KEY = \"SECRET\" }",
                "it takes tool, command",
            ),
            ("[programs.notify]\nfile = \"SECRET\"", "its file is a path"),
            (
                "[programs.notify]\nfile = \"/x\"\ntoken = \"SECRET\"",
                "it takes file and",
            ),
            (
                "[programs.notify]\nfile = \"/x\"\ntime_limit_seconds = \"SECRET\"",
                "its time_limit_seconds is",
            ),
            (
                "[agents.env]\ndeny = [\"KEY=SECRET\"]",
                "must be a variable name",
            ),
            ("[agents.env]\npassthrough = \"SECRET\"", "expected array"),
            (
                "[agents.env]\nKEY = \"SECRET\"",
                "Unrecognized key: \"KEY\"",
            ),
        ] {
            let said = found(text);
            assert_eq!(said.len(), 1, "{text}: {said:?}");
            assert!(said[0].1.contains(why), "{text}: {said:?}");
            assert!(!said[0].1.contains("SECRET"), "{text}: {said:?}");
        }
    }

    #[test]
    fn finds_every_mistake_in_every_table_each_with_its_line() {
        let text = r#"[web]
pairing = "never"
lan_port = 7942
colour = "red"

[daemon]
port = 0

[memory]
remind_at = "400k"
shorten_at = "400k"

[agents]
start_deadline_seconds = "five"
[agents.env]
deny = [
  "GOOD_*",
  "not a name",
]

[launchers.mine]
tool = "vim"

[programs.notify]
file = "bin/notify"

[programs.approver]
file = "~/bin/approver"

[colours]
"#;
        assert_eq!(
            found(text),
            [
                at(
                    2,
                    "web.pairing: every browser pairs now, so there is nothing to set. Delete this line."
                ),
                at(3, &format!("web.lan_port: {}", super::super::LOOPBACK_ONLY)),
                at(4, r#"web: Unrecognized key: "colour""#),
                at(7, "daemon.port: Too small: expected number to be >=1"),
                at(
                    10,
                    "memory.remind_at: 400000 tokens must be below memory.shorten_at, 400000, or no agent is ever reminded that its memory is nearly full"
                ),
                at(
                    14,
                    "agents.start_deadline_seconds: Invalid input: expected number, received string"
                ),
                at(
                    18,
                    "agents.env.deny.1: must be a variable name, or a prefix ending in *"
                ),
                at(
                    21,
                    r#"launchers.mine: its tool is one of "claude-code", "codex", "opencode""#
                ),
                at(
                    24,
                    "programs.notify: its file is a path that starts with / or ~/"
                ),
                at(
                    27,
                    "programs.approver: it does nothing now: the automatic approver goes by the rules in prompts/approver.md"
                ),
                at(30, r#"(top level): Unrecognized key: "colours""#),
            ]
        );
    }

    #[test]
    fn finds_each_mistake_under_plugins_on_its_line_and_quotes_nothing_of_it() {
        let text = "[plugins.status]\nfolder = \"SECRET\"\n[plugins.fine]\n[plugins.Upper]\n\
                    [plugins.odd]\nSECRET = 1\n";
        assert_eq!(
            found(text),
            [
                at(
                    1,
                    "plugins: 1 of its names can't be used: a name is 1 to 32 of a-z, 0-9 and -"
                ),
                at(
                    1,
                    "plugins.status: its folder is a path that starts with / or ~/"
                ),
                at(5, "plugins.odd: it takes folder and pages alone"),
            ]
        );
        assert_eq!(
            found("plugins = 7\n"),
            [at(1, "plugins: plugins is a table: write [plugins.<name>]")]
        );
    }

    #[test]
    fn a_limit_on_what_agents_start_is_said_to_do_nothing_any_more() {
        let gone = "Bazhen no longer limits what agents start, so delete";
        assert_eq!(
            [
                "[agents]\nmax_launched = 3\n",
                "[agents]\nshel = \"fish\"\nmax_launch_depth = 2\nmax_launched = 3\n",
                "[web]\nmax_launched = 3\n",
            ]
            .map(found),
            [
                vec![at(
                    2,
                    &format!(r#"agents: Unrecognized key: "max_launched". {gone} "max_launched""#)
                )],
                vec![at(
                    2,
                    &format!(
                        r#"agents: Unrecognized keys: "shel", "max_launch_depth", "max_launched". {gone} "max_launch_depth", "max_launched""#
                    )
                )],
                vec![at(2, r#"web: Unrecognized key: "max_launched""#)],
            ]
        );
    }

    #[test]
    fn a_table_that_is_none_and_a_name_no_longer_used_are_one_mistake_each() {
        assert_eq!(
            found("daemon = 7\nprograms = 7\nlaunchers = 7\n[bank]\npath = \"/b\"\n"),
            [
                at(1, "daemon: Invalid input: expected object, received number"),
                at(2, "programs: programs is a table: write [programs.<name>]"),
                at(
                    3,
                    "launchers: launchers is a table: write [launchers.<name>]"
                ),
                at(
                    4,
                    "bank: the bank is now the notebook: write [notebook] path instead"
                ),
            ]
        );
    }

    #[test]
    fn a_file_that_isnt_toml_names_its_line_and_never_quotes_it() {
        for wrong in [
            "command = [\"hunter2\n",
            "command = \"hunter2\n",
            "command = hunter2\n",
            "command = [\"x\" \"hunter2\"]\n",
            "command = \"x\" hunter2\n",
            "command = \"hunter2\\q\"\n",
            "command = \"hunter2\u{1}\"\n",
            "command \"hunter2\"\n",
            "command = { KEY = \"hunter2\"\n",
            "command = '''hunter2\n",
        ] {
            let broken = found(&format!("[daemon]\nport = 7901\n[launchers.mine]\n{wrong}"));
            let [(line, text)] = broken.as_slice() else {
                panic!("{broken:?}");
            };
            assert!(line.is_some_and(|line| line >= 4), "{wrong}: {line:?}");
            assert!(text.starts_with("Invalid TOML document: "), "{text}");
            assert!(!text.contains("hunter2"), "{wrong}: {text}");
        }
        assert_eq!(
            found("[daemon]\nport = 99999999999999999999\n"),
            [at(
                2,
                "Invalid TOML document: integer value cannot be represented losslessly"
            )]
        );
    }

    #[test]
    fn a_file_whose_error_has_no_place_names_no_line() {
        let key = ["a"; 81].join(".");
        assert_eq!(
            found(&format!("[daemon]\nport = 7901\n\n{key} = 1\n")),
            [(None, "Invalid TOML document: recursion limit".to_owned())]
        );
    }

    #[test]
    fn a_key_that_holds_a_line_break_is_shown_in_one_line() {
        let report = Report {
            path: "/c/config.toml".to_owned(),
            found: true,
            mistakes: mistakes(b"\"a\\nb\\u001b[2J\" = 1\n", NO_ENV),
            unused: Vec::new(),
            left: Vec::new(),
        };
        assert_eq!(
            report.to_string(),
            "/c/config.toml:1: (top level): Unrecognized key: \"a\\nb\\u{1b}[2J\"\n"
        );
    }

    #[test]
    fn settings_that_cant_go_together_are_looked_at_once_each_can_be_read() {
        let plain = "web.external_origins = [\"http://bazhen.example.com\"]\n";
        let refused = "web.external_origins: http://bazhen.example.com is plain HTTP to another host; use https";
        assert_eq!(found(plain), [(None, refused.to_owned())]);
        assert_eq!(
            found(&format!("{plain}web.listen = 1\n")),
            [at(
                2,
                r#"web.listen: Invalid option: expected one of "loopback"|"lan""#
            )]
        );
    }

    #[test]
    fn refuses_the_setting_of_who_pairs_by_its_name_whatever_it_is_set_to() {
        let refused =
            "web.pairing: every browser pairs now, so there is nothing to set. Delete this line.";
        for set in [r#""auto""#, r#""always""#, "1"] {
            assert_eq!(
                found(&format!("[web]\npairing = {set}\n")),
                [at(2, refused)]
            );
        }
    }

    #[test]
    fn refuses_the_setting_that_let_plain_http_in_by_its_name_whatever_it_is_set_to() {
        let refused = format!("web.allow_insecure_origins: {}", super::super::HTTPS_ONLY);
        for set in ["true", "false", "1"] {
            assert_eq!(
                found(&format!("[web]\nallow_insecure_origins = {set}\n")),
                [at(2, &refused)]
            );
        }
    }

    #[test]
    fn says_where_each_mistake_is_or_that_there_is_none_or_no_file() {
        let report = |found, mistakes| Report {
            path: "/c/config.toml".to_owned(),
            found,
            mistakes,
            unused: Vec::new(),
            left: Vec::new(),
        };
        let mistake = |line, message: &str| Mistake {
            setting: None,
            line,
            message: message.to_owned(),
        };
        let two = vec![mistake(Some(3), "a: b"), mistake(None, "c: d")];
        assert_eq!(
            [
                report(true, two).to_string(),
                report(true, vec![]).to_string(),
                report(false, vec![]).to_string(),
            ],
            [
                "/c/config.toml:3: a: b\nc: d\n",
                "/c/config.toml: no mistakes\n",
                "/c/config.toml: no such file, so every setting has its default\n",
            ]
        );
    }

    #[test]
    fn says_that_an_answers_toml_left_beside_it_does_nothing_whatever_else_is_wrong() {
        let dir = crate::testing::TempDir::new("check-answers-left");
        let inputs = Inputs {
            home_flag: Some(dir.path().to_str().unwrap().to_owned()),
            home: "/nowhere".to_owned(),
            ..Inputs::default()
        };
        let checked = || {
            let said = check(&inputs, NO_ENV).unwrap().to_string();
            said.lines().map(str::to_owned).collect::<Vec<_>>()
        };
        let without = checked();
        let at = dir.path().join("config/answers.toml");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, "[permissions]\n").unwrap();
        let with = checked();
        std::fs::write(at.with_file_name("config.toml"), "a = 1\n").unwrap();
        let beside_a_mistake = checked();
        assert_eq!(without.len(), 1);
        for said in [with, beside_a_mistake] {
            assert_eq!(said.len(), 2, "{said:?}");
            assert!(
                said[1].starts_with("answers.toml does nothing now"),
                "{said:?}"
            );
        }
    }

    #[test]
    fn says_that_a_computers_table_does_nothing_whatever_else_is_wrong() {
        let dir = crate::testing::TempDir::new("check-computers-left");
        let inputs = Inputs {
            home_flag: Some(dir.path().to_str().unwrap().to_owned()),
            home: "/nowhere".to_owned(),
            ..Inputs::default()
        };
        let at = dir.path().join("config/config.toml");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        for (beside, is_clean) in [("", true), ("a = 1\n", false)] {
            std::fs::write(&at, format!("{beside}[computers.mac]\nssh = 7\n")).unwrap();
            let report = check(&inputs, NO_ENV).unwrap();
            let said = report.to_string();
            let said: Vec<_> = said.lines().collect();
            assert_eq!((report.is_clean(), said.len()), (is_clean, 2), "{said:?}");
            assert!(
                said[1].starts_with("[computers] does nothing now"),
                "{said:?}"
            );
        }
    }

    #[test]
    fn finds_each_key_binding_that_cant_be_used_on_its_line_and_names_no_key_as_its_setting() {
        let text = "[keys.app]\ngoto = \"mod+k\"\ntasks = \"mod+k\"\nagent.Next = \"x\"\n\
                    [keys.terminal]\n\"Ctrl+A\" = \"x\"\n\"ctrl+a\" = \"y\"\n\"hyper+a\" = \"z\"\n\
                    [keys.secret]\n";
        let found = mistakes(text.as_bytes(), NO_ENV);
        let places: Vec<_> = found
            .iter()
            .map(|found| (found.line, found.setting.as_deref()))
            .collect();
        let (app, terminal) = (Some("keys.app"), Some("keys.terminal"));
        assert_eq!(
            places,
            [
                (Some(2), app),
                (Some(3), app),
                (Some(4), app),
                (Some(6), terminal),
                (Some(7), terminal),
                (Some(8), terminal),
                (Some(9), Some("keys")),
            ]
        );
    }

    #[test]
    fn names_the_setting_a_mistake_is_in_but_never_a_key_that_isnt_one() {
        let settings = |text: &str, env| {
            let found = mistakes(text.as_bytes(), env);
            found
                .into_iter()
                .map(|found| found.setting)
                .collect::<Vec<_>>()
        };
        let text = "secret = 1\n[daemon]\nport = 0\n[agents.env]\ndeny = [\"not a name\"]\n\
                    [programs.notify]\nfile = \"bin/notify\"\nsecret = 1\n";
        assert_eq!(
            settings(text, NO_ENV),
            [
                None,
                Some("daemon.port".to_owned()),
                Some("agents.env.deny.0".to_owned()),
                Some("programs.notify".to_owned()),
            ]
        );
        assert_eq!(settings("port = [\n", NO_ENV), [None]);
        for (text, setting) in [
            ("[agents]\nshell = \"login\"\n", "agents.shell"),
            (
                "[web]\nexternal_origins = [\"http://far.example\"]\n",
                "web.external_origins",
            ),
        ] {
            assert_eq!(settings(text, NO_ENV), [Some(setting.to_owned())], "{text}");
        }
        let port = |name: &str| (name == "BAZHEN_PORT").then(|| "x".to_owned());
        assert_eq!(settings("", &port), [None], "the environment's own");
    }
}
