//! One role file's text, as the definition of the role its file name keys, or why it isn't one,
//! in the words the TypeScript daemon used: its front matter is held to the same strict schema,
//! each problem named as zod names the first it finds.

use bazhen_protocol::names::Role;
pub use bazhen_protocol::roles::RoleSource;
use bazhen_protocol::roles::{AgentColor, AgentIcon, RoleDefinition};
pub use bazhen_protocol::text::trim;

use crate::yaml::{self, Refused, Value};

/// The longest prompt a role may have, in UTF-16 units as JavaScript counts a string. An agent
/// given a role it wasn't launched in is sent the role's prompt as a message of its own, so it
/// must fit in one, with room for its heading.
pub const PROMPT_MAX: usize = 10_000;

/// No role file is this long; one that is was not written as one.
pub const FILE_MAX: usize = 64 * 1024;

const TITLE_MAX: usize = 80;
const DESCRIPTION_MAX: usize = 500;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// What starts a problem a YAML syntax error raises; the parser's words follow it.
pub const SYNTAX: &str = "its front matter isn't YAML: ";

/// Why a file isn't a role, twice: in the TypeScript daemon's words, which can quote the file (an
/// unknown key's name), and as served to whoever asks, agents too, which names a line and a fixed
/// kind of problem and never quotes the file.
#[derive(Clone, PartialEq, Eq)]
pub struct Problem {
    pub words: String,
    pub served: String,
}

/// The served form, and the words by their length alone, since they can quote the file.
impl std::fmt::Debug for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Problem")
            .field("words", &self.words.len())
            .field("served", &self.served)
            .finish()
    }
}

impl Problem {
    /// A problem whose words quote nothing from the file, served as they are.
    fn fixed(words: impl Into<String>) -> Self {
        let words = words.into();
        Self {
            served: words.clone(),
            words,
        }
    }
}

/// A role file read: the role it defines, and each line of it the role goes without, in words that
/// name the line and never quote the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleFile {
    pub role: RoleDefinition,
    pub notices: Vec<String>,
}

/// The role a file named `<key>.md` holding `bytes` defines, or the problem with it. Bytes that
/// aren't UTF-8 read as U+FFFD, as Node decodes them.
///
/// # Errors
///
/// The problem with the key, the front matter or the prompt.
pub fn parse_role(key: &str, bytes: &[u8], source: RoleSource) -> Result<RoleFile, Problem> {
    let Some(role) = Role::parse(key) else {
        return Err(Problem::fixed(
            "a role file is named <role>.md, the role lowercase letters, digits or -",
        ));
    };
    let text = String::from_utf8_lossy(bytes);
    let Some((front, body)) = split(&text) else {
        return Err(Problem::fixed(
            "it must start with front matter between --- lines",
        ));
    };
    // The front matter starts on the file's second line, after `---`.
    let read = yaml::read(front).map_err(|(refused, line)| match refused {
        Refused::Syntax(words) => Problem {
            words: format!("{SYNTAX}{words}"),
            served: format!("line {}: its front matter isn't YAML", line + 1),
        },
        Refused::Unsupported(what) => Problem {
            words: format!("its front matter has {what}, which a role file can't"),
            served: format!(
                "line {}: its front matter has {what}, which a role file can't",
                line + 1
            ),
        },
    })?;
    let (value, key_lines) = (read.value, read.key_lines);
    // Front matter that holds nothing, or null, is read as `?? {}` reads it: as no settings.
    let value = match value {
        None | Some(Value::Null) => Value::Object(Vec::new()),
        Some(value) => value,
    };
    let mut settings = front_matter(value).map_err(|issue| issue.problem(&key_lines))?;
    let notices = std::mem::take(&mut settings.unused)
        .into_iter()
        .map(|unused| unused.notice(&key_lines))
        .collect();
    let prompt = trim(body);
    if prompt.is_empty() {
        return Err(Problem::fixed("it has no prompt after its front matter"));
    }
    let length = prompt.encode_utf16().count();
    if length > PROMPT_MAX {
        return Err(Problem::fixed(format!(
            "its prompt is {length} characters, over the {PROMPT_MAX} a role's may be"
        )));
    }
    let role = RoleDefinition {
        key: role,
        title: settings.title,
        description: settings.description,
        grants: settings.grants,
        single_per_task: settings.single_per_task,
        max_active_tasks: settings.max_active_tasks,
        needs: settings.needs,
        priority: settings.priority,
        icon: settings.icon.map(|icon| icon.name().to_owned()),
        color: settings.color.map(|color| color.name().to_owned()),
        prompt: prompt.to_owned(),
        source,
    };
    Ok(RoleFile { role, notices })
}

/// The front matter and the body of a file that opens with a `---` block, as
/// `/^---\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/` splits it: the first closing `---` line ends
/// the block.
fn split(text: &str) -> Option<(&str, &str)> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    rest.match_indices('\n').find_map(|(at, _)| {
        let front = rest.get(..at)?;
        let after = rest.get(at + 1..)?.strip_prefix("---")?;
        let after = after.trim_start_matches([' ', '\t']);
        let body = if after.is_empty() {
            after
        } else {
            after
                .strip_prefix("\r\n")
                .or_else(|| after.strip_prefix('\n'))?
        };
        Some((front.strip_suffix('\r').unwrap_or(front), body))
    })
}

/// The first problem zod finds, and where. A key the schema doesn't know is named in its message,
/// which so quotes the file; `unknown` is the first such key.
struct Issue {
    path: String,
    message: String,
    unknown: Option<String>,
}

impl Issue {
    fn at(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
            unknown: None,
        }
    }

    /// The problem it is, served on the line of the key it is about, if the file has that key:
    /// `key_lines` counts the front matter's lines from 1.
    fn problem(self, key_lines: &[(String, usize)]) -> Problem {
        let words = if self.path.is_empty() {
            format!("front matter {}", self.message)
        } else {
            format!("front matter {}: {}", self.path, self.message)
        };
        let key = self
            .unknown
            .as_deref()
            .or_else(|| self.path.split('.').next().filter(|key| !key.is_empty()));
        let line = key.map_or_else(String::new, |key| line_of(key, key_lines));
        let served = if self.unknown.is_some() {
            let taken = KEYS.split_last().map_or_else(String::new, |(last, most)| {
                format!("{} and {last}", most.join(", "))
            });
            format!("{line}its front matter has a key a role file doesn't take; it takes {taken}")
        } else {
            format!("{line}{words}")
        };
        Problem { words, served }
    }

    fn expected(path: impl Into<String>, expected: &str, got: Option<&Value>) -> Self {
        Self::at(
            path,
            format!(
                "Invalid input: expected {expected}, received {}",
                received(got)
            ),
        )
    }
}

/// `line N: ` for the line of the file `key` is on, or nothing for a key it doesn't have.
fn line_of(key: &str, key_lines: &[(String, usize)]) -> String {
    key_lines
        .iter()
        .find(|(k, _)| k == key)
        .map_or_else(String::new, |(_, line)| format!("line {}: ", line + 1))
}

/// A setting of how a role is listed that the role goes without, as its value isn't one it takes.
struct Unused {
    key: &'static str,
    takes: String,
}

impl Unused {
    fn notice(&self, key_lines: &[(String, usize)]) -> String {
        let Self { key, takes } = self;
        let line = line_of(key, key_lines);
        format!("{line}{key} must be {takes}; the role is used without it")
    }
}

/// What zod calls the type of a value it was handed; None is a key the file left out.
fn received(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(n)) if n.is_nan() => "NaN",
        Some(Value::Number(n)) if *n == f64::INFINITY => "Infinity",
        Some(Value::Number(n)) if *n == f64::NEG_INFINITY => "-Infinity",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

struct Settings {
    title: String,
    description: String,
    grants: Vec<Role>,
    single_per_task: bool,
    max_active_tasks: Option<u64>,
    needs: Vec<String>,
    priority: i64,
    icon: Option<AgentIcon>,
    color: Option<AgentColor>,
    unused: Vec<Unused>,
}

/// The need of a role whose agents must be in a project.
pub const PROJECT: &str = "project";

/// What a role can need.
const NEEDS: [&str; 1] = [PROJECT];

const PRIORITY: &str = "priority";
const ICON: &str = "icon";
const COLOR: &str = "color";

const KEYS: [&str; 9] = [
    "title",
    "description",
    "grants",
    "singlePerTask",
    "maxActiveTasks",
    "needs",
    PRIORITY,
    ICON,
    COLOR,
];

/// The front matter's settings, or the first issue zod's strict schema finds: each key's in the
/// order the schema names them, then any key it doesn't know.
fn front_matter(value: Value) -> Result<Settings, Issue> {
    let Value::Object(entries) = value else {
        return Err(Issue::expected("", "object", Some(&value)));
    };
    let get = |key: &str| entries.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let title = text(get("title"), "title", 1, TITLE_MAX)?;
    let description = match get("description") {
        None => String::new(),
        got => text(got, "description", 0, DESCRIPTION_MAX)?,
    };
    let grants = match get("grants") {
        None => Vec::new(),
        Some(Value::Array(items)) => grants(items)?,
        got => return Err(Issue::expected("grants", "array", got)),
    };
    let single_per_task = match get("singlePerTask") {
        None => false,
        Some(Value::Bool(b)) => *b,
        got => return Err(Issue::expected("singlePerTask", "boolean", got)),
    };
    let max_active_tasks = match get("maxActiveTasks") {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => Some(positive_int(*n)?),
        got => return Err(Issue::expected("maxActiveTasks", "number", got)),
    };
    let needs = match get("needs") {
        None => Vec::new(),
        Some(Value::Array(items)) => needs(items)?,
        got => return Err(Issue::expected("needs", "array", got)),
    };
    let unknown: Vec<&str> = entries
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| !KEYS.contains(k))
        .collect();
    let quoted: Vec<String> = unknown.iter().map(|k| format!("\"{k}\"")).collect();
    let message = match quoted.as_slice() {
        [] => None,
        [one] => Some(format!("Unrecognized key: {one}")),
        many => Some(format!("Unrecognized keys: {}", many.join(", "))),
    };
    if let (Some(message), Some(first)) = (message, unknown.first()) {
        return Err(Issue {
            unknown: Some((*first).to_owned()),
            ..Issue::at("", message)
        });
    }
    let mut unused = Vec::new();
    let mut without = |why| unused.push(why);
    let priority = listed(get(PRIORITY), whole, PRIORITY, "a whole number".to_owned())
        .unwrap_or_else(|why| {
            without(why);
            None
        });
    let icon = listed(
        get(ICON),
        |value| named(value, &AgentIcon::ALL, AgentIcon::name),
        ICON,
        one_of(&AgentIcon::ALL, AgentIcon::name),
    )
    .unwrap_or_else(|why| {
        without(why);
        None
    });
    let color = listed(
        get(COLOR),
        |value| named(value, &AgentColor::ALL, AgentColor::name),
        COLOR,
        one_of(&AgentColor::ALL, AgentColor::name),
    )
    .unwrap_or_else(|why| {
        without(why);
        None
    });
    Ok(Settings {
        title,
        description,
        grants,
        single_per_task,
        max_active_tasks,
        needs,
        priority: priority.unwrap_or_default(),
        icon,
        color,
        unused,
    })
}

/// A setting of how the role is listed: None where the file leaves it out or null.
///
/// # Errors
///
/// The setting `convert` makes nothing of, which is no reason to skip a role.
fn listed<T>(
    value: Option<&Value>,
    convert: impl Fn(&Value) -> Option<T>,
    key: &'static str,
    takes: String,
) -> Result<Option<T>, Unused> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => convert(value).map(Some).ok_or(Unused { key, takes }),
    }
}

/// The one of `all` that `value` names.
fn named<T: Copy>(value: &Value, all: &[T], name: impl Fn(T) -> &'static str) -> Option<T> {
    let Value::String(given) = value else {
        return None;
    };
    all.iter().copied().find(|one| name(*one) == given.as_str())
}

fn one_of<T: Copy>(all: &[T], name: impl Fn(T) -> &'static str) -> String {
    let names: Vec<&str> = all.iter().map(|one| name(*one)).collect();
    format!("one of {}", names.join(", "))
}

/// A whole number within JavaScript's safe integers.
fn whole(value: &Value) -> Option<i64> {
    let Value::Number(n) = value else { return None };
    // Whole and safe, so Rust writes it in digits alone, as i64 reads them.
    (n.fract() == 0.0 && n.abs() <= MAX_SAFE_INTEGER)
        .then(|| n.to_string().parse().ok())
        .flatten()
}

/// A string, trimmed, of `min` to `max` code points, as zod measures one.
fn text(value: Option<&Value>, path: &str, min: usize, max: usize) -> Result<String, Issue> {
    let Some(Value::String(s)) = value else {
        return Err(Issue::expected(path, "string", value));
    };
    let trimmed = trim(s);
    let length = trimmed.chars().count();
    if length < min {
        return Err(Issue::at(
            path,
            format!("Too small: expected string to have >={min} characters"),
        ));
    }
    if length > max {
        return Err(Issue::at(
            path,
            format!("Too big: expected string to have <={max} characters"),
        ));
    }
    Ok(trimmed.to_owned())
}

fn grants(items: &[Value]) -> Result<Vec<Role>, Issue> {
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let path = format!("grants.{i}");
            let Value::String(s) = item else {
                return Err(Issue::expected(path, "string", Some(item)));
            };
            Role::parse(s).ok_or_else(|| {
                Issue::at(
                    path,
                    "a role is 1 to 32 lowercase letters, digits or -, starting with a letter",
                )
            })
        })
        .collect()
}

/// The needs a list names, each once.
fn needs(items: &[Value]) -> Result<Vec<String>, Issue> {
    let mut named: Vec<String> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let path = format!("needs.{i}");
        let Value::String(s) = item else {
            return Err(Issue::expected(path, "string", Some(item)));
        };
        if !NEEDS.contains(&s.as_str()) {
            let known = NEEDS.join(", ");
            return Err(Issue::at(path, format!("a role can need only {known}")));
        }
        if !named.contains(s) {
            named.push(s.clone());
        }
    }
    Ok(named)
}

/// `z.int().positive()`: a finite whole number within JavaScript's safe integers, above zero.
fn positive_int(n: f64) -> Result<u64, Issue> {
    const PATH: &str = "maxActiveTasks";
    if !n.is_finite() {
        return Err(Issue::expected(PATH, "number", Some(&Value::Number(n))));
    }
    if n.fract() != 0.0 {
        return Err(Issue::at(
            PATH,
            "Invalid input: expected int, received number",
        ));
    }
    if n > MAX_SAFE_INTEGER {
        return Err(Issue::at(
            PATH,
            "Too big: expected int to be <=9007199254740991",
        ));
    }
    if n < -MAX_SAFE_INTEGER {
        return Err(Issue::at(
            PATH,
            "Too small: expected int to be >=-9007199254740991",
        ));
    }
    if n <= 0.0 {
        return Err(Issue::at(PATH, "Too small: expected number to be >0"));
    }
    // Whole and safe, so Rust writes it in digits alone, as u64 reads them.
    n.to_string()
        .parse()
        .map_err(|_| Issue::at(PATH, "Invalid input: expected int, received number"))
}
