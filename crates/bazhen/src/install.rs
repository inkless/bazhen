//! `bazhen install`: the Bazhen this `bazhen` is of puts itself where the person's own is kept, with
//! the command in their terminals. Nothing is downloaded, and no running Bazhen is touched.

use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use bazhen_client::layout::{Layout, broken, program};
use bazhen_install::command::{Name, Reached, link, name_of, reached};
use bazhen_install::lasting::lasting;
use bazhen_install::places::Places;
use bazhen_install::put::{Install, Put};
use bazhen_install::who;
use bazhen_protocol::agents::CallerResponse;
use bazhen_protocol::daemon::{AppInstall, DaemonStarted, InstalledBy};
use bazhen_protocol::latest::Released;

use crate::Exit;
use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::daemon_verbs::DAEMON_BIN;
use crate::fmt::printable;
use crate::out::Out;

pub(crate) const INSTALL_USAGE: &str = "usage: bazhen install [--no-command] [--json]
install puts this Bazhen, from wherever it was unpacked, into ~/.local/share/bazhen-versions, and a link
to it at ~/.local/bin/bazhen, so that your terminals find the command: --no-command leaves that out, and
so does anything else that has the name. The version that was there before is kept beside it. It needs
no password, downloads nothing and stops nothing. --json is for a script: { version, folder }, in one
line. Only a person can run it, not an agent.";

const ONLY_THE_PERSON: &str = "Only the person can do that: ask them.";
const ARE_YOU: &str = "Are you the person? Type it in a terminal of your own.";
pub(crate) const UNCHANGED: &str = "Nothing was changed.";

/// Runs it for the person whose home folder is `home`, as the version `version`.
pub(crate) fn run(
    v: &Parsed,
    version: &str,
    home: &Path,
    daemon: &Daemon,
    out: &mut Out,
) -> Result<Exit, Failed> {
    if let Some(refusal) = refused(daemon)? {
        out.err(&refusal);
        return Ok(Exit::Failed);
    }
    let places = Places::of_home(home);
    match done(&places, home, version, !v.has("no-command")) {
        Err(why) => {
            out.err(&printable_lines(&why));
            Ok(Exit::Failed)
        }
        Ok(_) if v.has("json") => {
            let folder = places.root.join(version).to_string_lossy().into_owned();
            let version = version.to_owned();
            let said = serde_json::to_string(&AppInstall { version, folder });
            out.line(&said.unwrap_or_default());
            Ok(Exit::Done)
        }
        Ok(put) => {
            let told = Told {
                places: &places,
                home,
                version,
            };
            for line in told.lines(put, v.has("no-command"), daemon) {
                out.line(&printable(&line));
            }
            Ok(Exit::Done)
        }
    }
}

/// Why whoever asks may not: an agent, by its environment or by the Bazhen that runs. With none
/// running the environment is all there is.
pub(crate) fn refused(daemon: &Daemon) -> Result<Option<String>, Failed> {
    let of_bazhens = daemon.may_be_for_an_agent()
        || match daemon.get::<CallerResponse>("/v1/caller", CALL) {
            Ok(caller) => caller.agent_id.is_some(),
            Err(Failed::NotRunning) => false,
            Err(why) => return Err(why),
        };
    if of_bazhens {
        return Ok(Some(ONLY_THE_PERSON.to_owned()));
    }
    let is_set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let marked = bazhen_client::is_an_agents(is_set);
    Ok(marked.then(|| format!("{ONLY_THE_PERSON}\n{ARE_YOU}")))
}

/// Puts the Bazhen this program is of at `places` as `version`, or says why not.
fn done(places: &Places, home: &Path, version: &str, linked: bool) -> Result<Put, String> {
    let program = program().map_err(|why| format!("this program can't be found: {why}"))?;
    let layout = Layout::of(&program);
    let Some(installed) = who::installed(&layout) else {
        return Err(format!(
            "This Bazhen is built from a checkout, in {}, and runs from there. {UNCHANGED}",
            layout.folder().display()
        ));
    };
    if let Some(by) = installed.by.and_then(keeper) {
        return Err(format!(
            "{by} installed this Bazhen and keeps it. {UNCHANGED}"
        ));
    }
    if !home.is_absolute() {
        return Err(format!("HOME names no folder. {UNCHANGED}"));
    }
    if let Some(why) = is_anothers(home) {
        return Err(why);
    }
    let said = |why: bazhen_install::Failed| why.to_string();
    let install = Install::begin(places).map_err(said)?;
    if let Some(newer) = newer_in_use(places, version)
        && install.is_whole(&newer)
    {
        return Err(format!("{newer} is here, which is newer. {UNCHANGED}"));
    }
    let own = places.root.join(version);
    let is_there = own.canonicalize().is_ok_and(|own| own == layout.folder());
    // From itself nothing can be mended, and what is wrong would be taken for right.
    if is_there && !install.is_whole(version) {
        let what = format!("a file in {} is missing or was changed", own.display());
        return Err(broken(&what, bazhen_client::layout::Reader::Person));
    }
    let put = install.put(layout.folder(), version).map_err(said)?;
    install.turn(version).map_err(said)?;
    install.clear();
    if linked {
        link(places).map_err(said)?;
    }
    Ok(put)
}

/// Why root may write nothing in `folder`, which is another account's: what it wrote there would be root's.
pub(crate) fn is_anothers(folder: &Path) -> Option<String> {
    let is_root = rustix::process::geteuid().is_root();
    let is_anothers = is_root && fs::metadata(folder).is_ok_and(|folder| folder.uid() != 0);
    is_anothers.then(|| {
        format!(
            "{} is another account's. Run this as that account, without sudo. {UNCHANGED}",
            folder.display()
        )
    })
}

/// Who keeps an install up to date that isn't Bazhen's own.
pub(crate) fn keeper(by: InstalledBy) -> Option<&'static str> {
    match by {
        InstalledBy::Homebrew => Some("Homebrew"),
        InstalledBy::Npm => Some("npm"),
        InstalledBy::Cargo => Some("Cargo"),
        InstalledBy::Bazhen | InstalledBy::Archive => None,
    }
}

/// The version in use, where both it and `version` are released and it is the newer.
fn newer_in_use(places: &Places, version: &str) -> Option<String> {
    let in_use = places.version_in_use()?;
    (Released::parse(&in_use)? > Released::parse(version)?).then_some(in_use)
}

/// `text` with each of its lines fit for a terminal.
fn printable_lines(text: &str) -> String {
    let lines: Vec<_> = text.lines().map(printable).collect();
    lines.join("\n")
}

/// What a person is told of an install that went well.
struct Told<'a> {
    places: &'a Places,
    home: &'a Path,
    version: &'a str,
}

impl Told<'_> {
    fn lines(&self, put: Put, without_command: bool, daemon: &Daemon) -> Vec<String> {
        let version = self.version;
        let root = self.short(&self.places.root);
        let folder = self.short(self.places.command.parent().unwrap_or(self.home));
        let name = name_of(self.places);
        let leads = name == Name::Ours && !without_command;
        let mut lines = vec![match put {
            Put::Same => format!("{version} is here already."),
            Put::Mended => format!("{version} was damaged and is put right."),
            Put::New if leads => {
                format!("Bazhen {version} is in {root}, and `bazhen` in {folder} leads to it.")
            }
            Put::New => format!("Bazhen {version} is in {root}."),
        }];
        let mut command = self.short(&self.places.in_use("bazhen"));
        match name {
            Name::Taken(to) if !without_command => {
                let to = to.map(|to| format!(", which leads to {}", self.short(&to)));
                lines.push(format!(
                    "`bazhen` in {folder} is another one{}. It stays.",
                    to.unwrap_or_default()
                ));
            }
            Name::Ours if !without_command => {
                match reached(self.places, std::env::var_os("PATH").as_deref()) {
                    Reached::Ours => "bazhen".clone_into(&mut command),
                    Reached::Another(first) => lines.push(format!(
                        "Your terminals run another `bazhen`, {}: it comes first on your PATH.",
                        self.short(&first)
                    )),
                    Reached::Nothing => {
                        lines.push(format!(
                            "{folder} isn't on your PATH. To put it there, add this line to your \
                             shell's startup file:"
                        ));
                        lines.push(format!("  {}", path_line()));
                    }
                }
            }
            _ => {}
        }
        lines.extend(self.next(&command, daemon));
        lines
    }

    /// How to have this version run, by the name `command`; nothing where it does.
    fn next(&self, command: &str, daemon: &Daemon) -> Option<String> {
        match daemon.version() {
            Ok(running) if running == self.version => None,
            Ok(running) => {
                let how = if self.is_of_this_install(daemon) {
                    format!("{command} restart")
                } else {
                    format!("{command} stop, then {command} start")
                };
                Some(format!(
                    "{running} still runs. To start {} in its place: {how}",
                    self.version
                ))
            }
            Err(Failed::NotRunning) => Some(format!("To start it: {command} start")),
            Err(_) => None,
        }
    }

    /// Whether the Bazhen that runs was started from here, so that `restart` takes this version up. One
    /// older than `restart` doesn't say.
    fn is_of_this_install(&self, daemon: &Daemon) -> bool {
        let own = self.places.in_use(DAEMON_BIN).canonicalize();
        let started = daemon.get::<DaemonStarted>("/v1/daemon/started", CALL);
        own.is_ok_and(|own| {
            started.is_ok_and(|started| {
                started
                    .program
                    .is_some_and(|its| lasting(&own) == Path::new(&its))
            })
        })
    }

    /// `path` as a person writes it, `~` for their home folder.
    fn short(&self, path: &Path) -> String {
        path.strip_prefix(self.home).map_or_else(
            |_| path.display().to_string(),
            |rest| format!("~/{}", rest.display()),
        )
    }
}

/// The line that puts the command's folder on the `PATH`, as the person's shell reads it.
fn path_line() -> &'static str {
    let shell = std::env::var_os("SHELL").unwrap_or_default();
    if Path::new(&shell).file_name() == Some("fish".as_ref()) {
        "fish_add_path ~/.local/bin"
    } else {
        "export PATH=\"$HOME/.local/bin:$PATH\""
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::testing::Dir;

    #[test]
    fn only_a_released_version_is_newer_than_a_released_one() {
        let dir = Dir::new("newer");
        let places = Places::of_home(&dir.0);
        fs::create_dir_all(&places.root).unwrap();
        let newer = |in_use: &str, version: &str| {
            let link = places.root.join("current");
            let _ = fs::remove_file(&link);
            symlink(in_use, &link).unwrap();
            newer_in_use(&places, version).is_some()
        };
        assert!(newer("0.3.0", "0.2.0") && newer("0.3.0", "0.3.0-beta.1"));
        assert!(!newer("0.2.0", "0.2.0") && !newer("0.2.0", "0.10.0"));
        assert!(!newer("0.3.0", "0.2.0-dev+52b92b426") && !newer("0.3.0-dev", "0.2.0"));
    }
}
