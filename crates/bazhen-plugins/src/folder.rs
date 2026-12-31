//! One plugin's folder, read whole within limits a person can read it in, and its fingerprint.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{Metadata, symlink_metadata};
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use bazhen_client::{Unread, errno_name, read_regular};
use bazhen_core::text::hidden;
use bazhen_protocol::plugins::PLUGIN_TEXT_MAX;
use bazhen_secret::hash_token;
use bazhen_store::{PluginFile, PluginPage, WholePlugin};

use super::PluginPart;
use super::toml::{Part, parse};
use crate::config::holds_hidden;

/// The most files a plugin holds: a person reads all of them. A wrong folder, such as a whole
/// repository, is read no further than the one after.
const FILES_MAX: usize = 32;

/// The most pages a plugin makes: a person reads all of them, and the view of every plugin holds them.
const PAGES_MAX: usize = 16;

/// Where a page leads, of those that a part makes, or why it can't be used.
pub(crate) type Place<'a> = &'a dyn Fn(&PluginPart, &str) -> Result<String, String>;

/// The file that says what a plugin is.
pub(super) const ABOUT: &str = "plugin.toml";

/// A plugin as its folder holds it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Plugin {
    pub(super) title: String,
    pub(super) parts: Vec<Part>,
    /// What a person confirms of it, and its fingerprint.
    pub(super) whole: WholePlugin,
    pub(super) fingerprint: String,
    /// What isn't part of it, by path in the folder.
    pub(super) passed_over: Vec<String>,
}

/// What it does and what it holds, in one line.
impl fmt::Display for Plugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "\"{}\", {} files in {}",
            self.title,
            self.whole.files.len(),
            self.whole.folder
        )?;
        if let Some(to) = &self.whole.leads_to {
            write!(f, ", which leads to {to}")?;
        }
        for part in &self.parts {
            let (name, run, limit) = (part.name, &part.run, part.time_limit_seconds);
            write!(f, "; [{name}] runs {run} for at most {limit} seconds")?;
        }
        if !self.whole.pages.is_empty() {
            let pages: Vec<_> = self.whole.pages.iter().map(placed).collect();
            write!(f, "; pages: {}", pages.join(", "))?;
        }
        write!(f, "; fingerprint {}", self.fingerprint)?;
        if !self.passed_over.is_empty() {
            write!(f, "; left out: {}", self.passed_over.join(", "))?;
        }
        Ok(())
    }
}

/// `page` with where it leads, for whoever confirms it.
pub(super) fn placed(page: &PluginPage) -> String {
    format!("{}, which leads to {}", page.page, page.leads_to)
}

/// The `pages` that a plugin with `parts`, among `known`, makes, each of which leads where `place` says.
///
/// # Errors
///
/// Why it can't make them.
fn made(
    pages: &[String],
    parts: &[Part],
    known: &[PluginPart],
    place: Place<'_>,
) -> Result<Vec<PluginPage>, String> {
    if pages.is_empty() {
        return Ok(Vec::new());
    }
    if pages.len() > PAGES_MAX {
        return Err(format!(
            "config.toml gives it {} pages, and a plugin makes at most {PAGES_MAX}",
            pages.len()
        ));
    }
    let mut makers = known.iter().filter(|part| part.leads_to.is_some());
    let has = |maker: &&PluginPart| parts.iter().any(|part| part.name == maker.name);
    let Some(maker) = makers.clone().find(has) else {
        let lacks = makers.next().map_or_else(
            || "this Bazhen has no part that makes any".to_owned(),
            |maker| format!("its {ABOUT} has no [{}]", maker.name),
        );
        return Err(format!("config.toml gives it pages, and {lacks}"));
    };
    let made = pages.iter().map(|page| {
        Ok(PluginPage {
            page: page.clone(),
            leads_to: place(maker, page)?,
        })
    });
    made.collect()
}

/// Reads the plugin `name` in `folder`, which makes `pages`, its parts among `known`, each page where
/// `place` says.
///
/// # Errors
///
/// Why it can't be used, in words for who wrote it.
pub(super) fn plugin_in(
    name: &str,
    folder: &Path,
    pages: &[String],
    known: &[PluginPart],
    place: Place<'_>,
) -> Result<Plugin, String> {
    let named = shown("its folder's path", folder)?;
    let root = std::fs::canonicalize(folder).map_err(|err| match err.kind() {
        ErrorKind::NotFound => format!("there is no folder at {named}"),
        _ => format!("can't read {named}: {}", errno_name(&err)),
    })?;
    if !root.is_dir() {
        return Err(format!("{named} isn't a folder"));
    }
    let leads_to = (root != folder)
        .then(|| shown("the path its folder leads to", &root))
        .transpose()?;
    // Before the rest: a folder that is none of a plugin's is told so, whatever else is in it.
    let about = match symlink_metadata(root.join(ABOUT)) {
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Err(format!("it has no {ABOUT}"));
        }
        Err(err) => return Err(format!("can't read {ABOUT}: {}", errno_name(&err))),
        Ok(meta) => file(&root, ABOUT, &meta)?,
    };
    let contents = parse(&about.text, known).map_err(|why| {
        // By how it starts: further on it can quote the file.
        if why.starts_with(&format!("its {ABOUT} ")) {
            why
        } else {
            format!("{ABOUT}: {why}")
        }
    })?;
    let (listed, passed_over) = list(&root)?;
    let mut files = BTreeMap::from([(ABOUT.to_owned(), about)]);
    for (path, meta) in listed.into_iter().filter(|(path, _)| path != ABOUT) {
        let read = file(&root, &path, &meta)?;
        files.insert(path, read);
    }
    for Part { name, run, .. } in &contents.parts {
        let why = match files.get(run) {
            None => "isn't one of the plugin's files",
            Some(file) if !file.is_program => {
                "isn't marked as a program: make it one with chmod +x"
            }
            Some(file) if !file.text.starts_with("#!") => "doesn't start with #! and what runs it",
            Some(_) => continue,
        };
        return Err(format!("\"{run}\", which [{name}] runs, {why}"));
    }
    let pages = made(pages, &contents.parts, known, place)?;
    let whole = WholePlugin {
        name: name.to_owned(),
        folder: named,
        leads_to,
        files,
        pages,
    };
    Ok(Plugin {
        title: contents.title,
        parts: contents.parts,
        fingerprint: fingerprint(&whole),
        whole,
        passed_over,
    })
}

/// `path` as a screen can show it, or why `what` can't be used.
fn shown(what: &str, path: &Path) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("{what} isn't UTF-8 text"))?;
    match text.chars().find(|&c| hidden(c)) {
        Some(c) => Err(format!("{what} {}", holds_hidden(c))),
        None => Ok(text.to_owned()),
    }
}

/// What a folder holds: each file, and what isn't one, by its path in it, then what is left out.
type Listed = (BTreeMap<String, Metadata>, Vec<String>);

/// What is in the folder `root` and those below it, up to [`FILES_MAX`] files. What is left out isn't
/// gone into and doesn't count.
fn list(root: &Path) -> Result<Listed, String> {
    let (mut files, mut passed_over) = (BTreeMap::new(), Vec::new());
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        let unread = |err: std::io::Error| {
            let folder = if folder.as_os_str().is_empty() {
                "its folder".to_owned()
            } else {
                folder.display().to_string()
            };
            format!("can't read {folder}: {}", errno_name(&err))
        };
        for entry in std::fs::read_dir(root.join(&folder)).map_err(unread)? {
            let entry = entry.map_err(unread)?;
            let name = entry.file_name();
            let below = folder.join(&name);
            let path = shown("the name of a file in it", &below)?;
            if is_left_out(Path::new(&name)) {
                passed_over.push(path);
                continue;
            }
            // Of the entry itself: a link isn't followed.
            let meta = entry.metadata().map_err(unread)?;
            if meta.is_dir() {
                folders.push(below);
                continue;
            }
            files.insert(path, meta);
            if files.len() > FILES_MAX {
                return Err(format!(
                    "it holds more than {FILES_MAX} files, and a person must be able to read all of \
                     them"
                ));
            }
        }
    }
    passed_over.sort();
    Ok((files, passed_over))
}

/// Whether what is called `name` is no part of a plugin: hidden, or filled by a tool.
fn is_left_out(name: &Path) -> bool {
    name.as_os_str().as_encoded_bytes().starts_with(b".") || called_filled(name)
}

/// The file at `path` in `root`, as `meta` has it.
fn file(root: &Path, path: &str, meta: &Metadata) -> Result<PluginFile, String> {
    if meta.is_symlink() {
        return Err(format!(
            "{path} is a link, and a plugin holds only files of its own"
        ));
    }
    let text = read_shown(&root.join(path)).map_err(|why| format!("{path}: {why}"))?;
    Ok(PluginFile {
        text,
        is_program: meta.permissions().mode() & 0o100 != 0,
    })
}

/// The text of the file at `path`, or why it can't be confirmed: a person must be able to read all
/// of it.
fn read_shown(path: &Path) -> Result<String, String> {
    let bytes = read_regular(path, PLUGIN_TEXT_MAX as u64).map_err(|unread| match unread {
        Unread::NotAFile => "it isn't a regular file".to_owned(),
        Unread::TooLarge { max } => format!("it is over {max} bytes"),
        Unread::Io(err) => format!("can't read it: {}", errno_name(&err)),
    })?;
    let text = String::from_utf8(bytes).map_err(|_| "it isn't UTF-8 text".to_owned())?;
    let found = (1..)
        .zip(text.split('\n'))
        .find_map(|(at, line): (u32, _)| {
            Some((at, line.chars().find(|&c| hidden(c) && c != '\t')?))
        });
    match found {
        Some((at, c)) => Err(format!("line {at} {}", holds_hidden(c))),
        None => Ok(text),
    }
}

/// SHA-256 over all that a person confirms of `plugin`: each field with its length
/// before it and each list with its count, so that no two plugins give the same input.
pub(super) fn fingerprint(plugin: &WholePlugin) -> String {
    let mut input = String::new();
    let mut add = |field: &str| {
        input.push_str(&field.len().to_string());
        input.push(':');
        input.push_str(field);
    };
    add(&plugin.name);
    add(&plugin.folder);
    // Empty where it leads nowhere else, which no path is.
    add(plugin.leads_to.as_deref().unwrap_or_default());
    add(&plugin.files.len().to_string());
    for (path, file) in &plugin.files {
        add(path);
        add(&file.text);
        add(if file.is_program { "program" } else { "" });
    }
    add(&plugin.pages.len().to_string());
    for page in &plugin.pages {
        add(&page.page);
        add(&page.leads_to);
    }
    hash_token(&input)
}

/// The folders that tools fill with files nobody wrote, by their names. Those that start with a dot,
/// as `.venv`, are hidden already. One that holds what was built, as `dist`, isn't one: a page made
/// for the human may be in it.
const FILLED: [&str; 4] = ["__pycache__", "node_modules", "target", "venv"];

/// Whether `dir` is called as a folder that a tool fills.
#[must_use]
pub fn called_filled(dir: &Path) -> bool {
    let name = dir.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| FILLED.contains(&name))
}

#[cfg(test)]
pub(crate) mod tests;
