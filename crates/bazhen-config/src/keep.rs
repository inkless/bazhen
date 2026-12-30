//! Old versions of named files under the folder whose files the daemon serves: what a rule names is
//! copied beside itself once it has been quiet for a while, so a version written over can still be
//! read. Nothing else is recorded: a file whose text isn't its newest copy's has changed, also while no
//! daemon ran, and also where an older one was put back.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bazhen_fs_trust::{open_beneath, put_beneath};
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

/// How often the files are looked through.
const EVERY: Duration = Duration::from_mins(1);
/// How long a file is left alone before it is copied, so one still being written isn't.
const QUIET: Duration = Duration::from_mins(5);
/// The largest file kept, and the largest a day's file of versions grows to, in bytes.
const FILE_MAX: u64 = 1024 * 1024;
const DAY_MAX: u64 = 16 * FILE_MAX;

/// Where a copy's name holds its day.
const DATE: &str = "{date}";

/// When a file's version is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// Each version, added to its day's file.
    Changed,
    /// Each day's last version.
    Daily,
}

/// Which files' old versions are kept, where, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// The parts of the folders' pattern, then the file's name.
    folders: Vec<String>,
    name: String,
    /// The folder beside the file the copies go in, and what their names hold around the day.
    beside: PathBuf,
    around: (String, String),
    when: When,
}

fn is_plain(part: &str) -> bool {
    !part.is_empty() && !part.starts_with('.') && !part.chars().any(char::is_control)
}

impl Rule {
    /// The rule that keeps `files`, a pattern under the served folder, at `to`, beside each.
    ///
    /// # Errors
    ///
    /// Which of the two can't be used, and why.
    pub fn new(files: &str, to: &str, when: When) -> Result<Self, (&'static str, String)> {
        let mut folders: Vec<String> = files.split('/').map(str::to_owned).collect();
        let name = folders.pop().unwrap_or_default();
        if !is_plain(&name) || name.contains('*') || !folders.iter().all(|part| is_plain(part)) {
            let why = "must be folders and a file's name, such as **/notes.md: * stands for any \
                       part of a folder's name, ** for any folders, and no name starts with a dot";
            return Err(("files", why.to_owned()));
        }
        let mut beside: Vec<&str> = to.split('/').collect();
        let last = beside.pop().unwrap_or_default();
        let around = last.split_once(DATE);
        let fits = |part: &&str| is_plain(part) && !part.contains(['*', '{', '}']);
        match around {
            Some((before, after))
                if !beside.is_empty()
                    && beside.iter().all(fits)
                    && !before.starts_with('.')
                    && !format!("{before}{after}").contains(['*', '{', '}'])
                    && !format!("{before}{after}").chars().any(char::is_control) =>
            {
                let rule = Self {
                    folders,
                    name,
                    beside: beside.iter().collect(),
                    around: (before.to_owned(), after.to_owned()),
                    when,
                };
                if rule.day(&rule.name).is_some() {
                    return Err((
                        "files",
                        "must not be named as its own copies are".to_owned(),
                    ));
                }
                Ok(rule)
            }
            _ => Err((
                "to",
                "must be a folder beside the file and a name that holds {date}, such as \
                 old/{date}.md"
                    .to_owned(),
            )),
        }
    }

    /// Whether another rule's copies would go where this one's do.
    pub(crate) fn meets(&self, other: &Self) -> bool {
        (&self.beside, &self.around) == (&other.beside, &other.around)
    }

    fn names(&self, folders: &[&str], name: &str) -> bool {
        self.name == name && among(&self.folders, folders)
    }

    /// The day in `name`, if it is a copy's.
    fn day<'a>(&self, name: &'a str) -> Option<&'a str> {
        name.strip_prefix(&self.around.0)?
            .strip_suffix(&self.around.1)
            .filter(|day| day.len() == 10 && day.parse::<jiff::civil::Date>().is_ok())
    }
}

/// The file that the one at `path`, under the served folder, holds old versions of by one of
/// `rules`. It is told by where it is and what it is called, whether or not that file is still there.
pub fn copied_from(rules: &[Rule], path: &Path) -> Option<PathBuf> {
    let parts: Vec<&str> = path
        .iter()
        .map(|part| part.to_str())
        .collect::<Option<_>>()?;
    let (name, folders) = parts.split_last()?;
    rules.iter().find_map(|rule| {
        rule.day(name)?;
        let beside: Vec<&str> = rule
            .beside
            .iter()
            .filter_map(|part| part.to_str())
            .collect();
        let at = folders.strip_suffix(beside.as_slice())?;
        among(&rule.folders, at).then(|| at.iter().chain([&rule.name.as_str()]).collect())
    })
}

/// Where `rules` put the old versions of the files directly in the folder at `folder`, under the
/// served one: folders below it, each once.
pub fn copies_beside(rules: &[Rule], folder: &Path) -> BTreeSet<PathBuf> {
    let at: Vec<&str> = folder.iter().filter_map(|part| part.to_str()).collect();
    let named = rules.iter().filter(|rule| among(&rule.folders, &at));
    named.map(|rule| rule.beside.clone()).collect()
}

/// Whether the names `at`, of folders one in another, fit a pattern's `parts`: a part `**` fits any
/// number of them, none too, and in every other part each `*` stands for any text.
#[must_use]
pub fn among(parts: &[String], at: &[&str]) -> bool {
    fit(
        parts,
        at,
        |part| part == "**",
        |part, name| fits(part, name),
    )
}

/// Whether `name` fits `part`, in which each `*` stands for any text.
fn fits(part: &str, name: &str) -> bool {
    fit(
        part.as_bytes(),
        name.as_bytes(),
        |part| *part == b'*',
        PartialEq::eq,
    )
}

/// Whether `items` fit `pattern`, each part of it one item that it `takes`, but for a part that
/// `is_any`, which fits any number of them. It always answers exactly, whoever calls it, in at most as
/// many steps as the product of the two lengths, and at no limit gives up: where the search fails it
/// goes back to the last part that `is_any` alone, as what an earlier one could fit more of, that one
/// can too.
pub fn fit<P, I>(
    pattern: &[P],
    items: &[I],
    is_any: impl Fn(&P) -> bool,
    takes: impl Fn(&P, &I) -> bool,
) -> bool {
    let (mut part, mut item) = (0, 0);
    // The part after the last that fits any number, and the first item that one hasn't taken.
    let mut back = None;
    while let Some(this) = items.get(item) {
        match (pattern.get(part), back) {
            (Some(any), _) if is_any(any) => {
                part += 1;
                back = Some((part, item));
            }
            (Some(one), _) if takes(one, this) => {
                part += 1;
                item += 1;
            }
            (_, Some((after, first))) => {
                part = after;
                item = first + 1;
                back = Some((after, item));
            }
            (_, None) => return false,
        }
    }
    pattern.iter().skip(part).all(is_any)
}

/// The time and size of each file as it was last found kept: the same again, it isn't read.
type Seen = HashMap<PathBuf, (SystemTime, u64)>;

/// Looks through the files under `root` now and every minute after until `stop`, by the rules
/// `rules` answers each time, in no folder that `skips` leaves out, and says in the log what can't be
/// kept, once for as long as it lasts.
pub async fn every_minute(
    stop: CancellationToken,
    root: PathBuf,
    rules: impl Fn() -> Arc<[Rule]>,
    skips: Skips,
) {
    let mut ticks = tokio::time::interval(EVERY);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let (mut said, mut seen, mut last) = (BTreeSet::new(), Seen::new(), rules());
    while stop.run_until_cancelled(ticks.tick()).await.is_some() {
        let (root, rules, skips) = (root.clone(), rules(), skips.clone());
        if rules != last {
            seen.clear();
            last = Arc::clone(&rules);
        }
        let before = std::mem::take(&mut seen);
        let looked = tokio::task::spawn_blocking(move || {
            keep(
                &root,
                &rules,
                &skips,
                &before,
                SystemTime::now(),
                &TimeZone::system(),
            )
        });
        let Ok((problems, now_seen)) = looked.await else {
            continue;
        };
        seen = now_seen;
        for problem in problems.difference(&said) {
            tracing::warn!("bazhen: an old version isn't kept: {problem}");
        }
        said = problems;
    }
}

/// Copies each file under `root` that a rule of `rules` names, isn't as it was `before`, is quiet at
/// `now` and says something else than its newest copy, its day by `zone`: what couldn't be copied or
/// looked through, and why, and each file found kept.
fn keep(
    root: &Path,
    rules: &[Rule],
    skips: &Skips,
    before: &Seen,
    now: SystemTime,
    zone: &TimeZone,
) -> (BTreeSet<String>, Seen) {
    let (mut problems, mut seen) = (BTreeSet::new(), Seen::new());
    if rules.is_empty() {
        return (problems, seen);
    }
    // Links, folders whose name starts with a dot and those left out aren't gone into.
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        let parts: Vec<&str> = folder.iter().filter_map(|part| part.to_str()).collect();
        let entries = match fs::read_dir(root.join(&folder)) {
            Ok(entries) => entries,
            Err(err) => {
                problems.insert(format!("{}: {err}", folder.display()));
                continue;
            }
        };
        for entry in entries.flatten() {
            let (Ok(kind), Ok(name)) = (entry.file_type(), entry.file_name().into_string()) else {
                continue;
            };
            if kind.is_dir() {
                let within = folder.join(&name);
                if !name.starts_with('.') && !skips.has(&within) {
                    folders.push(within);
                }
            } else if kind.is_file() {
                let path = folder.join(&name);
                let named = rules.iter().filter(|rule| rule.names(&parts, &name));
                let copied = named
                    .map(|rule| copy(root, &folder, rule, before.get(&path), now, zone))
                    .collect::<io::Result<Vec<_>>>();
                match copied {
                    Ok(found) => {
                        if let Some(Some(found)) = found.into_iter().min() {
                            seen.insert(path, found);
                        }
                    }
                    Err(err) => {
                        problems.insert(format!("{}: {err}", path.display()));
                    }
                }
            }
        }
    }
    (problems, seen)
}

/// Copies the file `rule` names in `folder`, under `root`, if it is quiet and says something else
/// than its newest copy: its time and size once it is kept, or none while it may still be written.
fn copy(
    root: &Path,
    folder: &Path,
    rule: &Rule,
    before: Option<&(SystemTime, u64)>,
    now: SystemTime,
    zone: &TimeZone,
) -> io::Result<Option<(SystemTime, u64)>> {
    let mut file = open_beneath(root, &folder.join(&rule.name))?;
    let stamp = |file: &File| file.metadata().and_then(|m| Ok((m.modified()?, m.len())));
    let found = stamp(&file)?;
    if before == Some(&found) {
        return Ok(Some(found));
    }
    let (modified, _) = found;
    if now.duration_since(modified).is_ok_and(|age| age < QUIET) {
        return Ok(None);
    }
    let version = read(&mut file, FILE_MAX)?;
    if stamp(&file)? != found {
        return Ok(None);
    }
    let zoned = |at: SystemTime| -> io::Result<Zoned> {
        let at = Timestamp::try_from(at).map_err(io::Error::other)?;
        Ok(at.to_zoned(zone.clone()))
    };
    let text = |at: &Zoned| match rule.when {
        When::Daily => version.clone(),
        When::Changed => section(at, &version),
    };
    let beside = folder.join(&rule.beside);
    let newest = newest(root, &beside, rule)?;
    if let Some((at, name)) = &newest {
        let kept = read(&mut open_beneath(root, &beside.join(name))?, DAY_MAX)?;
        let last = text(&zoned(*at)?);
        let same = match rule.when {
            When::Daily => kept == last,
            When::Changed => kept.ends_with(&last),
        };
        if same {
            return Ok(Some(found));
        }
    }
    // An older file put back is a version of now, or its copy wouldn't be the newest. So is one
    // whose time is still to come.
    let after = newest.is_none_or(|(at, _)| at < modified);
    let at = if after && modified <= now {
        modified
    } else {
        now
    };
    let day = zoned(at)?;
    let name = format!("{}{}{}", rule.around.0, day.date(), rule.around.1);
    let mut kept = match open_beneath(root, &beside.join(&name)) {
        Ok(mut kept) if rule.when == When::Changed => read(&mut kept, DAY_MAX)?,
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => Vec::new(),
    };
    kept.extend(text(&day));
    // One over it couldn't be read as the newest copy, and nothing would be kept on later days.
    within(kept.len(), DAY_MAX)?;
    put_beneath(root, &beside.join(&name), &kept, at)?;
    Ok(Some(found))
}

/// A version as its day's file holds it: under the time `at`, to the second.
fn section(at: &Zoned, version: &[u8]) -> Vec<u8> {
    let mut section = at
        .strftime("===== %Y-%m-%d %H:%M:%S =====\n")
        .to_string()
        .into_bytes();
    section.extend(version);
    section.extend(b"\n\n");
    section
}

/// The time and name of the newest of `rule`'s copies in the folder `beside`, under `root`.
fn newest(root: &Path, beside: &Path, rule: &Rule) -> io::Result<Option<(SystemTime, String)>> {
    match open_beneath(root, beside) {
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    }
    let mut newest = None;
    for entry in fs::read_dir(root.join(beside))? {
        let entry = entry?;
        if let Ok(name) = entry.file_name().into_string()
            && rule.day(&name).is_some()
        {
            newest = newest.max(Some((entry.metadata()?.modified()?, name)));
        }
    }
    Ok(newest)
}

/// What `file` holds, refused where that is over `max` bytes.
fn read(file: &mut File, max: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    within(bytes.len(), max)?;
    Ok(bytes)
}

/// Refuses `len` bytes where that is over `max`.
fn within(len: usize, max: u64) -> io::Result<()> {
    if u64::try_from(len).is_ok_and(|len| len > max) {
        return Err(io::Error::other(format!("it is over {max} bytes")));
    }
    Ok(())
}

/// Which folders are left out (`Layer::skips`), each told by its path below the folder served.
#[derive(Clone)]
pub struct Skips(Arc<dyn Fn(&Path) -> bool + Send + Sync>);

impl Skips {
    /// Those that `skips` says so of. It is asked of each folder a list comes by.
    pub fn new(skips: impl Fn(&Path) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(skips))
    }

    pub fn has(&self, folder: &Path) -> bool {
        (self.0)(folder)
    }
}

/// None.
impl Default for Skips {
    fn default() -> Self {
        Self::new(|_| false)
    }
}

impl std::fmt::Debug for Skips {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Skips").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::testing::{TempDir, paused};

    /// 2026-12-24 10:00:00, in UTC.
    const TEN: u64 = 1_798_106_400;
    const MINUTE: u64 = 60;
    const DAY: u64 = 24 * 60 * MINUTE;

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn rule(when: When) -> Rule {
        Rule::new("**/notes.md", "old/{date}.md", when).unwrap()
    }

    /// What a pattern's search was before it was bounded, whose answers it still gives.
    mod unbounded {
        pub(super) fn among(parts: &[String], at: &[&str]) -> bool {
            match (parts.split_first(), at.split_first()) {
                (None, None) => true,
                (Some((part, rest)), _) if part == "**" => {
                    among(rest, at)
                        || at
                            .split_first()
                            .is_some_and(|(_, below)| among(parts, below))
                }
                (Some((part, rest)), Some((name, below))) => fits(part, name) && among(rest, below),
                _ => false,
            }
        }

        fn fits(part: &str, name: &str) -> bool {
            match part.split_once('*') {
                None => part == name,
                Some((before, after)) => name.strip_prefix(before).is_some_and(|rest| {
                    (0..=rest.len())
                        .filter_map(|i| rest.get(i..))
                        .any(|rest| fits(after, rest))
                }),
            }
        }
    }

    fn fit_of(pattern: &str, place: &str) -> bool {
        let parts: Vec<_> = pattern.split('/').map(str::to_owned).collect();
        among(&parts, &place.split('/').collect::<Vec<_>>())
    }

    #[test]
    fn a_long_place_is_held_to_a_pattern_of_many_wildcards_in_bounded_time() {
        let folders = "a/".repeat(500);
        let name = "a".repeat(1_000);
        for (pattern, place) in [
            (format!("{}b", "**/a/".repeat(200)), &folders),
            (format!("{}b", "*a".repeat(499)), &name),
        ] {
            let began = std::time::Instant::now();
            assert!(!fit_of(&pattern, place));
            assert!(fit_of(&pattern, &format!("{place}b")));
            assert!(began.elapsed() < Duration::from_secs(5));
        }
    }

    proptest::proptest! {
        #[test]
        fn a_bounded_search_answers_as_the_unbounded_one_did(
            pattern in "([ab/\u{e9}]|[*]|/[*][*]/){0,8}",
            place in "[ab/\u{e9}]{0,8}",
        ) {
            let parts: Vec<_> = pattern.split('/').map(str::to_owned).collect();
            let at: Vec<_> = place.split('/').collect();
            proptest::prop_assert_eq!(among(&parts, &at), unbounded::among(&parts, &at));
        }
    }

    #[test]
    fn tells_which_file_a_copy_is_of_by_its_place_and_its_day() {
        let rules = [
            Rule::new("**/notes.md", "old/{date}.md", When::Daily).unwrap(),
            Rule::new("a/*/log.md", "past/logs/log-{date}.md", When::Changed).unwrap(),
        ];
        let of = |path: &str| copied_from(&rules, Path::new(path));
        for (copy, file) in [
            ("old/2026-12-24.md", "notes.md"),
            ("a/b/old/2026-12-24.md", "a/b/notes.md"),
            ("a/b/past/logs/log-2026-12-24.md", "a/b/log.md"),
        ] {
            assert_eq!(of(copy), Some(PathBuf::from(file)), "{copy}");
        }
        for other in [
            "2026-12-24.md",
            "old/notes.md",
            "old/2026-13-40.md",
            "old/2026-12-24.txt",
            "old/within/2026-12-24.md",
            "logs/log-2026-12-24.md",
            "b/c/past/logs/log-2026-12-24.md",
            "",
        ] {
            assert_eq!(of(other), None, "{other}");
        }
    }

    /// A folder whose files are kept by one rule, with what the last look found.
    struct Served {
        dir: TempDir,
        rule: Rule,
        skips: Skips,
        seen: Seen,
    }

    impl Served {
        fn new(when: When) -> Self {
            Self {
                dir: TempDir::new("keep"),
                rule: rule(when),
                skips: Skips::default(),
                seen: Seen::new(),
            }
        }

        fn path(&self, path: &str) -> PathBuf {
            self.dir.path().join(path)
        }

        fn write(&self, path: &str, text: &str, modified: u64) {
            let path = self.path(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(at(modified))
                .unwrap();
        }

        /// Looks through the files at `now`: what couldn't be kept.
        fn look(&mut self, now: u64) -> Vec<String> {
            let rules = std::slice::from_ref(&self.rule);
            let (problems, seen) = keep(
                self.dir.path(),
                rules,
                &self.skips,
                &self.seen,
                at(now),
                &TimeZone::UTC,
            );
            self.seen = seen;
            problems.into_iter().collect()
        }

        /// The copies in the folder `beside`, each by its name.
        fn copies(&self, beside: &str) -> Vec<(String, String)> {
            let Ok(entries) = fs::read_dir(self.path(beside)) else {
                return Vec::new();
            };
            let mut copies: Vec<_> = entries
                .map(|entry| {
                    let entry = entry.unwrap();
                    let text = fs::read_to_string(entry.path()).unwrap();
                    (entry.file_name().into_string().unwrap(), text)
                })
                .collect();
            copies.sort();
            copies
        }
    }

    fn copy_of(day: &str, text: &str) -> (String, String) {
        (format!("{day}.md"), text.to_owned())
    }

    #[test]
    fn names_a_file_by_its_folders_and_its_whole_name() {
        let named = |files: &str, path: &str| {
            let mut folders: Vec<&str> = path.split('/').collect();
            let name = folders.pop().unwrap();
            Rule::new(files, "old/{date}.md", When::Changed)
                .unwrap()
                .names(&folders, name)
        };
        let cases = [
            ("**/a.md", "a.md", true),
            ("**/a.md", "x/y/a.md", true),
            ("**/a.md", "x/ba.md", false),
            ("a.md", "x/a.md", false),
            ("p/*/a.md", "p/x/a.md", true),
            ("p/*/a.md", "p/a.md", false),
            ("p/*/a.md", "p/x/y/a.md", false),
            ("p/x*z/a.md", "p/xyyz/a.md", true),
            ("p/x*z/a.md", "p/xyy/a.md", false),
            ("p/**/l/*/a.md", "p/x/y/l/z/a.md", true),
            ("p/**/l/*/a.md", "p/x/y/z/a.md", false),
        ];
        assert_eq!(
            cases.map(|(files, path, _)| named(files, path)),
            cases.map(|(.., is)| is)
        );
    }

    #[test]
    fn refuses_a_rule_whose_files_or_copies_could_be_anywhere_or_mix() {
        let refused = |files, to| {
            Rule::new(files, to, When::Changed)
                .map_err(|(key, _)| key)
                .err()
        };
        let old = "old/{date}.md";
        for files in [
            "",
            "/a.md",
            "../a.md",
            "x/../a.md",
            "**/*.md",
            "x//a.md",
            ".git/a.md",
            "a/",
        ] {
            assert_eq!(refused(files, old), Some("files"), "{files}");
        }
        for to in [
            "",
            "{date}.md",
            "old/a.md",
            "/old/{date}",
            "../{date}",
            "o/../{date}",
            "*/{date}",
            "{date}/a.md",
            "old/{date}{date}",
            "old/.{date}",
            "old/{date}/",
        ] {
            assert_eq!(refused("a.md", to), Some("to"), "{to}");
        }
        assert_eq!(refused("**/2026-12-24.md", old), Some("files"));
        assert_eq!(refused("**/a.md", old), None);
    }

    #[test]
    fn still_holds_the_long_version_of_a_file_cut_short_on_the_day_it_grew() {
        let mut served = Served::new(When::Changed);
        for (text, time) in [("one\n", 0), ("one\ntwo\n", 10), ("two\n", 20)] {
            served.write("p/notes.md", text, TEN + time * MINUTE);
            assert_eq!(served.look(TEN + (time + 6) * MINUTE), Vec::<String>::new());
        }
        let all = "===== 2026-12-24 10:00:00 =====\none\n\n\n\
                   ===== 2026-12-24 10:10:00 =====\none\ntwo\n\n\n\
                   ===== 2026-12-24 10:20:00 =====\ntwo\n\n\n";
        assert_eq!(served.copies("p/old"), [copy_of("2026-12-24", all)]);
    }

    #[test]
    fn keeps_only_each_day_s_last_version_where_the_rule_is_daily() {
        let mut served = Served::new(When::Daily);
        for (text, time) in [("a", 0), ("b", 10 * MINUTE), ("c", DAY)] {
            served.write("notes.md", text, TEN + time);
            served.look(TEN + time + 6 * MINUTE);
        }
        assert_eq!(
            served.copies("old"),
            [copy_of("2026-12-24", "b"), copy_of("2026-12-25", "c")]
        );
    }

    #[test]
    fn leaves_a_file_alone_until_it_was_quiet_for_five_minutes() {
        let mut served = Served::new(When::Daily);
        served.write("notes.md", "a", TEN);
        let kept = [5 * MINUTE - 1, 5 * MINUTE].map(|after| {
            served.look(TEN + after);
            served.copies("old").len()
        });
        assert_eq!(kept, [0, 1]);
    }

    #[test]
    fn keeps_an_older_file_put_back_as_a_version_of_now_and_nothing_twice_after_a_restart() {
        for when in [When::Changed, When::Daily] {
            let mut served = Served::new(when);
            served.write("notes.md", "new", TEN);
            served.look(TEN + 6 * MINUTE);
            served.write("notes.md", "older", TEN - 3 * DAY);
            served.look(TEN + 10 * MINUTE);
            let kept = served.copies("old");
            assert_eq!(kept.len(), 1, "{when:?}");
            assert_eq!(kept[0].0, "2026-12-24.md");
            assert!(kept[0].1.contains("older"), "{kept:?}");
            for later in [11, 12] {
                served.seen.clear();
                served.look(TEN + later * MINUTE);
            }
            assert_eq!(served.copies("old"), kept, "{when:?}");
        }
    }

    #[test]
    fn follows_no_link_to_a_file_or_a_folder_or_where_the_copies_go() {
        use std::os::unix::fs::symlink;
        let beyond = TempDir::new("beyond");
        fs::write(beyond.path().join("notes.md"), "beyond").unwrap();
        let mut served = Served::new(When::Daily);
        served.write("p/notes.md", "a", TEN);
        symlink(beyond.path(), served.path("p/old")).unwrap();
        symlink(beyond.path(), served.path("linked")).unwrap();
        fs::create_dir(served.path("q")).unwrap();
        symlink(beyond.path().join("notes.md"), served.path("q/notes.md")).unwrap();
        let said = served.look(TEN + 6 * MINUTE);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("p/notes.md: "), "{said:?}");
        assert_eq!(fs::read_dir(beyond.path()).unwrap().count(), 1);
        assert_eq!(served.copies("q/old"), []);
    }

    #[test]
    fn keeps_nothing_in_a_folder_left_out_or_below_it() {
        let mut served = Served::new(When::Daily);
        served.skips = Skips::new(|folder| folder == Path::new("a/heap"));
        for folder in ["a", "a/heap", "a/heap/b", "heap"] {
            served.write(&format!("{folder}/notes.md"), "a", TEN);
        }
        assert_eq!(served.look(TEN + 10 * MINUTE), Vec::<String>::new());
        let kept = ["a", "a/heap", "a/heap/b", "heap"]
            .map(|folder| served.copies(&format!("{folder}/old")).len());
        assert_eq!(kept, [1, 0, 0, 1]);
    }

    #[test]
    fn says_a_file_is_too_large_to_keep_and_keeps_the_others() {
        let mut served = Served::new(When::Daily);
        let most = usize::try_from(FILE_MAX).unwrap();
        served.write("large/notes.md", &"a".repeat(most + 1), TEN);
        served.write("most/notes.md", &"a".repeat(most), TEN);
        let said = served.look(TEN + 6 * MINUTE);
        assert_eq!(said, ["large/notes.md: it is over 1048576 bytes"]);
        assert_eq!(
            [
                served.copies("large/old").len(),
                served.copies("most/old").len()
            ],
            [0, 1]
        );
    }

    #[test]
    fn keeps_no_version_its_day_s_file_has_no_room_for_and_the_next_day_s_again() {
        let mut served = Served::new(When::Changed);
        let full = "a".repeat(usize::try_from(DAY_MAX).unwrap());
        served.write("old/2026-12-24.md", &full, TEN);
        served.write("notes.md", "b", TEN + MINUTE);
        let said = served.look(TEN + 10 * MINUTE);
        assert_eq!(said, ["notes.md: it is over 16777216 bytes"]);
        served.write("notes.md", "c", TEN + DAY);
        assert_eq!(served.look(TEN + DAY + 10 * MINUTE), Vec::<String>::new());
        let kept = served.copies("old");
        let names: Vec<_> = kept.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["2026-12-24.md", "2026-12-25.md"]);
        assert!(kept[0].1 == full, "the full day's file changed");
    }

    #[test]
    fn looks_at_once_and_each_minute_by_the_rules_of_then_until_stopped() {
        let served = Served::new(When::Daily);
        served.write("notes.md", "a", TEN - 3650 * DAY);
        let rules = Arc::new(Mutex::new(Arc::from([rule(When::Daily)])));
        let (now, stop) = (Arc::clone(&rules), CancellationToken::new());
        let kept = paused().block_on(async {
            let looking = every_minute(
                stop.clone(),
                served.dir.path().to_owned(),
                move || Arc::clone(&now.lock().unwrap()),
                Skips::default(),
            );
            let mut looking = std::pin::pin!(looking);
            let mut kept = Vec::new();
            for wait in [EVERY / 2, EVERY] {
                tokio::select! {
                    () = &mut looking => panic!("stopped unasked"),
                    () = tokio::time::sleep(wait) => {}
                }
                kept.push(["old", "other"].map(|beside| served.copies(beside).len()));
                let other = Rule::new("notes.md", "other/{date}.md", When::Daily).unwrap();
                *rules.lock().unwrap() = Arc::from([other]);
            }
            stop.cancel();
            looking.await;
            kept
        });
        assert_eq!(kept, [[1, 0], [1, 1]]);
    }
}
