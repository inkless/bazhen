//! The config folder read: its `roles/` and `prompts/`, read again whenever either folder's listing
//! or a file's modification time or size changes, so an edit takes effect at the next use with no
//! restart. A file that stops parsing keeps the copy read before it in this run, or else Bazhen's
//! own; the problem is reported once for each change. A problem names its file from the config
//! folder (`roles/lead.md`), since agents are shown it and have no need of the user's home. The
//! log names the file and a fixed kind of problem only: a problem's words can quote the file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use crate::role_file::{FILE_MAX, RoleFile, RoleSource, parse_role};
use crate::roles::{Skipped, UserRole, resolve_roles};
use bazhen_client::{Unread, errno_name, read_regular};
use bazhen_core::roles::RoleBook;
use bazhen_protocol::roles::{RoleDefinition, RoleProblem};

use crate::builtin;
use crate::snapshot::Snapshot;
use crate::template::{Kind, Template};

const ROLES: &str = "roles";
const PROMPTS: &str = "prompts";
/// The prompt beside these that the core reads itself: the approver's rules.
const APPROVER: &str = "approver";

/// What follows a problem when the file's copy read before stands in its place.
const KEPT: &str = "; the copy read before stands";
/// What follows a prompt's problem when Bazhen's own stands in its place.
const OWN: &str = "; Bazhen's own stands";

/// The work layer's configuration, read from a config folder.
#[derive(Debug)]
pub struct Config {
    /// The config folder, or none for a daemon given none, which has only Bazhen's own.
    dir: Option<PathBuf>,
    builtins: Vec<RoleDefinition>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The listings' signature at the last read, and what it read.
    last: Option<(String, Arc<Snapshot>)>,
    /// The last copy of each role file that was taken in this run, by its name from the folder.
    roles: HashMap<String, RoleDefinition>,
    /// The same, of each prompt.
    prompts: HashMap<&'static str, Template>,
}

/// Its copies are what agents are told: it shows how many files it keeps a copy of.
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("last", &self.last)
            .field("roles", &self.roles.len())
            .field("prompts", &self.prompts.len())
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
            builtins: builtin::roles(),
            state: Mutex::default(),
        }
    }

    /// The configuration in force now, read again if a folder changed since the last read.
    pub fn current(&self) -> Arc<Snapshot> {
        let roles = self.listing(ROLES);
        let prompts = self.listing(PROMPTS);
        let signature = format!("{}\n\n{}", signature(&roles), signature(&prompts));
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((seen, now)) = state.last.as_ref()
            && *seen == signature
        {
            return Arc::clone(now);
        }
        let now = Arc::new(self.read(&mut state, &roles, &prompts));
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
        roles: &Result<Listing, String>,
        prompts: &Result<Listing, String>,
    ) -> Snapshot {
        let mut found = Vec::new();
        let (book, mut notices) = self.read_roles(state, roles, &mut found);
        notices.extend(replaced(&book));
        let [fleet, role, agent_mail] =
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
        for Found { file, kind, .. } in &found {
            tracing::warn!(file = %file, kind, "bazhen: a configuration file has a problem");
        }
        for RoleProblem { file, .. } in &notices {
            tracing::info!(file = %file, "bazhen: a configuration file has a notice");
        }
        Snapshot {
            book,
            problems: found
                .into_iter()
                .map(|f| RoleProblem {
                    file: f.file,
                    problem: f.problem,
                })
                .collect(),
            notices,
            fleet,
            role,
            agent_mail,
        }
    }

    /// The roles in force: Bazhen's, each replaced whole by a user's file of its key, and the
    /// user's files of new keys. A file that doesn't parse, or that resolving refuses, gives its
    /// copy taken before in this run if there is one, and is skipped if not. With them, a notice of
    /// each line that a file taken as it is now goes without.
    fn read_roles(
        &self,
        state: &mut State,
        listed: &Result<Listing, String>,
        found: &mut Vec<Found>,
    ) -> (RoleBook, Vec<RoleProblem>) {
        let files = listed.as_ref().map_or(&[][..], |l| l.files.as_slice());
        let mut read: Vec<(String, Option<RoleFile>)> = Vec::new();
        let mut fallen: HashSet<String> = HashSet::new();
        for file in files {
            let shown = format!("{ROLES}/{file}");
            match self.read_role(file) {
                Ok(file) => read.push((shown, Some(file))),
                Err((problem, kind)) => {
                    let kept = state.roles.contains_key(&shown);
                    found.push(Found {
                        file: shown.clone(),
                        problem: if kept {
                            format!("{problem}{KEPT}")
                        } else {
                            problem
                        },
                        kind,
                    });
                    fallen.insert(shown.clone());
                    read.push((shown, None));
                }
            }
        }
        if let Err(error) = listed {
            found.push(Found {
                file: ROLES.to_owned(),
                problem: error.clone(),
                kind: "folder",
            });
        }
        loop {
            let user: Vec<UserRole> = read
                .iter()
                .filter_map(|(shown, file)| {
                    let role = if fallen.contains(shown) {
                        state.roles.get(shown).cloned()
                    } else {
                        file.as_ref().map(|file| file.role.clone())
                    }?;
                    Some(UserRole {
                        file: shown.clone(),
                        role,
                    })
                })
                .collect();
            let (book, refused) = resolve_roles(&self.builtins, &user);
            let back: Vec<&Skipped> = refused
                .iter()
                .filter(|p| !fallen.contains(&p.file) && state.roles.contains_key(&p.file))
                .collect();
            if back.is_empty() {
                let refused_files: HashSet<&str> =
                    refused.iter().map(|p| p.file.as_str()).collect();
                for taken in user
                    .iter()
                    .filter(|u| !refused_files.contains(u.file.as_str()))
                {
                    state.roles.insert(taken.file.clone(), taken.role.clone());
                }
                let notices = read
                    .iter()
                    .filter(|(shown, _)| {
                        !fallen.contains(shown) && !refused_files.contains(shown.as_str())
                    })
                    .filter_map(|(shown, file)| Some((shown, file.as_ref()?)))
                    .flat_map(|(shown, file)| {
                        file.notices.iter().map(|notice| RoleProblem {
                            file: shown.clone(),
                            problem: notice.clone(),
                        })
                    })
                    .collect();
                found.extend(refused.into_iter().map(|p| Found {
                    file: p.file,
                    problem: p.served,
                    kind: "grants",
                }));
                return (book, notices);
            }
            for p in back {
                found.push(Found {
                    file: p.file.clone(),
                    problem: format!("{}{KEPT}", p.served),
                    kind: "grants",
                });
                fallen.insert(p.file.clone());
            }
        }
    }

    /// A user's role file, by its name in the folder, or why it isn't one, and the kind of why.
    fn read_role(&self, file: &str) -> Result<RoleFile, (String, &'static str)> {
        let key = file.strip_suffix(".md").unwrap_or(file);
        let bytes = self.read_file(ROLES, file)?;
        parse_role(key, &bytes, RoleSource::User).map_err(|problem| (problem.served, "role"))
    }

    /// The prompt of `kind` in force: the user's file if it parses, else the copy taken before in
    /// this run, else Bazhen's own.
    fn read_prompt(
        &self,
        state: &mut State,
        kind: Kind,
        listed: &Result<Listing, String>,
        found: &mut Vec<Found>,
        notices: &mut Vec<RoleProblem>,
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
                    notices.push(RoleProblem {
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

    /// A file's bytes, by its folder and name, or why they can't be read, and the kind of why.
    fn read_file(&self, folder: &str, file: &str) -> Result<Vec<u8>, (String, &'static str)> {
        let dir = self.dir.as_deref().unwrap_or(Path::new("."));
        read_regular(&dir.join(folder).join(file), FILE_MAX as u64).map_err(|unread| match unread {
            Unread::NotAFile => ("it isn't a regular file".to_owned(), "not a file"),
            Unread::TooLarge { max } => (
                format!(
                    "it is over {max} bytes, longer than a {} file is",
                    if folder == ROLES { "role" } else { "prompt" }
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

/// A notice of each role file whose key Bazhen renamed: the file stands, but what Bazhen did
/// under that key, such as granting for a task's owner, it does under the new one.
fn replaced(book: &RoleBook) -> Vec<RoleProblem> {
    builtin::renames()
        .into_iter()
        .filter(|(old, _)| book.get(old).is_some())
        .map(|(old, now)| RoleProblem {
            file: format!("{ROLES}/{old}.md"),
            problem: format!(
                "Bazhen's own {old} is now {now}; this file is used as written, but an agent \
                 that owns a task grants what {now} grants: to limit that, write {ROLES}/{now}.md"
            ),
        })
        .collect()
}
