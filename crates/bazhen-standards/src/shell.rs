//! Kills by a command line in a file's strings: a string that is a shell command line sending a
//! signal, a kill program a process start is handed, or a program and its kill verb as strings in
//! a row. Read as `scripts/signal-paths.ts` reads TypeScript's strings.
//!
//! A command line is read best-effort, and fails closed. It is split into commands at the shell's
//! operators, and each command into words, with quoted and escaped parts joined to the text they
//! touch, so `k''ill` is `kill`. The text inside each quote and substitution, each word with a
//! quoted part and each here-string is read again as a command line, so `sh -c "kill -9 -1"`
//! counts. A word that names a kill program starts a kill wherever it sits after a launcher,
//! whatever options that launcher takes, or wherever an argument follows it. A `kill` passes only
//! when, past one signal spec and a `--`, and less its redirections with their targets, each
//! operand is the shell itself, its last job or a plain variable; a substitution is none of them.
//! Every other kill program, `systemctl kill`, `loginctl terminate-user` and the like, and
//! `fuser -k`, count, and so does a program word built by a substitution where the line names a
//! kill. A line naming a kill that leaves a substitution open counts. One that leaves a quote open,
//! as an apostrophe in prose does, counts if it is a kill read either with the quote running to the
//! end of the line or with it as a plain character. A string holding no whitespace is a program's
//! name rather than a command line: a process started with it is caught where it is passed.

use std::collections::HashMap;

use regex_automata::meta::Regex;

use crate::pattern;

/// How many open quotes a line is read both ways for, and how deep text inside text is read again,
/// before a line naming a kill counts as one unread.
const OPEN_QUOTE_READINGS: usize = 4;
const NESTED_READINGS: usize = 8;

/// A substitution's place in a word: an argument, and never a target the shell owns.
const SUBSTITUTION: &str = "$()";

const KILL_PROGRAMS: &[&str] = &["kill", "pkill", "killall", "killall5", "skill"];

// Named once, here, where no verb of theirs follows: a string naming one of them, then one of its
// kill verbs, is a kill by a command line, and this file's own strings are read like any other.
const FUSER: &str = "fuser";
const LOGINCTL: &str = "loginctl";
const SYSTEMCTL: &str = "systemctl";

/// Programs that run the program their arguments name, so `["env", "kill", ...]` is a kill.
const LAUNCHERS: &[&str] = &[
    "env", "sudo", "doas", "timeout", "setsid", "nohup", "nice", "ionice", "xargs", "stdbuf",
    "chrt", "taskset", "flock", "unshare", "chroot", "runuser", "su", "busybox", "toybox", "exec",
    "command", "builtin",
];

/// Shell keywords a command line may open with before the program it runs.
const KEYWORDS: &[&str] = &[
    "then", "do", "else", "elif", "if", "while", "until", "time", "coproc", "!", "{", "}",
];

/// The systemctl verbs that signal a unit's processes: `kill`, and a stop, which sends the unit's
/// `KillSignal` and then SIGKILL, alone or as a restart's first half.
const SYSTEMCTL_KILLS: &[&str] = &[
    "kill",
    "stop",
    "restart",
    "try-restart",
    "reload-or-restart",
    "try-reload-or-restart",
];

const LOGINCTL_KILLS: &[&str] = &[
    "terminate-user",
    "kill-user",
    "terminate-session",
    "kill-session",
];

/// What a line must hold, its quotes and escapes taken out, to send a signal at all: a word, not
/// part of a name like `skillFailures`.
const KILL_WORDS: &[&str] = &[
    "kill", "pkill", "killall", "killall5", "skill", SYSTEMCTL, LOGINCTL, FUSER,
];

/// What starts a program: Rust's `Command`, and Node's and host-guard's process starts.
const PROGRAM_START: &str =
    r"(?:Command\s*::\s*new|\b(?:spawn\w*|exec\w*|fork|runBounded|runIn\w*|output|run))";

/// What may stand between a process start and the string it is handed: a conversion of the
/// string, or a macro joining it to others, any number deep, and a borrow.
const WRAPPED: &str = r"(?:&?\s*(?:(?:\w+\s*::\s*)*(?:OsStr|OsString|Path|PathBuf|String|CString)\s*::\s*(?:new|from)|concat\s*!|format\s*!)\s*\(\s*)*&?\s*";

/// How far before a string a process start that is handed it, wrappers and all, is looked for.
const START_REACH: usize = 100;

/// The patterns read over the code text, around a string.
#[derive(Debug)]
pub struct Patterns {
    /// What runs a program named by the string that follows.
    starts_program: Regex,
    /// A call of anything named like a process start, a member's included.
    starts_a_program: Regex,
    /// What comes before the array a call is handed, its name holding "systemctl" in any case: a
    /// wrapper such as `run_systemctl(&["--no-block", "stop", unit])`, whose "systemctl" is in the
    /// wrapper, away from the verb.
    systemctl_call: Regex,
    /// The conversions and joining macros a string is wrapped in, up to it.
    wrapped: Regex,
}

impl Patterns {
    /// # Errors
    ///
    /// Why a pattern didn't build.
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            starts_program: pattern::regex(&format!(r"{PROGRAM_START}\s*\(\s*\[?\s*{WRAPPED}$"))?,
            starts_a_program: pattern::regex(&format!(
                r"{PROGRAM_START}\s*(?:<[^()<>;{{}}]*>\s*)?(?:\?\.\s*)?\("
            ))?,
            systemctl_call: pattern::regex(r"(?i)systemctl\w*\s*\(\s*&?\s*(?:vec!\s*)?$")?,
            wrapped: pattern::regex(&format!("{WRAPPED}$"))?,
        })
    }
}

/// A string in the code text: where its `"` is, and its value.
#[derive(Debug)]
pub struct Literal {
    pub at: usize,
    pub value: String,
}

/// A kill a string starts: where, as what, and whether it is text a fixture may hold, rather than
/// a string a process start in the file is handed.
#[derive(Debug, PartialEq, Eq)]
pub struct Kill {
    pub at: usize,
    pub call: String,
    pub literal: bool,
}

/// The strings among `literals`, in order, that start a kill: a program sending one, or a shell or
/// systemctl doing so. `code` is the code text they sit in, each as `""`.
pub fn kills(literals: &[Literal], code: &str, patterns: &Patterns) -> Vec<Kill> {
    let closes = paren_pairs(code);
    let started: Vec<(usize, usize)> = patterns
        .starts_a_program
        .find_iter(code.as_bytes())
        .map(|m| {
            let open = m.end().saturating_sub(1);
            (open, closes.get(&open).copied().unwrap_or(code.len()))
        })
        .collect();
    let literal = |at: usize| !started.iter().any(|&(from, to)| at > from && at < to);
    let mut out = Vec::new();
    for l in literals {
        let named = is_program(&l.value, KILL_PROGRAMS)
            && pattern::found(&patterns.starts_program, before(code, l.at, START_REACH));
        if starts_kill(&l.value) || named {
            out.push(Kill {
                at: l.at,
                call: format!("a kill by \"{}\"", l.value),
                literal: literal(l.at),
            });
        }
    }
    // A program and its arguments as separate strings: systemctl's or loginctl's kill verbs,
    // fuser -k, or a launcher handed a kill program.
    for (n, l) in literals.iter().enumerate() {
        let next = arguments(literals, n, code);
        let any = |test: &dyn Fn(&str) -> bool| next.iter().any(|a| test(a));
        let mut hit = |call: String| {
            out.push(Kill {
                at: l.at,
                call,
                literal: literal(l.at),
            });
        };
        let value = l.value.as_str();
        if is_program(value, &[SYSTEMCTL]) && any(&|a| SYSTEMCTL_KILLS.contains(&a)) {
            hit(format!("a kill by {SYSTEMCTL}"));
        }
        if SYSTEMCTL_KILLS.contains(&value) && in_systemctl_call(code, l.at, patterns) {
            hit(format!("a kill by {SYSTEMCTL}"));
        }
        if is_program(value, &[LOGINCTL]) && any(&|a| LOGINCTL_KILLS.contains(&a)) {
            hit(format!("a kill by {LOGINCTL}"));
        }
        if is_program(value, &[FUSER]) && any(&fuser_kill) {
            hit(format!("a kill by {FUSER}"));
        }
        if is_program(value, LAUNCHERS) && any(&|a| is_program(a, KILL_PROGRAMS)) {
            hit(format!("a kill by \"{value}\""));
        }
    }
    out
}

/// How many strings after a program's name are read as its arguments wherever its statement ends.
const ARGUMENTS_READ_ANYWAY: usize = 4;

/// The strings read as the arguments of `literals[n]`, if it names a program whose arguments may
/// send a kill: every one to the end of its statement, and the next `ARGUMENTS_READ_ANYWAY`
/// whether or not they are in it. The second set keeps every kill found by that count alone, so
/// reading to the statement's end only ever finds more.
fn arguments<'l>(literals: &'l [Literal], n: usize, code: &str) -> Vec<&'l str> {
    let Some(program) = literals.get(n) else {
        return Vec::new();
    };
    let value = program.value.as_str();
    let takes_kill = [&[SYSTEMCTL, LOGINCTL, FUSER][..], LAUNCHERS]
        .iter()
        .any(|names| is_program(value, names));
    let end = if takes_kill {
        statement_end(code, program.at)
    } else {
        0
    };
    literals
        .iter()
        .skip(n + 1)
        .enumerate()
        .take_while(|&(k, a)| k < ARGUMENTS_READ_ANYWAY || a.at < end)
        .map(|(_, a)| a.value.as_str())
        .collect()
}

/// Where the statement holding `at` ends in the code text: at a `;` outside every bracket opened
/// after `at`, or at a `}` closing a block `at` is in. Closing a call or array `at` is in doesn't
/// end it, so a builder's later calls (`Command::new("x").args([…])`) and a start's array are in
/// it; with no `;`, it runs to its block's `}`.
fn statement_end(code: &str, at: usize) -> usize {
    let mut depth = 0_isize;
    let tail = code.as_bytes().get(at..).unwrap_or_default();
    for (i, b) in tail.iter().enumerate() {
        match *b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth -= 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return at.saturating_add(i);
                }
            }
            b';' if depth <= 0 => return at.saturating_add(i),
            _ => {}
        }
    }
    code.len()
}

/// Whether the string at `at` is an element of an array a call named for systemctl is handed
/// (`systemctl_call`), wrapped in a conversion or joining macro or not. The array is found by
/// reading back over the elements before the string, each bracket pair whole, to the first bracket
/// left open; a `;` outside every pair ends the search.
fn in_systemctl_call(code: &str, at: usize, patterns: &Patterns) -> bool {
    let near = before(code, at, START_REACH);
    let from = patterns.wrapped.find(near.as_bytes()).map_or(at, |m| {
        at.saturating_sub(near.len()).saturating_add(m.start())
    });
    let mut depth = 0_usize;
    let head = code.as_bytes().get(..from).unwrap_or_default();
    for (i, b) in head.iter().enumerate().rev() {
        match *b {
            b')' | b']' | b'}' => depth += 1,
            b'[' if depth == 0 => {
                return pattern::found(&patterns.systemctl_call, before(code, i, 200));
            }
            b'(' | b'{' | b';' if depth == 0 => return false,
            b'(' | b'[' | b'{' => depth -= 1,
            _ => {}
        }
    }
    false
}

/// Whether `value` is a kill program's name, by itself or as a path's last part.
pub fn names_kill_program(value: &str) -> bool {
    is_program(value, KILL_PROGRAMS)
}

/// Whether `code` hands the binding `name` to a process start, as the program it runs, through
/// any wrappers, by its name or a path ending in it (`Self::NAME`, `consts::NAME`). A name that isn't a plain ASCII identifier is taken to be handed to one.
///
/// # Errors
///
/// Why the pattern didn't build.
pub fn starts_binding(code: &str, name: &str) -> Result<bool, String> {
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Ok(true);
    }
    let started = pattern::regex(&format!(
        r"{PROGRAM_START}\s*\(\s*\[?\s*{WRAPPED}(?:\w+\s*::\s*)*\b{name}\b"
    ))?;
    Ok(pattern::found(&started, code))
}

/// The up to `chars` characters of `code` before `at`.
fn before(code: &str, at: usize, chars: usize) -> &str {
    let head = code.get(..at).unwrap_or_default();
    let from = head
        .char_indices()
        .rev()
        .nth(chars.saturating_sub(1))
        .map_or(0, |(i, _)| i);
    head.get(from..).unwrap_or_default()
}

/// Each `(` in the code text, by where it is, with where the `)` closing it is, or the text's end.
fn paren_pairs(code: &str) -> HashMap<usize, usize> {
    let mut pairs = HashMap::new();
    let mut open = Vec::new();
    for (i, b) in code.bytes().enumerate() {
        if b == b'(' {
            open.push(i);
        } else if b == b')'
            && let Some(from) = open.pop()
        {
            pairs.insert(from, i);
        }
    }
    for from in open {
        pairs.insert(from, code.len());
    }
    pairs
}

/// Whether `line`, a string's value, is a shell command line that sends a signal.
pub fn starts_kill(line: &str) -> bool {
    line.chars().any(space) && reads_as_kill(line, 0, 0)
}

/// Whitespace as JavaScript's `\s` reads it, give or take U+0085.
fn space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn reads_as_kill(line: &str, open_quotes: usize, depth: usize) -> bool {
    if depth > NESTED_READINGS {
        return names_a_kill(line);
    }
    let chars: Vec<char> = line.chars().collect();
    match shell_commands(&chars) {
        Err(Unclosed { quote }) => {
            if !names_a_kill(line) {
                return false;
            }
            let Some(at) = quote else { return true };
            if open_quotes >= OPEN_QUOTE_READINGS {
                return true;
            }
            let closed = format!("{line}{}", chars.get(at).copied().unwrap_or('\''));
            let plain: String = chars
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != at)
                .map(|(_, c)| c)
                .collect();
            reads_as_kill(&closed, open_quotes + 1, depth)
                || reads_as_kill(&plain, open_quotes + 1, depth)
        }
        Ok(read) => {
            let named = names_a_kill(line);
            read.commands
                .iter()
                .any(|words| command_kills(words, named))
                || read
                    .inner
                    .iter()
                    .any(|inner| reads_as_kill(inner, open_quotes, depth + 1))
        }
    }
}

fn names_a_kill(text: &str) -> bool {
    let without = |with: Option<char>| -> String {
        text.chars()
            .filter_map(|c| {
                if matches!(c, '"' | '\'' | '`' | '\\') {
                    with
                } else {
                    Some(c)
                }
            })
            .collect()
    };
    let names = |text: &str| {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| KILL_WORDS.contains(&word))
    };
    names(&without(None)) || names(&without(Some(' ')))
}

/// Whether one command's words send a signal, `named` saying whether its line names a kill.
fn command_kills(words: &[String], named: bool) -> bool {
    let program = words
        .iter()
        .find(|w| !is_program(w, LAUNCHERS) && !starter(w))
        .map_or("", String::as_str);
    if program.contains(SUBSTITUTION) && (named || names_a_kill(&program.replace(SUBSTITUTION, "")))
    {
        return true;
    }
    let launched = words
        .first()
        .is_some_and(|w| is_program(w, LAUNCHERS) || starter(w));
    for (i, word) in words.iter().enumerate() {
        let rest = words.get(i + 1..).unwrap_or_default();
        // A word names the program a command runs when it opens the command, follows a launcher
        // and its options however many there are, or takes an argument; elsewhere it is prose.
        if i > 0 && !launched && !rest.first().is_some_and(|w| argument(w)) {
            continue;
        }
        let kills = if word == "kill" || word.ends_with("/kill") {
            !kills_only_its_own(rest)
        } else if is_program(word, KILL_PROGRAMS) {
            true
        } else if is_program(word, &[SYSTEMCTL]) {
            rest.iter().any(|w| w == "kill")
        } else if is_program(word, &[LOGINCTL]) {
            rest.iter().any(|w| LOGINCTL_KILLS.contains(&w.as_str()))
        } else if is_program(word, &[FUSER]) {
            rest.iter().any(|w| fuser_kill(w))
        } else {
            false
        };
        if kills {
            return true;
        }
    }
    false
}

/// Whether `word` runs one of `names`, by its name or a path to it.
fn is_program(word: &str, names: &[&str]) -> bool {
    let (dir, name) = word.rsplit_once('/').unwrap_or(("", word));
    !dir.chars().any(space) && names.contains(&name)
}

/// What a command line may open with before the program it runs: an assignment or a keyword.
fn starter(word: &str) -> bool {
    if KEYWORDS.contains(&word) {
        return true;
    }
    word.split_once('=').is_some_and(|(name, value)| {
        !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && !value.chars().any(space)
    })
}

/// A word that reads as a program's argument, not prose: an option, a number, a variable, a job,
/// a brace or a path. Prose punctuation ends no shell argument, so "after a kill -9, with" is a
/// sentence.
fn argument(word: &str) -> bool {
    if word.ends_with([',', '.', ':']) || word.chars().any(space) {
        return false;
    }
    let mut chars = word.chars();
    match chars.next() {
        Some('-' | '$' | '%' | '{') => true,
        Some(c) if c.is_ascii_digit() => true,
        Some('/') => chars
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_'),
        _ => false,
    }
}

fn fuser_kill(word: &str) -> bool {
    word == "--kill"
        || word.strip_prefix('-').is_some_and(|flags| {
            flags
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .any(|c| c == 'k')
        })
}

/// Whether a `kill`'s words, past the program, name only its own targets: past one signal spec
/// and a `--`, each operand the shell itself, its last background job, or a plain variable
/// holding a pid the script started.
fn kills_only_its_own(words: &[String]) -> bool {
    let mut i = 0;
    let word = |i: usize| words.get(i).map_or("", String::as_str);
    if matches!(word(0), "-s" | "-n" | "--signal") {
        i = 2;
    } else if signal_spec(word(0)) {
        i = 1;
    }
    if word(i) == "--" {
        i += 1;
    }
    let operands = words.get(i..).unwrap_or_default();
    !operands.is_empty() && operands.iter().all(|w| own_target(w))
}

fn signal_spec(word: &str) -> bool {
    if let Some(value) = word.strip_prefix("--signal=") {
        return !value.is_empty() && !value.chars().any(space);
    }
    let Some(spec) = word.strip_prefix('-') else {
        return false;
    };
    if !spec.is_empty() && spec.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    let letters = spec.bytes().take_while(u8::is_ascii_uppercase).count();
    letters > 0
        && spec
            .bytes()
            .skip(letters)
            .all(|b| b.is_ascii_digit() || b == b'+')
}

fn own_target(word: &str) -> bool {
    let name = |s: &str| {
        let mut chars = s.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if word == "$$" || word == "$!" {
        return true;
    }
    if let Some(braced) = word.strip_prefix("${").and_then(|r| r.strip_suffix('}')) {
        return name(braced);
    }
    word.strip_prefix('$').is_some_and(name)
}

/// A quote or a substitution the line opens and never closes, at `quote` if a quote.
struct Unclosed {
    quote: Option<usize>,
}

/// A shell line's commands, each as its words, and the text that may be a command line of its own.
struct Read {
    commands: Vec<Vec<String>>,
    inner: Vec<String>,
}

/// A word, with its quotes and escapes removed. It is `bare` when no part of it was quoted,
/// escaped or substituted.
struct Word {
    text: String,
    bare: bool,
    quoted: bool,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Part {
    Bare,
    Quoted,
    Substituted,
}

/// What a line is read into as it goes: its commands, the word being read, and the inner text.
struct Reader {
    commands: Vec<Vec<Word>>,
    inner: Vec<String>,
    word: Option<Word>,
}

impl Reader {
    fn end(&mut self) {
        if let Some(word) = self.word.take() {
            if word.quoted {
                self.inner.push(word.text.clone());
            }
            if let Some(command) = self.commands.last_mut() {
                command.push(word);
            }
        }
    }

    fn add(&mut self, text: &str, part: Part) {
        let word = self.word.get_or_insert_with(|| Word {
            text: String::new(),
            bare: true,
            quoted: false,
        });
        word.text.push_str(text);
        word.bare &= part == Part::Bare;
        word.quoted |= part == Part::Quoted;
    }
}

fn slice(line: &[char], from: usize, to: usize) -> String {
    line.get(from..to).unwrap_or_default().iter().collect()
}

fn find(line: &[char], c: char, from: usize) -> Option<usize> {
    (from..line.len()).find(|&i| line.get(i) == Some(&c))
}

/// A shell line's commands, each as its words with their quotes and escapes removed, and the text
/// that may be a command line of its own: inside each quote and substitution, each word with a
/// quoted part, and each here-string. A substitution stands in its word as `$()`.
fn shell_commands(line: &[char]) -> Result<Read, Unclosed> {
    let mut r = Reader {
        commands: vec![Vec::new()],
        inner: Vec::new(),
        word: None,
    };
    let mut i = 0;
    while let Some(&c) = line.get(i) {
        let next = line.get(i + 1).copied();
        if c == '\\' {
            if next != Some('\n') {
                r.add(&next.map_or_else(String::new, String::from), Part::Quoted);
            }
            i += 1;
        } else if c == '#' && r.word.is_none() {
            i = find(line, '\n', i).unwrap_or(line.len()).saturating_sub(1);
        } else if c == '$' && next == Some('\'') {
            let close = ansi_quote_end(line, i + 2)?;
            let body = ansi_c(&slice(line, i + 2, close));
            r.inner.push(body.clone());
            r.add(&body, Part::Quoted);
            i = close;
        } else if c == '$' && next == Some('"') {
            // The `"` after it opens a double quote.
        } else if c == '\'' {
            let close = find(line, '\'', i + 1).ok_or(Unclosed { quote: Some(i) })?;
            let body = slice(line, i + 1, close);
            r.inner.push(body.clone());
            r.add(&body, Part::Quoted);
            i = close;
        } else if c == '"' {
            let close = double_quote_end(line, i + 1)?;
            let body = double_quoted(&slice(line, i + 1, close));
            let cut = [body.find("$("), body.find('`')]
                .into_iter()
                .flatten()
                .min();
            let word = cut.map_or_else(
                || body.clone(),
                |at| format!("{}{SUBSTITUTION}", body.get(..at).unwrap_or_default()),
            );
            r.inner.push(body);
            r.add(&word, Part::Quoted);
            i = close;
        } else if c == '`' || (c == '$' && next == Some('(')) {
            let (from, close) = if c == '`' {
                (i + 1, backtick_end(line, i)?)
            } else {
                (i + 2, substitution_end(line, i + 2)?)
            };
            r.inner.push(slice(line, from, close));
            r.add(SUBSTITUTION, Part::Substituted);
            i = close;
        } else if (c == '&' || c == '|')
            && (r
                .word
                .as_ref()
                .is_some_and(|w| w.text.ends_with(['<', '>']))
                || (c == '&' && next == Some('>')))
        {
            r.add(&c.to_string(), Part::Bare);
        } else if matches!(c, ';' | '&' | '|' | '\n' | '(' | ')') {
            r.end();
            r.commands.push(Vec::new());
            if (c == '&' || c == '|') && next == Some(c) {
                i += 1;
            }
        } else if space(c) {
            r.end();
        } else {
            r.add(&c.to_string(), Part::Bare);
        }
        i += 1;
    }
    r.end();
    let mut inner = r.inner;
    let commands = r
        .commands
        .into_iter()
        .map(|words| without_redirections(words, &mut inner))
        .collect();
    Ok(Read { commands, inner })
}

/// A command's words less its redirections and their targets, a here-string's kept in `inner`.
fn without_redirections(words: Vec<Word>, inner: &mut Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        let operator = word.text.trim_start_matches(|c: char| c.is_ascii_digit());
        let redirection = operator.starts_with(['<', '>']) || operator.starts_with("&>");
        if !word.bare || !redirection {
            out.push(word.text);
            continue;
        }
        let alone = operator == "<<-"
            || (operator.starts_with(['<', '>', '&'])
                && operator.chars().all(|c| matches!(c, '<' | '>' | '&' | '|')));
        let here = operator.starts_with("<<<");
        let target = if alone {
            words.next().map(|w| w.text)
        } else {
            operator.strip_prefix("<<<").map(str::to_owned)
        };
        if here && let Some(target) = target {
            inner.push(target);
        }
    }
    out
}

/// Where the `"` that closes a double quote whose content starts at `from` is.
fn double_quote_end(line: &[char], from: usize) -> Result<usize, Unclosed> {
    let mut i = from;
    while let Some(&c) = line.get(i) {
        match c {
            '\\' => i += 1,
            '"' => return Ok(i),
            '`' => i = backtick_end(line, i)?,
            '$' if line.get(i + 1) == Some(&'(') => i = substitution_end(line, i + 2)?,
            _ => {}
        }
        i += 1;
    }
    Err(Unclosed {
        quote: Some(from.saturating_sub(1)),
    })
}

fn backtick_end(line: &[char], at: usize) -> Result<usize, Unclosed> {
    let mut i = at + 1;
    while let Some(&c) = line.get(i) {
        match c {
            '\\' => i += 1,
            '`' => return Ok(i),
            _ => {}
        }
        i += 1;
    }
    Err(Unclosed { quote: None })
}

/// Where the `'` that closes an ANSI-C quote, `$'…'`, whose content starts at `from` is.
fn ansi_quote_end(line: &[char], from: usize) -> Result<usize, Unclosed> {
    let mut i = from;
    while let Some(&c) = line.get(i) {
        match c {
            '\\' => i += 1,
            '\'' => return Ok(i),
            _ => {}
        }
        i += 1;
    }
    Err(Unclosed {
        quote: Some(from.saturating_sub(1)),
    })
}

/// Where the `)` that closes a `$(` whose content starts at `from` is.
fn substitution_end(line: &[char], from: usize) -> Result<usize, Unclosed> {
    let mut depth = 1usize;
    let mut i = from;
    while let Some(&c) = line.get(i) {
        match c {
            '\\' => i += 1,
            '\'' => i = find(line, '\'', i + 1).ok_or(Unclosed { quote: Some(i) })?,
            '"' => i = double_quote_end(line, i + 1)?,
            '`' => i = backtick_end(line, i)?,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err(Unclosed { quote: None })
}

/// What an ANSI-C quote's content means, its escapes, a letter spelled by its code included.
fn ansi_c(body: &str) -> String {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        i += 1;
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(&e) = chars.get(i) else {
            out.push('\\');
            continue;
        };
        let (radix, from, most) = match e {
            '0'..='7' => (8, i, 3),
            'x' => (16, i + 1, 2),
            'u' => (16, i + 1, 4),
            'U' => (16, i + 1, 8),
            _ => (0, i, 0),
        };
        let digits = (from..from + most)
            .take_while(|&k| chars.get(k).is_some_and(|d| d.is_digit(radix.max(2))))
            .count();
        if digits > 0 {
            let code = u32::from_str_radix(&slice(&chars, from, from + digits), radix);
            out.extend(code.ok().and_then(char::from_u32));
            i = from + digits;
            continue;
        }
        i += 1;
        match e {
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'e' | 'E' => out.push('\u{1b}'),
            'f' => out.push('\u{c}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\u{b}'),
            '"' | '\'' | '\\' | '?' => out.push(e),
            _ => {
                out.push('\\');
                out.push(e);
            }
        }
    }
    out
}

/// What a double quote's content means: a backslash there escapes only `$`, a backtick, `"`, `\`
/// and a newline.
fn double_quoted(body: &str) -> String {
    let mut out = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some(&next @ ('$' | '`' | '"' | '\\' | '\n'))) => {
                chars.next();
                if next != '\n' {
                    out.push(next);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The command lines of `shell_cases.toml`, which holds them as data: in a Rust string here,
    /// each would be a kill by a command line in this file.
    fn lines(table: &str) -> Vec<String> {
        let cases: toml::Table = include_str!("shell_cases.toml").parse().unwrap_or_default();
        cases
            .get(table)
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    }

    #[test]
    fn reads_each_line_that_sends_a_signal_however_quoted_nested_launched_or_left_open() {
        let kills = lines("kills");
        assert!(kills.len() > 100, "{} lines", kills.len());
        let missed: Vec<&String> = kills.iter().filter(|l| !starts_kill(l)).collect();
        assert_eq!(missed, Vec::<&String>::new());
    }

    #[test]
    fn passes_a_shell_ending_its_own_a_word_in_prose_and_a_name_alone() {
        let passes = lines("passes");
        assert!(passes.len() > 40, "{} lines", passes.len());
        let found: Vec<&String> = passes.iter().filter(|l| starts_kill(l)).collect();
        assert_eq!(found, Vec::<&String>::new());
    }
}
