//! `[launchers.<name>]`: a harness started through the user's own command. An entry that can't be
//! used never stops the daemon: it is kept with why, for whoever would start an agent through it.

use std::collections::BTreeMap;

use bazhen_core::text::hidden;
use bazhen_harness::{ELSEWHERE, takes_launcher};
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::names::{
    EFFORT_RULE, Effort, LAUNCHER_NAME_RULE, LauncherName, MODEL_NAME_RULE, ModelName,
};
use toml::de::DeValue;

use crate::config::holds_hidden;

/// The most launchers the file may name.
const LAUNCHERS_MAX: usize = 16;
/// The most words a launcher's command has, and the most bytes one word has.
const WORDS_MAX: usize = 32;
const WORD_MAX: usize = 1024;
/// The most models a launcher offers.
const MODELS_MAX: usize = 32;

pub(super) const KEYS: [&str; 5] = ["tool", "command", "models", "model", "effort"];
pub(super) const REMOTE_KEYS: [&str; 6] = ["tool", "look", "connect", "remote", "model", "effort"];

/// What `[launchers]` says: each entry, or why it can't be used, by name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NamedLaunchers {
    pub named: BTreeMap<LauncherName, Result<NamedLauncher, String>>,
    /// What is wrong with the table itself, such as names that can't be used.
    pub problem: Option<String>,
}

/// A harness, and the command run in place of its own; or the one that says where the harness's
/// server on another computer is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedLauncher {
    pub tool: HarnessId,
    /// The program, by its name or absolute path, then its arguments. No shell reads them.
    pub command: Vec<String>,
    /// For a server elsewhere, the command that opens the way there, where it isn't always open. It
    /// may start that computer, so it is run only when a person says so.
    pub connect: Option<Vec<String>>,
    /// The models offered for it, in the file's order. None for a server elsewhere, which is asked.
    pub models: Vec<ModelName>,
    /// What its new sessions start on where a launch names no model.
    pub model: Option<ModelName>,
    /// The effort they start at, on that model.
    pub effort: Option<Effort>,
    /// Whether its agents work on another computer: `command` then starts nothing, and says where
    /// their server is.
    pub remote: bool,
}

/// `[launchers]`, whatever it holds.
pub(super) fn launchers(value: &DeValue<'_>) -> NamedLaunchers {
    let DeValue::Table(entries) = value else {
        return NamedLaunchers {
            problem: Some("launchers is a table: write [launchers.<name>]".to_owned()),
            ..NamedLaunchers::default()
        };
    };
    let mut named: BTreeMap<_, _> = entries
        .iter()
        .filter_map(|(name, entry)| {
            let name = LauncherName::parse(name.get_ref())?;
            let read = launcher(name.as_str(), entry.get_ref());
            Some((name, read))
        })
        .collect();
    let misnamed = entries.len() - named.len();
    let mut problems = Vec::new();
    if misnamed > 0 {
        problems.push(format!(
            "{misnamed} of its names can't be used: {LAUNCHER_NAME_RULE}"
        ));
    }
    if named.len() > LAUNCHERS_MAX {
        problems.push(format!(
            "it names {} launchers, and only the first {LAUNCHERS_MAX} by name are read",
            named.len()
        ));
    }
    while named.len() > LAUNCHERS_MAX {
        named.pop_last();
    }
    NamedLaunchers {
        named,
        problem: (!problems.is_empty()).then(|| problems.join("; ")),
    }
}

fn launcher(name: &str, entry: &DeValue<'_>) -> Result<NamedLauncher, String> {
    if HarnessId::parse(name).is_some() {
        return Err("it has a tool's own name: give it another".to_owned());
    }
    let DeValue::Table(entry) = entry else {
        return Err("it is a table, with tool, command and models".to_owned());
    };
    let get = |key: &str| entry.get(key).map(toml::Spanned::get_ref);
    let tool = match get("tool") {
        Some(DeValue::String(tool)) => HarnessId::parse(tool).filter(|tool| may_name(*tool)),
        _ => None,
    }
    .ok_or_else(|| {
        let tools: Vec<_> = HarnessId::ALL
            .iter()
            .filter(|tool| may_name(**tool))
            .map(|h| format!("\"{}\"", h.as_str()))
            .collect();
        format!("its tool is one of {}", tools.join(", "))
    })?;
    let only = |keys: &[&str]| {
        entry
            .keys()
            .all(|key| keys.contains(&key.get_ref().as_ref()))
    };
    if tool == ELSEWHERE {
        if get("server").is_some() {
            return Err(
                "it takes look and connect in place of server: look says where the server is \
                 and starts nothing, and connect opens the way there, once you say so"
                    .to_owned(),
            );
        }
        if !only(&REMOTE_KEYS) {
            return Err(format!(
                "for {} it takes tool, look, connect, remote, model and effort alone",
                tool.as_str()
            ));
        }
        if !matches!(get("remote"), Some(DeValue::Boolean(true))) {
            return Err(format!(
                "for {} it needs remote = true: its server is another computer's",
                tool.as_str()
            ));
        }
        let look = command("look", get("look"))?;
        let connect = get("connect").map(|words| command("connect", Some(words)));
        let model = get("model").map(model_there).transpose()?;
        let effort = get("effort").map(effort).transpose()?;
        if effort.is_some() && model.is_none() {
            return Err("its effort is a model's: name its model too".to_owned());
        }
        return Ok(NamedLauncher {
            tool,
            command: look,
            connect: connect.transpose()?,
            models: Vec::new(),
            model,
            effort,
            remote: true,
        });
    }
    if !only(&KEYS) {
        return Err("it takes tool, command, models, model and effort alone".to_owned());
    }
    Ok(NamedLauncher {
        tool,
        command: command("command", get("command"))?,
        connect: None,
        models: get("models").map_or_else(|| Ok(Vec::new()), models)?,
        model: get("model").map(model).transpose()?,
        effort: get("effort").map(effort).transpose()?,
        remote: false,
    })
}

/// Whether an entry may name `tool`: opencode only where its server is another computer's.
fn may_name(tool: HarnessId) -> bool {
    takes_launcher(tool) || tool == ELSEWHERE
}

/// The model of a launcher's new sessions, as its harness names it.
fn model(value: &DeValue<'_>) -> Result<ModelName, String> {
    let named = match value {
        DeValue::String(name) => ModelName::parse(name),
        _ => None,
    };
    named.ok_or_else(|| format!("its model: {MODEL_NAME_RULE}"))
}

/// The effort they start at, in the harness's own word.
fn effort(value: &DeValue<'_>) -> Result<Effort, String> {
    let named = match value {
        DeValue::String(word) => Effort::parse(word),
        _ => None,
    };
    named.ok_or_else(|| format!("its effort: {EFFORT_RULE}"))
}

/// The model of opencode's new sessions, which names its provider too.
pub(super) fn model_there(value: &DeValue<'_>) -> Result<ModelName, String> {
    let named = match value {
        DeValue::String(name) => ModelName::parse(name),
        _ => None,
    };
    let whole = |name: &ModelName| {
        let parts = name.as_str().split_once('/');
        parts.is_some_and(|(provider, model)| !provider.is_empty() && !model.is_empty())
    };
    named.filter(whole).ok_or_else(|| {
        "its model is named with its provider, such as \"provider/model\"".to_owned()
    })
}

fn texts<'a>(value: &'a DeValue<'_>) -> Option<Vec<&'a str>> {
    let DeValue::Array(items) = value else {
        return None;
    };
    items
        .iter()
        .map(|item| match item.get_ref() {
            DeValue::String(text) => Some(text.as_ref()),
            _ => None,
        })
        .collect()
}

/// The words of the command under `key`.
fn command(key: &str, value: Option<&DeValue<'_>>) -> Result<Vec<String>, String> {
    let words = value
        .and_then(texts)
        .filter(|words| (1..=WORDS_MAX).contains(&words.len()))
        .ok_or_else(|| {
            format!("its {key} is a list of 1 to {WORDS_MAX} words, such as [\"wrapper\", \"run\"]")
        })?;
    if words
        .iter()
        .any(|word| word.is_empty() || word.len() > WORD_MAX)
    {
        return Err(format!("each word of its {key} is 1 to {WORD_MAX} bytes"));
    }
    if let Some(c) = words
        .iter()
        .flat_map(|word| word.chars())
        .find(|c| hidden(*c))
    {
        return Err(format!("a word of its {key} {}", holds_hidden(c)));
    }
    let program = words.first().copied().unwrap_or_default();
    if program.starts_with(['-', '~']) || (program.contains('/') && !program.starts_with('/')) {
        return Err(format!(
            "its {key} starts with a program's name, or its whole path from /"
        ));
    }
    Ok(words.into_iter().map(str::to_owned).collect())
}

fn models(value: &DeValue<'_>) -> Result<Vec<ModelName>, String> {
    let names = texts(value)
        .filter(|names| names.len() <= MODELS_MAX)
        .ok_or_else(|| format!("its models are a list of at most {MODELS_MAX} names"))?;
    let mut read = Vec::new();
    for name in names {
        let model =
            ModelName::parse(name).ok_or_else(|| format!("its models: {MODEL_NAME_RULE}"))?;
        if !read.contains(&model) {
            read.push(model);
        }
    }
    Ok(read)
}

#[cfg(test)]
mod tests {
    use super::super::{FileConfig, InvalidConfig, parse_config};
    use super::*;

    fn read(toml: &str) -> Result<FileConfig, InvalidConfig> {
        parse_config("/c/config.toml", toml.as_bytes())
    }

    fn with(named: &[(&str, Result<NamedLauncher, &str>)], problem: Option<&str>) -> FileConfig {
        FileConfig {
            port: Some(7901),
            launchers: NamedLaunchers {
                named: named
                    .iter()
                    .map(|(name, entry)| {
                        let name = LauncherName::parse(name).unwrap();
                        (name, entry.clone().map_err(str::to_owned))
                    })
                    .collect(),
                problem: problem.map(str::to_owned),
            },
            ..FileConfig::default()
        }
    }

    fn wrapped(models: &[&str]) -> NamedLauncher {
        NamedLauncher {
            tool: HarnessId::ALL[0],
            command: vec!["wrapper".to_owned(), "claude".to_owned()],
            connect: None,
            models: models
                .iter()
                .map(|m| ModelName::parse(m).unwrap())
                .collect(),
            model: None,
            effort: None,
            remote: false,
        }
    }

    /// A file whose one launcher, `mine`, holds `body`, with a setting that must still be read.
    fn one(body: &str) -> String {
        format!("daemon.port = 7901\n[launchers.mine]\n{body}\n")
    }

    const COMMAND: &str = "command = [\"wrapper\", \"claude\"]";

    #[test]
    fn reads_a_launcher_with_its_tool_command_and_models() {
        assert_eq!(
            read(&one(&format!(
                "tool = \"claude-code\"\n{COMMAND}\nmodels = [\"big\", \"small\", \"big\"]"
            ))),
            Ok(with(&[("mine", Ok(wrapped(&["big", "small"])))], None))
        );
        assert_eq!(
            read(&one(&format!("tool = \"claude-code\"\n{COMMAND}"))),
            Ok(with(&[("mine", Ok(wrapped(&[])))], None))
        );
    }

    #[test]
    fn keeps_a_launcher_it_cant_use_with_why_and_reads_the_rest_of_the_file() {
        let tool = "tool = \"claude-code\"";
        let words = "its command is a list of 1 to 32 words, such as [\"wrapper\", \"run\"]";
        let word = "each word of its command is 1 to 1024 bytes";
        let shown = "a word of its command holds a character that doesn't show: U+";
        let program = "its command starts with a program's name, or its whole path from /";
        let tools = "its tool is one of \"claude-code\", \"codex\", \"opencode\"";
        let long = format!("{tool}\ncommand = [\"{}\"]", "x".repeat(1025));
        let many = format!("{tool}\ncommand = [{}]", "\"x\",".repeat(33));
        let cases: [(&str, &str); 16] = [
            (COMMAND, tools),
            (&format!("tool = \"vim\"\n{COMMAND}"), tools),
            (&format!("tool = 3\n{COMMAND}"), tools),
            (tool, words),
            (&format!("{tool}\ncommand = \"wrapper claude\""), words),
            (&format!("{tool}\ncommand = []"), words),
            (&format!("{tool}\ncommand = [\"wrapper\", 1]"), words),
            (&many, words),
            (&format!("{tool}\ncommand = [\"wrapper\", \"\"]"), word),
            (
                &format!("{tool}\ncommand = [\"wrapper\", \"a\\nb\"]"),
                &format!("{shown}000A"),
            ),
            (
                &format!("{tool}\ncommand = [\"wrapper\", \"a\\u200Bb\"]"),
                &format!("{shown}200B"),
            ),
            (&long, word),
            (&format!("{tool}\ncommand = [\"bin/wrapper\"]"), program),
            (&format!("{tool}\ncommand = [\"~/wrapper\"]"), program),
            (&format!("{tool}\ncommand = [\"-wrapper\"]"), program),
            (
                &format!("{tool}\n{COMMAND}\nshell = 99999999999999999999"),
                "it takes tool, command, models, model and effort alone",
            ),
        ];
        for (body, why) in cases {
            assert_eq!(
                read(&one(body)),
                Ok(with(&[("mine", Err(why))], None)),
                "{body}"
            );
        }
    }

    #[test]
    fn reads_what_finds_an_opencode_elsewhere_and_the_model_of_its_new_sessions() {
        let elsewhere = |model: Option<&str>, effort: Option<&str>| NamedLauncher {
            tool: HarnessId::Opencode,
            command: vec!["devbox".to_owned(), "where".to_owned()],
            remote: true,
            model: model.and_then(ModelName::parse),
            effort: effort.and_then(Effort::parse),
            ..wrapped(&[])
        };
        let body = "tool = \"opencode\"\nlook = [\"devbox\", \"where\"]\nremote = true";
        assert_eq!(
            read(&one(body)),
            Ok(with(&[("mine", Ok(elsewhere(None, None)))], None))
        );
        let connects = NamedLauncher {
            connect: Some(vec!["devbox".to_owned(), "up".to_owned()]),
            ..elsewhere(None, None)
        };
        assert_eq!(
            read(&one(&format!("{body}\nconnect = [\"devbox\", \"up\"]"))),
            Ok(with(&[("mine", Ok(connects))], None))
        );
        assert_eq!(
            read(&one(&format!("{body}\nmodel = \"maker/big\""))),
            Ok(with(
                &[("mine", Ok(elsewhere(Some("maker/big"), None)))],
                None
            ))
        );
        let at = format!("{body}\nmodel = \"maker/big\"\neffort = \"high\"");
        assert_eq!(
            read(&one(&at)),
            Ok(with(
                &[("mine", Ok(elsewhere(Some("maker/big"), Some("high"))))],
                None
            ))
        );
    }

    #[test]
    fn keeps_an_opencode_it_cant_use_with_why() {
        let look = "look = [\"devbox\"]";
        let keys = "for opencode it takes tool, look, connect, remote, model and effort alone";
        let alone = "its effort is a model's: name its model too";
        let remote = "for opencode it needs remote = true: its server is another computer's";
        let model = "its model is named with its provider, such as \"provider/model\"";
        let words = "its look is a list of 1 to 32 words, such as [\"wrapper\", \"run\"]";
        for (body, why) in [
            (format!("{COMMAND}\nremote = true"), keys),
            (format!("{look}\nremote = true\nmodels = [\"a/b\"]"), keys),
            (look.to_owned(), remote),
            (format!("{look}\nremote = false"), remote),
            (format!("{look}\nremote = \"true\""), remote),
            ("remote = true".to_owned(), words),
            ("look = \"devbox\"\nremote = true".to_owned(), words),
            (
                format!("{look}\nconnect = []\nremote = true"),
                "its connect is a list of 1 to 32 words, such as [\"wrapper\", \"run\"]",
            ),
            (
                "server = [\"devbox\"]\nremote = true".to_owned(),
                "it takes look and connect in place of server: look says where the server is and \
                 starts nothing, and connect opens the way there, once you say so",
            ),
            (
                "look = [\"~/devbox\"]\nremote = true".to_owned(),
                "its look starts with a program's name, or its whole path from /",
            ),
            (format!("{look}\nremote = true\nmodel = \"big\""), model),
            (format!("{look}\nremote = true\nmodel = \"/big\""), model),
            (format!("{look}\nremote = true\nmodel = [\"a/b\"]"), model),
            (format!("{look}\nremote = true\neffort = \"high\""), alone),
        ] {
            assert_eq!(
                read(&one(&format!("tool = \"opencode\"\n{body}"))),
                Ok(with(&[("mine", Err(why))], None)),
                "{body}"
            );
        }
        // What an opencode elsewhere is found by is nothing to another tool.
        assert_eq!(
            read(&one(&format!("tool = \"codex\"\n{COMMAND}\nremote = true"))),
            Ok(with(
                &[(
                    "mine",
                    Err("it takes tool, command, models, model and effort alone")
                )],
                None
            ))
        );
    }

    #[test]
    fn reads_the_model_and_effort_a_launcher_s_new_sessions_start_on() {
        let starts_on = |more: &str| {
            let file = read(&one(&format!("tool = \"codex\"\n{COMMAND}\n{more}"))).unwrap();
            let read = file.launchers.named.into_values().next().unwrap();
            read.map(|read| (read.model, read.effort))
        };
        let (big, high) = (ModelName::parse("maker-big-5[1m]"), Effort::parse("high"));
        assert_eq!(
            [
                starts_on("model = \"maker-big-5[1m]\"\neffort = \"high\""),
                starts_on("effort = \"high\""),
                starts_on("models = [\"small\"]"),
            ],
            [Ok((big, high.clone())), Ok((None, high)), Ok((None, None))]
        );
        let word = format!("its effort: {EFFORT_RULE}");
        for (more, why) in [
            ("model = \"a b\"", format!("its model: {MODEL_NAME_RULE}")),
            ("model = [\"big\"]", format!("its model: {MODEL_NAME_RULE}")),
            ("effort = \"--high\"", word.clone()),
            ("effort = 3", word),
        ] {
            assert_eq!(starts_on(more), Err(why), "{more}");
        }
    }

    #[test]
    fn refuses_a_launcher_s_models_that_a_launch_couldnt_name() {
        let body = |models: &str| format!("tool = \"claude-code\"\n{COMMAND}\nmodels = {models}");
        let rule = format!("its models: {MODEL_NAME_RULE}");
        let list = "its models are a list of at most 32 names";
        for (models, why) in [
            ("[\"--settings\"]", rule.as_str()),
            ("[\"a b\"]", rule.as_str()),
            ("\"big\"", list),
            (&format!("[{}]", "\"m\",".repeat(33)), list),
        ] {
            assert_eq!(
                read(&one(&body(models))),
                Ok(with(&[("mine", Err(why))], None)),
                "{models}"
            );
        }
    }

    #[test]
    fn a_launcher_can_t_take_a_tool_s_own_name() {
        assert_eq!(
            read(&format!(
                "daemon.port = 7901\n[launchers.codex]\ntool = \"claude-code\"\n{COMMAND}"
            )),
            Ok(with(
                &[("codex", Err("it has a tool's own name: give it another"))],
                None
            ))
        );
    }

    #[test]
    fn counts_the_names_it_can_t_use_and_reads_the_others() {
        let entry = |name: &str| format!("[launchers.{name}]\ntool = \"claude-code\"\n{COMMAND}\n");
        let long = "x".repeat(33);
        let toml = ["mine", "Upper", "-dash", "\"a b\"", &long]
            .map(entry)
            .concat();
        assert_eq!(
            read(&format!("daemon.port = 7901\n{toml}")),
            Ok(with(
                &[("mine", Ok(wrapped(&[])))],
                Some(
                    "4 of its names can't be used: a launcher's name is 1 to 32 of a-z, 0-9 and \
                     -, and starts with a letter or digit"
                )
            ))
        );
    }

    #[test]
    fn reads_the_first_sixteen_launchers_and_says_there_are_more() {
        let toml = (0..17)
            .map(|n| format!("[launchers.l{n:02}]\ntool = \"claude-code\"\n{COMMAND}\n"))
            .collect::<Vec<_>>()
            .concat();
        let read = read(&toml).map(|file| {
            let last = file.launchers.named.keys().next_back().cloned();
            (file.launchers.named.len(), last, file.launchers.problem)
        });
        assert_eq!(
            read,
            Ok((
                16,
                LauncherName::parse("l15"),
                Some("it names 17 launchers, and only the first 16 by name are read".to_owned())
            ))
        );
    }

    #[test]
    fn launchers_that_is_no_table_is_said_and_stops_nothing() {
        assert_eq!(
            read("daemon.port = 7901\nlaunchers = 99999999999999999999"),
            Ok(with(
                &[],
                Some("launchers is a table: write [launchers.<name>]")
            ))
        );
    }
}
