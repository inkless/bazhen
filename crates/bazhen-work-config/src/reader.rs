//! The config folder read: its `presets/`, `prompts/` and `AGENTS.md`, read again whenever a listing
//! or a file's modification time or size changes, so an edit takes effect at the next use with no
//! restart. A file that stops parsing keeps the copy read before it in this run, or else Bazhen's
//! own; the problem is reported once for each change. A problem names its file from the config
//! folder (`presets/lead.md`), since agents are shown it and have no need of the user's home. The
//! log names the file and a fixed kind of problem only: a problem's words can quote the file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use crate::preset_file::{FILE_MAX, PresetFile, PresetSource, parse_preset};
use crate::presets::{UserPreset, resolve_presets};
use bazhen_client::{Unread, errno_name, read_regular};
use bazhen_core::presets::PresetBook;
use bazhen_protocol::presets::{PresetDefinition, PresetProblem};
use bazhen_protocol::text::trim;

use crate::builtin;
use crate::snapshot::Snapshot;
use crate::template::{Kind, Template};

const PRESETS: &str = "presets";
/// The folder presets were read from when they were roles, which nothing reads now.
const ROLES: &str = "roles";
const PROMPTS: &str = "prompts";
/// The prompt beside these that the core reads itself: the approver's rules.
const APPROVER: &str = "approver";
/// The user's own words for every agent, a file of the config folder itself.
const OWN_WORDS: &str = "AGENTS.md";

/// What follows a problem when the file's copy read before stands in its place.
const KEPT: &str = "; the copy read before stands";
/// What follows a prompt's problem when Bazhen's own stands in its place.
const OWN: &str = "; Bazhen's own stands";
/// What follows a problem of the user's own words when no copy of them stands.
const UNTOLD: &str = "; agents are told nothing of it";

/// The work layer's configuration, read from a config folder.
#[derive(Debug)]
pub struct Config {
    /// The config folder, or none for a daemon given none, which has only Bazhen's own.
    dir: Option<PathBuf>,
    builtins: Vec<PresetDefinition>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The listings' signature at the last read, and what it read.
    last: Option<(String, Arc<Snapshot>)>,
    /// The last copy of each preset file that was taken in this run, by its name from the folder.
    presets: HashMap<String, PresetDefinition>,
    /// The same, of each prompt.
    prompts: HashMap<&'static str, Template>,
    /// The same, of the user's own words for every agent.
    own: Option<String>,
}

/// Its copies are what agents are told: it shows how many files it keeps a copy of.
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("last", &self.last)
            .field("presets", &self.presets.len())
            .field("prompts", &self.prompts.len())
            .field("own", &self.own.is_some())
            .finish()
    }
}

/// A problem with a file: what the human is told, and the kind of it, which is all the log says.
struct Found {
    file: String,
    problem: String,
    kind: &'static str,
}

impl Config {
    #[must_use]
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            builtins: builtin::presets(),
            state: Mutex::default(),
        }
    }

    /// The configuration in force now, read again if a folder changed since the last read.
    pub fn current(&self) -> Arc<Snapshot> {
        let presets = self.listing(PRESETS);
        let prompts = self.listing(PROMPTS);
        let beside = self.listing("");
        let unmoved = self
            .listing(ROLES)
            .is_ok_and(|listing| !listing.files.is_empty());
        let signature = format!(
            "{}\n\n{}\n\n{}\n\n{unmoved}",
            signature(&presets),
            signature(&prompts),
            signature(&beside)
        );
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((seen, now)) = state.last.as_ref()
            && *seen == signature
        {
            return Arc::clone(now);
        }
        let now = Arc::new(self.read(&mut state, &presets, &prompts, &beside, unmoved));
        state.last = Some((signature, Arc::clone(&now)));
        now
    }

    fn listing(&self, folder: &str) -> Result<Listing, String> {
        self.dir
            .as_deref()
            .map_or_else(|| Ok(Listing::default()), |dir| listing(&dir.join(folder)))
    }

    fn read(
        &self,
        state: &mut State,
        presets: &Result<Listing, String>,
        prompts: &Result<Listing, String>,
        beside: &Result<Listing, String>,
        unmoved: bool,
    ) -> Snapshot {
        let mut found = Vec::new();
        let (book, mut notices) = self.read_presets(state, presets, &mut found);
        notices.extend(replaced(&book));
        if unmoved {
            notices.push(PresetProblem {
                file: ROLES.to_owned(),
                problem: format!(
                    "roles are presets now, and nothing reads this folder: move its files to \
                     {PRESETS}/"
                ),
            });
        }
        let [bazhen, preset, minimal, agent_mail] =
            Kind::ALL.map(|kind| self.read_prompt(state, kind, prompts, &mut found, &mut notices));
        if let Err(error) = prompts {
            found.push(Found {
                file: PROMPTS.to_owned(),
                problem: error.clone(),
                kind: "folder",
            });
        }
        if let Ok(listing) = prompts {
            for file in &listing.files {
                let name = file.strip_suffix(".md").unwrap_or(file);
                if Kind::named(name).is_none() && name != APPROVER {
                    found.push(Found {
                        file: format!("{PROMPTS}/{file}"),
                        problem: format!(
                            "Bazhen has no prompt named {name}; it has {}",
                            Kind::ALL
                                .map(Kind::name)
                                .into_iter()
                                .chain([APPROVER])
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        kind: "unknown prompt",
                    });
                }
            }
        }
        let own = self.read_own(state, beside, &mut found);
        for Found { file, kind, .. } in &found {
            tracing::warn!(file = %file, kind, "bazhen: a configuration file has a problem");
        }
        for PresetProblem { file, .. } in &notices {
            tracing::info!(file = %file, "bazhen: a configuration file has a notice");
        }
        Snapshot {
            book,
            problems: found
                .into_iter()
                .map(|f| PresetProblem {
                    file: f.file,
                    problem: f.problem,
                })
                .collect(),
            notices,
            bazhen,
            preset,
            minimal,
            agent_mail,
            own,
        }
    }

    /// The presets in force: Bazhen's, each replaced whole by a user's file of its key, and the
    /// user's files of new keys. A file that doesn't parse gives its copy taken before in this run
    /// if there is one, and is skipped if not. With them, a notice of each line that a file taken as
    /// it is now goes without.
    fn read_presets(
        &self,
        state: &mut State,
        listed: &Result<Listing, String>,
        found: &mut Vec<Found>,
    ) -> (PresetBook, Vec<PresetProblem>) {
        let files = listed.as_ref().map_or(&[][..], |l| l.files.as_slice());
        let mut user: Vec<UserPreset> = Vec::new();
        let mut notices = Vec::new();
        for file in files {
            let shown = format!("{PRESETS}/{file}");
            match self.read_preset(file) {
                Ok(read) => {
                    notices.extend(read.notices.into_iter().map(|problem| PresetProblem {
                        file: shown.clone(),
                        problem,
                    }));
                    state.presets.insert(shown.clone(), read.preset);
                }
                Err((problem, kind)) => found.push(Found {
                    file: shown.clone(),
                    problem: if state.presets.contains_key(&shown) {
                        format!("{problem}{KEPT}")
                    } else {
                        problem
                    },
                    kind,
                }),
            }
            if let Some(preset) = state.presets.get(&shown) {
                user.push(UserPreset {
                    file: shown,
                    preset: preset.clone(),
                });
            }
        }
        if let Err(error) = listed {
            found.push(Found {
                file: PRESETS.to_owned(),
                problem: error.clone(),
                kind: "folder",
            });
        }
        (resolve_presets(&self.builtins, &user), notices)
    }

    /// A user's preset file, by its name in the folder, or why it isn't one, and the kind of why.
    fn read_preset(&self, file: &str) -> Result<PresetFile, (String, &'static str)> {
        let key = file.strip_suffix(".md").unwrap_or(file);
        let bytes = self.read_file(PRESETS, file)?;
        parse_preset(key, &bytes, PresetSource::User).map_err(|problem| (problem.served, "preset"))
    }

    /// The prompt of `kind` in force: the user's file if it parses, else the copy taken before in
    /// this run, else Bazhen's own.
    fn read_prompt(
        &self,
        state: &mut State,
        kind: Kind,
        listed: &Result<Listing, String>,
        found: &mut Vec<Found>,
        notices: &mut Vec<PresetProblem>,
    ) -> Template {
        let file = format!("{}.md", kind.name());
        let shown = format!("{PROMPTS}/{file}");
        let own = builtin::prompt(kind);
        let present = listed.as_ref().is_ok_and(|l| l.files.contains(&file));
        if !present {
            return own;
        }
        let read = self.read_file(PROMPTS, &file).and_then(|bytes| {
            Template::parse(kind, &bytes).map_err(|refused| (refused.problem(kind), "template"))
        });
        match read {
            Ok(template) => {
                let left_out: Vec<String> = template
                    .omits()
                    .into_iter()
                    .filter(|name| !own.omits().contains(name))
                    .map(|name| format!("{{{{{name}}}}}"))
                    .collect();
                if !left_out.is_empty() {
                    notices.push(PresetProblem {
                        file: shown,
                        problem: format!(
                            "it leaves out {}, which Bazhen's own fills in; it is used as written",
                            left_out.join(" and ")
                        ),
                    });
                }
                state.prompts.insert(kind.name(), template.clone());
                template
            }
            Err((problem, why)) => {
                let (template, then) = state
                    .prompts
                    .get(kind.name())
                    .map_or((own, OWN), |kept| (kept.clone(), KEPT));
                found.push(Found {
                    file: shown,
                    problem: format!("{problem}{then}"),
                    kind: why,
                });
                template
            }
        }
    }

    /// The user's own words for every agent, trimmed and otherwise as written: the file's, else the
    /// copy taken before in this run, and none without a file.
    fn read_own(
        &self,
        state: &mut State,
        listed: &Result<Listing, String>,
        found: &mut Vec<Found>,
    ) -> String {
        let read = match listed {
            Ok(listing) if !listing.files.iter().any(|file| file == OWN_WORDS) => {
                return String::new();
            }
            Ok(_) => self.read_file("", OWN_WORDS),
            Err(error) => Err((error.clone(), "folder")),
        };
        match read {
            Ok(bytes) => {
                let own = trim(&String::from_utf8_lossy(&bytes)).to_owned();
                state.own = Some(own.clone());
                own
            }
            Err((problem, kind)) => {
                let then = state.own.as_ref().map_or(UNTOLD, |_| KEPT);
                found.push(Found {
                    file: OWN_WORDS.to_owned(),
                    problem: format!("{problem}{then}"),
                    kind,
                });
                state.own.clone().unwrap_or_default()
            }
        }
    }

    /// A file's bytes, by its folder and name, or why they can't be read, and the kind of why.
    fn read_file(&self, folder: &str, file: &str) -> Result<Vec<u8>, (String, &'static str)> {
        let dir = self.dir.as_deref().unwrap_or(Path::new("."));
        read_regular(&dir.join(folder).join(file), FILE_MAX as u64).map_err(|unread| match unread {
            Unread::NotAFile => ("it isn't a regular file".to_owned(), "not a file"),
            Unread::TooLarge { max } => (
                format!(
                    "it is over {max} bytes, longer than a {} file is",
                    if folder == PRESETS {
                        "preset"
                    } else {
                        "prompt"
                    }
                ),
                "too large",
            ),
            Unread::Io(err) => (format!("can't read it: {}", errno_name(&err)), "unreadable"),
        })
    }
}

/// The `.md` files in a folder, by name, and what tells a changed one apart.
#[derive(Debug, Default)]
struct Listing {
    files: Vec<String>,
    signature: String,
}

fn signature(listed: &Result<Listing, String>) -> String {
    match listed {
        Ok(listing) => listing.signature.clone(),
        Err(error) => format!("error:{error}"),
    }
}

/// The `.md` files of `dir` but hidden ones, sorted, or why it can't be listed. A folder that
/// isn't there holds none.
fn listing(dir: &Path) -> Result<Listing, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Listing::default()),
        Err(err) => return Err(format!("can't list it: {}", errno_name(&err))),
    };
    let mut files: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.strip_suffix(".md").is_some() && !name.starts_with('.'))
        .collect();
    files.sort();
    let signature = files
        .iter()
        .map(|name| match std::fs::metadata(dir.join(name)) {
            Ok(meta) => {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                format!("{name}:{modified}:{}", meta.len())
            }
            Err(_) => format!("{name}:gone"),
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Listing { files, signature })
}

/// A notice of each preset file whose key Bazhen renamed: the file stands, and the preset Bazhen ships
/// under the new key is another.
fn replaced(book: &PresetBook) -> Vec<PresetProblem> {
    builtin::renames()
        .into_iter()
        .filter(|(old, _)| book.get(old).is_some())
        .map(|(old, now)| PresetProblem {
            file: format!("{PRESETS}/{old}.md"),
            problem: format!(
                "Bazhen's own {old} is now {now}; this file is used as written, and changes \
                 nothing of {now}: to change that, write {PRESETS}/{now}.md"
            ),
        })
        .collect()
}
