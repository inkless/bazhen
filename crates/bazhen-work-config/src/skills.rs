//! The person's skills: each a folder of the config folder's `skills/` with a `SKILL.md` in it, as
//! Claude Code, Codex and opencode read one. They are read at each asking, and only read: what hands
//! them to a harness is elsewhere. One that a harness couldn't use is left out for all of them and
//! named, and stops nothing; agents are shown that too, so it names the line and never quotes the
//! file.

use std::path::{Path, PathBuf};

use bazhen_client::{Unread, errno_name, read_regular};
use bazhen_protocol::presets::PresetProblem;
use bazhen_protocol::text::trim;

use crate::preset_file::{FILE_MAX, split};
use crate::yaml::{self, Refused, Value};

/// The folder of the config folder they are in.
pub const SKILLS: &str = "skills";
const FILE: &str = "SKILL.md";

/// What `bazhen skills` takes for a word of its own, so that it could print no skill of that name.
const COMMANDS: [&str; 2] = ["example", "list"];

/// The longest a skill's name and its description may be, in characters: the format's own limits,
/// past which a harness leaves the skill out and says nothing.
const NAME_MAX: usize = 64;
pub const DESCRIPTION_MAX: usize = 1024;

/// A skill every harness can use.
#[derive(Clone, PartialEq, Eq)]
pub struct Skill {
    /// Its folder's name, which its `SKILL.md` gives too.
    pub name: String,
    pub description: String,
    /// Where it is, with whatever files stand beside its `SKILL.md`.
    pub folder: PathBuf,
    /// Its `SKILL.md`, as written.
    pub text: String,
}

/// Its text is what agents are told: it shows only how long it is.
impl std::fmt::Debug for Skill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Skill")
            .field("name", &self.name)
            .field("description", &self.description.len())
            .field("folder", &self.folder)
            .field("text", &self.text.len())
            .finish()
    }
}

/// The skills there are, by name, and what is in their folder that isn't one, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Skills {
    pub skills: Vec<Skill>,
    /// Whether their folder couldn't be listed, so that there may be others.
    pub unlisted: bool,
    pub problems: Vec<PresetProblem>,
}

/// The skills of the config folder `config` as they are now.
#[must_use]
pub fn skills(config: &Path) -> Skills {
    let dir = config.join(SKILLS);
    let mut found = Skills::default();
    let mut wrong = |file: String, problem: String| {
        found.problems.push(PresetProblem { file, problem });
    };
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return found,
        Err(err) => {
            wrong(
                SKILLS.to_owned(),
                format!("can't list it: {}", errno_name(&err)),
            );
            found.unlisted = true;
            return found;
        }
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    for name in names {
        let folder = dir.join(&name);
        // Through a link, as a person may keep a skill elsewhere.
        if !folder.is_dir() {
            wrong(
                format!("{SKILLS}/{name}"),
                format!("it isn't a folder: a skill is a folder with a {FILE} in it"),
            );
            continue;
        }
        match skill(&name, folder) {
            Ok(skill) => found.skills.push(skill),
            Err(problem) => wrong(format!("{SKILLS}/{name}/{FILE}"), problem),
        }
    }
    found
}

/// The skill in `folder`, which is called `name`, or why it isn't one.
fn skill(name: &str, folder: PathBuf) -> Result<Skill, String> {
    if !is_name(name) {
        return Err(format!(
            "its folder's name is the skill's: at most {NAME_MAX} lowercase letters, digits and \
             single - between them"
        ));
    }
    if COMMANDS.contains(&name) {
        let words = COMMANDS.join(" or ");
        return Err(format!(
            "no skill can be called {words}, which are words of bazhen skills"
        ));
    }
    let bytes =
        read_regular(&folder.join(FILE), FILE_MAX as u64).map_err(|unread| match unread {
            Unread::NotAFile => "it isn't a regular file".to_owned(),
            Unread::TooLarge { max } => format!(
                "it is over {max} bytes: keep it short, and the rest in files beside it that it names"
            ),
            Unread::Io(err) if err.kind() == std::io::ErrorKind::NotFound => {
                "the folder has no such file".to_owned()
            }
            Unread::Io(err) => format!("can't read it: {}", errno_name(&err)),
        })?;
    let text = String::from_utf8(bytes).map_err(|_| "it isn't UTF-8 text".to_owned())?;
    let description = described(name, &text)?;
    Ok(Skill {
        name: name.to_owned(),
        description,
        folder,
        text,
    })
}

fn is_name(name: &str) -> bool {
    let word = |word: &str| {
        !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    name.len() <= NAME_MAX && name.split('-').all(word)
}

/// What the `SKILL.md` that reads `text` says the skill `name` is for, or why no harness could use it.
/// Keys beside the two are the harness's own, and stay with it.
///
/// # Errors
///
/// What is wrong, and on which line where one can be named; never what the file says.
pub fn described(name: &str, text: &str) -> Result<String, String> {
    let (front, body) = split(text).ok_or(
        "it must start with front matter between --- lines, with its name and description",
    )?;
    let read = yaml::read(front).map_err(|(refused, line)| {
        let what = match refused {
            Refused::Syntax(_) => "isn't YAML; put a text with a colon in it in quotes".to_owned(),
            Refused::Unsupported(what) => format!("has {what}, which a skill's can't"),
        };
        // It starts on the file's second line.
        format!("line {}: its front matter {what}", line + 1)
    })?;
    let entries = match read.value {
        Some(Value::Object(entries)) => entries,
        _ => Vec::new(),
    };
    let text_of = |key: &str| {
        let line = read.key_lines.iter().find(|(k, _)| k == key);
        let line = line.map_or_else(String::new, |(_, line)| format!("line {}: ", line + 1));
        match entries.iter().find(|(k, _)| k == key) {
            Some((_, Value::String(value))) if !trim(value).is_empty() => {
                Ok((trim(value).to_owned(), line))
            }
            Some(_) => Err(format!("{line}its {key} must be text")),
            None => Err(format!("its front matter has no {key}")),
        }
    };
    let (named, line) = text_of("name")?;
    if named != name {
        return Err(format!("{line}its name must be its folder's, {name}"));
    }
    let (description, line) = text_of("description")?;
    if description.chars().count() > DESCRIPTION_MAX {
        return Err(format!(
            "{line}its description is over {DESCRIPTION_MAX} characters"
        ));
    }
    if trim(body).is_empty() {
        return Err("it has no text after its front matter".to_owned());
    }
    Ok(description)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config folder of the test's own, removed when it ends.
    struct Config(PathBuf);

    impl Config {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("bz-skills-{name}-{}", std::process::id()));
            std::fs::create_dir_all(dir.join(SKILLS)).unwrap();
            Self(dir)
        }

        fn writes(&self, name: &str, text: &str) -> PathBuf {
            let folder = self.0.join(SKILLS).join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(FILE), text).unwrap();
            folder
        }

        /// The problem said of each file, by its name.
        fn problems(&self) -> Vec<(String, String)> {
            let problems = skills(&self.0).problems.into_iter();
            problems.map(|p| (p.file, p.problem)).collect()
        }
    }

    impl Drop for Config {
        fn drop(&mut self) {
            // A folder left in the temp dir costs nothing a test would see.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const NOTE: &str = "---\nname: release-note\ndescription: >\n  Writes a release\n  note.\n\
                        allowed-tools: Read\n---\n\nAsk what changed.\n";

    #[test]
    fn lists_each_skill_by_name_as_it_is_written_and_through_a_link() {
        let config = Config::new("lists");
        assert_eq!(skills(&config.0.join("nowhere")), Skills::default());
        assert_eq!(skills(&config.0), Skills::default());
        let folder = config.writes("release-note", NOTE);
        let elsewhere = config.0.join("mine");
        std::fs::create_dir(&elsewhere).unwrap();
        let ask = "---\nname: ask\ndescription: Asks.\n---\nAsk.";
        std::fs::write(elsewhere.join(FILE), ask).unwrap();
        let link = config.0.join(SKILLS).join("ask");
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        std::fs::create_dir(config.0.join(SKILLS).join(".git")).unwrap();
        let skill = |name: &str, description: &str, folder: PathBuf, text: &str| Skill {
            name: name.to_owned(),
            description: description.to_owned(),
            folder,
            text: text.to_owned(),
        };
        assert_eq!(
            skills(&config.0),
            Skills {
                skills: vec![
                    skill("ask", "Asks.", link, ask),
                    skill("release-note", "Writes a release note.", folder, NOTE),
                ],
                ..Skills::default()
            }
        );
    }

    #[test]
    fn names_what_is_wrong_with_a_file_by_its_line_and_never_quotes_it() {
        let config = Config::new("wrong");
        let long = "x".repeat(DESCRIPTION_MAX + 1);
        let cases = [
            (
                "a",
                "Ask.",
                "it must start with front matter between --- lines, with its name and description",
            ),
            (
                "b",
                "---\nname: b\ndescription: my: secret\n---\nx",
                "line 3: its front matter isn't YAML; put a text with a colon in it in quotes",
            ),
            (
                "c",
                "---\nname: secret\ndescription: x\n---\nx",
                "line 2: its name must be its folder's, c",
            ),
            (
                "d",
                "---\nname: d\n---\nx",
                "its front matter has no description",
            ),
            (
                "e",
                "---\nname: e\ndescription: [secret]\n---\nx",
                "line 3: its description must be text",
            ),
            (
                "f",
                "---\nname: f\ndescription: x\n---\n \n",
                "it has no text after its front matter",
            ),
            (
                "g",
                &format!("---\nname: g\ndescription: {long}\n---\nx"),
                "line 3: its description is over 1024 characters",
            ),
            (
                "list",
                "---\nname: list\ndescription: x\n---\nx",
                "no skill can be called example or list, which are words of bazhen skills",
            ),
        ];
        for (name, text, _) in &cases {
            config.writes(name, text);
        }
        let expected: Vec<(String, String)> = cases
            .iter()
            .map(|(name, _, problem)| (format!("skills/{name}/SKILL.md"), (*problem).to_owned()))
            .collect();
        assert_eq!(config.problems(), expected);
        assert_eq!(skills(&config.0).skills, []);
    }

    #[test]
    fn a_broken_one_stops_no_other_and_what_isnt_a_skill_is_named() {
        let config = Config::new("beside");
        config.writes("release-note", NOTE);
        config.writes("Release_Note", NOTE);
        config.writes("huge", &"x".repeat(FILE_MAX + 1));
        std::fs::create_dir(config.0.join(SKILLS).join("empty")).unwrap();
        std::fs::write(config.0.join(SKILLS).join("note.md"), NOTE).unwrap();
        let usable: Vec<String> = skills(&config.0)
            .skills
            .into_iter()
            .map(|skill| skill.name)
            .collect();
        assert_eq!(usable, ["release-note"]);
        let named: Vec<String> = config
            .problems()
            .into_iter()
            .map(|(file, _)| file)
            .collect();
        assert_eq!(
            named,
            [
                "skills/Release_Note/SKILL.md",
                "skills/empty/SKILL.md",
                "skills/huge/SKILL.md",
                "skills/note.md",
            ]
        );
    }
}
