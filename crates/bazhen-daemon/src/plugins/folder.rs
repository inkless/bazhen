//! One plugin's folder, read whole within limits a person can read it in, and its fingerprint.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{Metadata, symlink_metadata};
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use bazhen_client::errno_name;
use bazhen_core::text::hidden;

use super::toml::{Part, parse};
use crate::devices::sha256_hex;
use crate::layer::{PluginPart, called_filled};
use crate::programs::{holds_hidden, read_shown};

/// The most files a plugin holds: a person reads all of them. A wrong folder, such as a whole
/// repository, is read no further than the one after.
const FILES_MAX: usize = 32;

/// The file that says what a plugin is.
const ABOUT: &str = "plugin.toml";

/// A plugin as its folder holds it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Plugin {
    title: String,
    parts: Vec<Part>,
    /// The folder it is in, as the config directory or `config.toml` names it, and where that leads
    /// where it isn't the folder itself.
    folder: String,
    leads_to: Option<String>,
    /// By path in the folder.
    files: BTreeMap<String, PluginFile>,
    /// What isn't part of it, by path in the folder.
    passed_over: Vec<String>,
    /// The files it makes, as `config.toml` names them.
    pages: Vec<String>,
    /// What a person confirms of it.
    fingerprint: String,
}

#[derive(Clone, PartialEq, Eq)]
struct PluginFile {
    text: String,
    is_program: bool,
}

/// The text is a file of the user's: it shows only how long it is.
impl fmt::Debug for PluginFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginFile")
            .field("text", &self.text.len())
            .field("is_program", &self.is_program)
            .finish()
    }
}

/// What it does and what it holds, in one line.
impl fmt::Display for Plugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "\"{}\", {} files in {}",
            self.title,
            self.files.len(),
            self.folder
        )?;
        if let Some(to) = &self.leads_to {
            write!(f, ", which leads to {to}")?;
        }
        for part in &self.parts {
            let (name, run, limit) = (part.name, &part.run, part.time_limit_seconds);
            write!(f, "; [{name}] runs {run} for at most {limit} seconds")?;
        }
        if !self.pages.is_empty() {
            write!(f, "; pages: {}", self.pages.join(", "))?;
        }
        write!(f, "; fingerprint {}", self.fingerprint)?;
        if !self.passed_over.is_empty() {
            write!(f, "; left out: {}", self.passed_over.join(", "))?;
        }
        Ok(())
    }
}

/// Reads the plugin `name` in `folder`, which makes `pages`, its parts among `known`.
///
/// # Errors
///
/// Why it can't be used, in words for who wrote it.
pub(super) fn plugin_in(
    name: &str,
    folder: &Path,
    pages: &[String],
    known: &[PluginPart],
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
    let contents = parse(&about.text, known).map_err(|why| format!("{ABOUT}: {why}"))?;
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
    let mut plugin = Plugin {
        title: contents.title,
        parts: contents.parts,
        folder: named,
        leads_to,
        files,
        passed_over,
        pages: pages.to_vec(),
        fingerprint: String::new(),
    };
    plugin.fingerprint = fingerprint(name, &plugin);
    Ok(plugin)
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

/// SHA-256 over all that a person confirms of `plugin`, called `name`: each field with its length
/// before it and each list with its count, so that no two plugins give the same input.
fn fingerprint(name: &str, plugin: &Plugin) -> String {
    let mut input = String::new();
    let mut add = |field: &str| {
        input.push_str(&field.len().to_string());
        input.push(':');
        input.push_str(field);
    };
    add(name);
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
        add(page);
    }
    sha256_hex(&input)
}

#[cfg(test)]
pub(in crate::plugins) mod tests;
