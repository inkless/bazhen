//! `[launchers.<name>]`: a harness started through the user's own command. An entry that can't be
//! used never stops the daemon: it is kept with why, for whoever would start an agent through it.

use std::collections::BTreeMap;

use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::names::{MODEL_NAME_RULE, ModelName};
use toml::de::DeValue;

use crate::programs::{hidden, holds_hidden};

/// The most characters a launcher's name has.
const NAME_MAX: usize = 32;
/// The most launchers the file may name.
const LAUNCHERS_MAX: usize = 16;
/// The most words a launcher's command has, and the most bytes one word has.
const WORDS_MAX: usize = 32;
const WORD_MAX: usize = 1024;
/// The most models a launcher offers.
const MODELS_MAX: usize = 32;

const KEYS: [&str; 3] = ["tool", "command", "models"];

/// What `[launchers]` says: each entry, or why it can't be used, by name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NamedLaunchers {
    pub named: BTreeMap<String, Result<NamedLauncher, String>>,
    /// What is wrong with the table itself, such as names that can't be used.
    pub problem: Option<String>,
}

/// A harness, and the command run in place of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedLauncher {
    pub tool: HarnessId,
    /// The program, by its name or absolute path, then its arguments. No shell reads them.
    pub command: Vec<String>,
    /// The models offered for it, in the file's order.
    pub models: Vec<ModelName>,
}

/// Whether `name` can name a launcher: 1 to [`NAME_MAX`] of `a-z`, `0-9` and `-`, starting with a
/// letter or digit, so a command line never reads it as an option.
fn is_name(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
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
        .filter(|(name, _)| is_name(name.get_ref()))
        .map(|(name, entry)| {
            let name = name.get_ref().to_string();
            let read = launcher(&name, entry.get_ref());
            (name, read)
        })
        .collect();
    let misnamed = entries.len() - named.len();
    let mut problems = Vec::new();
    if misnamed > 0 {
        problems.push(format!(
            "{misnamed} of its names can't be used: a name is 1 to {NAME_MAX} of a-z, 0-9 and -, \
             and doesn't start with -"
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
    if entry
        .keys()
        .any(|key| !KEYS.contains(&key.get_ref().as_ref()))
    {
        return Err("it takes tool, command and models alone".to_owned());
    }
    let get = |key: &str| entry.get(key).map(toml::Spanned::get_ref);
    let tool = match get("tool") {
        Some(DeValue::String(tool)) => HarnessId::parse(tool),
        _ => None,
    }
    .ok_or_else(|| {
        let tools: Vec<_> = HarnessId::ALL
            .iter()
            .map(|h| format!("\"{}\"", h.as_str()))
            .collect();
        format!("its tool is one of {}", tools.join(", "))
    })?;
    Ok(NamedLauncher {
        tool,
        command: command(get("command"))?,
        models: get("models").map_or_else(|| Ok(Vec::new()), models)?,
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

fn command(value: Option<&DeValue<'_>>) -> Result<Vec<String>, String> {
    let words = value
        .and_then(texts)
        .filter(|words| (1..=WORDS_MAX).contains(&words.len()))
        .ok_or_else(|| {
            format!(
                "its command is a list of 1 to {WORDS_MAX} words, such as [\"wrapper\", \"claude\"]"
            )
        })?;
    if words
        .iter()
        .any(|word| word.is_empty() || word.len() > WORD_MAX)
    {
        return Err(format!("each word of its command is 1 to {WORD_MAX} bytes"));
    }
    if let Some(c) = words
        .iter()
        .flat_map(|word| word.chars())
        .find(|c| hidden(*c))
    {
        return Err(format!("a word of its command {}", holds_hidden(c)));
    }
    let program = words.first().copied().unwrap_or_default();
    if program.starts_with(['-', '~']) || (program.contains('/') && !program.starts_with('/')) {
        return Err(
            "its command starts with a program's name, or its whole path from /".to_owned(),
        );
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
                    .map(|(name, entry)| ((*name).to_owned(), entry.clone().map_err(str::to_owned)))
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
            models: models
                .iter()
                .map(|m| ModelName::parse(m).unwrap())
                .collect(),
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
        let words = "its command is a list of 1 to 32 words, such as [\"wrapper\", \"claude\"]";
        let word = "each word of its command is 1 to 1024 bytes";
        let shown = "a word of its command holds a character that doesn't show: U+";
        let program = "its command starts with a program's name, or its whole path from /";
        let tools = "its tool is one of \"claude-code\", \"codex\"";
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
                "it takes tool, command and models alone",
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
                    "4 of its names can't be used: a name is 1 to 32 of a-z, 0-9 and -, and \
                     doesn't start with -"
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
                Some("l15".to_owned()),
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
