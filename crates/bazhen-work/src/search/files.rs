//! The search itself: the folders there are, each file of them read once, and what they have put in
//! order.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use bazhen_daemon::layer::{Extent, FileReader, Folders, Words};
use bazhen_protocol::folders::FolderFile;
use bazhen_protocol::ids::kind;
use bazhen_protocol::short_ids::{Named, ShortId};
use bazhen_work_config::Snapshot;

use super::names;
use super::page::Form;
use super::place::plain;
use super::rank::{Place, Seen, seen};
use super::store::{Known, Task};
use super::words::{folded, shortened};
use super::{
    After, Bounds, FileKind, SEARCH_FILES_SHOWN, SEARCH_LINE_MAX_CHARS, SEARCH_PAGE, Search,
    SearchCounts, SearchElsewhere, SearchFile, SearchHit, SearchPart, SearchResult, Wanted,
};
use crate::notebook::{TOLD, below_project, in_task, whole};
use crate::notebook_file::Projects;

/// A task or a folder, with the files of it that are looked in.
pub(super) struct Thing {
    pub task: Option<Task>,
    pub project: Option<String>,
    below: String,
    /// The path of its folder in the notebook; empty for a task with none.
    pub dir: PathBuf,
    pub files: Vec<Listed>,
}

pub(super) struct Listed {
    pub file: FolderFile,
    /// Its path in the notebook.
    pub at: PathBuf,
    pub form: Form,
}

impl Listed {
    /// As an answer has it, calling itself what it `says`.
    pub(super) fn shown(&self, says: Option<String>) -> SearchFile {
        SearchFile {
            path: self.file.path.clone(),
            address: self.file.address.clone(),
            modified_at: self.file.modified_at.clone(),
            kept: self.file.kept,
            says,
        }
    }
}

/// What is read for the words: a task's brief, or a file, each by its place in the lists.
#[derive(Clone, Copy)]
enum Job {
    Brief(usize),
    File(usize, usize),
}

/// What of a thing has the words: its task's brief, or a file by its place in the list.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Spot {
    Brief,
    File(usize),
}

/// Where the words were seen, in which thing and what of it.
struct Sight {
    thing: usize,
    spot: Spot,
    seen: Seen,
}

/// A thing found.
struct Found {
    place: Place,
    thing: usize,
    hit: Option<(Spot, Seen)>,
    places: u64,
    pages: u64,
}

impl FileKind {
    pub(super) fn has(self, form: Form) -> bool {
        self == match form {
            Form::Web => Self::Web,
            Form::Picture => Self::Picture,
            Form::Notes | Form::Plain | Form::Other => Self::Text,
        }
    }
}

/// What is `wanted` of the notebook and of the tasks `known`, read within `bounds` for as long as
/// `goes_on` says so.
///
/// # Errors
///
/// The disk's own, but for one file's: that one is left out.
pub(super) fn found(
    folders: &Folders,
    now: &Snapshot,
    known: Known,
    wanted: &Wanted,
    bounds: Bounds,
    goes_on: &(dyn Fn() -> bool + Sync),
) -> std::io::Result<Search> {
    // With nothing typed it is a list of what is new, for which one of a folder's files is enough.
    let extent = if wanted.is_empty() {
        Extent::of(bounds.listed)
    } else {
        Extent::whole(bounds.listed)
    };
    let listed =
        folders.everything_within(extent, |dir| whole(now, &known.set, dir), &TOLD, goes_on)?;
    let more = listed.more || listed.folders.iter().any(|(_, files)| files.more);
    let mut out_of_time = more && !goes_on();
    let Known {
        tasks, projects, ..
    } = known;
    let mut things = things(listed.folders, tasks, &projects);
    let Called {
        mut names,
        likes,
        is_cut,
    } = called(&things, &projects, wanted, goes_on);
    out_of_time |= is_cut;
    things.retain_mut(|thing| thing.narrow(wanted));
    let reader = folders.reader()?;
    let (mut found, left_out) = if wanted.is_of_names() {
        (Vec::new(), 0)
    } else if wanted.is_empty() {
        (all(&things, wanted), 0)
    } else {
        let looked = sights(&things, wanted, reader.as_ref(), bounds, goes_on);
        out_of_time |= looked.unread > 0;
        let left_out = looked.unread + looked.closed;
        (ranked(&things, wanted, looked.sights), left_out)
    };
    // Out of time, it isn't known that nothing has the words.
    let is_like = !likes.is_empty() && found.is_empty() && !out_of_time;
    found.sort_unstable_by(|a, b| a.place.cmp(&b.place));
    // What is only like the words is no reason to look in another project for them.
    let elsewhere = elsewhere(&things, wanted, &names, &found);
    if is_like {
        names.extend(likes);
    }
    names.retain(|row| wanted.is_in(row.shown.project.as_deref()));
    found.retain(|found| {
        let thing = things.get(found.thing);
        thing.is_some_and(|thing| wanted.is_in(thing.project.as_deref()))
    });
    let name_count = u64::try_from(names.len()).unwrap_or(u64::MAX);
    if wanted.called.is_none() && !wanted.is_empty() {
        names::gather(&mut names);
    }
    let mut counts = SearchCounts::default();
    for found in &found {
        *counts.of(found.place.part) += 1;
    }
    let (after_name, after_text) = match &wanted.after {
        Some(After::Name(rank)) => (Some(rank), None),
        Some(After::Text(place)) => (None, Some(place)),
        None => (None, None),
    };
    let names_next = if after_text.is_some() {
        names.clear();
        None
    } else {
        page_of(&mut names, |row| &row.rank, after_name, After::Name)?
    };
    let next = page_of(&mut found, |found| &found.place, after_text, After::Text)?;
    let titles = titles(&things, &found, reader.as_ref(), bounds, goes_on);
    let results = (found.into_iter())
        .filter_map(|found| Some(shown(things.get(found.thing)?, found, wanted, &titles)))
        .collect();
    Ok(Search {
        names: names.into_iter().map(|row| row.shown).collect(),
        name_count,
        names_next,
        results,
        counts,
        elsewhere,
        left_out,
        more,
        out_of_time,
        next,
    })
}

#[derive(Default)]
struct Called {
    names: Vec<names::Row>,
    /// What is called much like it, where nothing is called so but across its words.
    likes: Vec<names::Row>,
    /// Whether it was told to stop before it had asked of every name.
    is_cut: bool,
}

/// What is called as `wanted` says, of as many names as are come to while `goes_on`.
fn called(
    things: &[Thing],
    projects: &Projects,
    wanted: &Wanted,
    goes_on: &dyn Fn() -> bool,
) -> Called {
    if wanted.is_empty() && !wanted.files {
        return Called::default();
    }
    let (names, is_cut) = names::rows(things, projects, wanted, false, goes_on);
    if is_cut || !names.iter().all(names::Row::is_run) {
        return Called {
            names,
            is_cut,
            ..Called::default()
        };
    }
    let (mut likes, is_cut) = names::rows(things, projects, wanted, true, goes_on);
    let had: HashSet<&str> = names.iter().map(names::Row::key).collect();
    likes.retain(|like| !had.contains(like.key()));
    Called {
        names,
        likes,
        is_cut,
    }
}

/// Leaves in `all`, which are in the order of their `place`s, one page of those `after` that one, and
/// answers from where the next goes on, as `next` writes it.
fn page_of<T, P: Ord + Clone>(
    all: &mut Vec<T>,
    place: impl Fn(&T) -> &P,
    after: Option<&P>,
    next: impl Fn(P) -> After,
) -> std::io::Result<Option<String>> {
    if let Some(after) = after {
        all.retain(|one| place(one) > after);
    }
    let last = (all.len() > SEARCH_PAGE)
        .then(|| all.get(SEARCH_PAGE - 1))
        .flatten()
        .map(|last| serde_json::to_string(&next(place(last).clone())))
        .transpose()?;
    all.truncate(SEARCH_PAGE);
    Ok(last)
}

impl SearchCounts {
    const fn of(&mut self, part: SearchPart) -> &mut u64 {
        match part {
            SearchPart::Heading => &mut self.heading,
            SearchPart::Text => &mut self.text,
            SearchPart::Apart => &mut self.apart,
        }
    }
}

/// Each task and each folder of none, those with files first, in the order the folders were listed.
pub(super) fn things(
    folders: Vec<(PathBuf, bazhen_protocol::folders::FolderFiles)>,
    tasks: Vec<Task>,
    projects: &Projects,
) -> Vec<Thing> {
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for (at, task) in tasks.iter().enumerate() {
        by_name.insert(Named::<kind::Task>::Long(task.id.clone()).to_string(), at);
        if let Some(short) = &task.short_id {
            by_name.insert(short.to_string(), at);
        }
    }
    let mut tasks: Vec<Option<Task>> = tasks.into_iter().map(Some).collect();
    let mut things: Vec<Thing> = Vec::new();
    // Where a task's thing is, should it have a second folder.
    let mut placed: HashMap<usize, usize> = HashMap::new();
    for (dir, files) in folders {
        let files = files.files.into_iter().map(|file| Listed {
            at: dir.join(&file.path),
            form: Form::of(&file.path),
            file,
        });
        let of = in_task(&dir)
            .filter(|(_, within)| within.as_os_str().is_empty())
            .and_then(|(named, _)| by_name.get(&named.to_string()).copied());
        let first = of.and_then(|of| things.get_mut(*placed.get(&of)?));
        if let Some(thing) = first {
            thing.files.extend(files);
            continue;
        }
        let task = of.and_then(|of| {
            placed.insert(of, things.len());
            tasks.get_mut(of)?.take()
        });
        let (project, below) = below_project(&dir);
        let project = project.map(|folder| projects.get(&folder).cloned().unwrap_or(folder));
        things.push(Thing {
            project: task.as_ref().map_or(project, |task| task.project.clone()),
            task,
            below: below.to_string_lossy().into_owned(),
            files: files.collect(),
            dir,
        });
    }
    things.extend(tasks.into_iter().flatten().map(|task| Thing {
        project: task.project.clone(),
        task: Some(task),
        below: String::new(),
        dir: PathBuf::new(),
        files: Vec::new(),
    }));
    things
}

impl Thing {
    /// Leaves the files of it that are wanted, and answers whether it is.
    fn narrow(&mut self, wanted: &Wanted) -> bool {
        if (wanted.tasks || wanted.state.is_some()) && self.task.is_none() {
            return false;
        }
        let task = self.task.as_ref();
        if wanted
            .state
            .is_some_and(|state| task.is_none_or(|task| task.stands != state))
        {
            return false;
        }
        if wanted.tasks && !wanted.in_time(task.and_then(|task| task.at.as_deref())) {
            return false;
        }
        let narrows = wanted.kind.is_some() || (!wanted.tasks && wanted.is_timed());
        self.files.retain(|listed| {
            wanted.kind.is_none_or(|kind| kind.has(listed.form))
                && (wanted.tasks || wanted.in_time(Some(&listed.file.modified_at)))
        });
        !self.files.is_empty() || (self.task.is_some() && !narrows)
    }

    /// What it is called, for the words to be found in: the task's number and title, or the folder's
    /// path in its project, whose own folder goes by the project's name.
    pub(super) fn name(&self) -> String {
        if let Some(task) = &self.task {
            return task_name(task.short_id.as_ref(), &task.title);
        }
        let project = || self.project.as_deref().unwrap_or_default();
        folded(if self.below.is_empty() {
            project()
        } else {
            &self.below
        })
    }

    /// Whether `find`, folded, is its task's number or id.
    pub(super) fn is_numbered(&self, find: &str) -> bool {
        self.task.as_ref().is_some_and(|task| {
            let short = task.short_id.as_ref();
            task.id.as_str() == find
                || short.is_some_and(|short| {
                    let named = short.to_string();
                    folded(&named) == find
                        || plain(&named) == find
                        || short.number().to_string() == find
                })
        })
    }

    /// The places of the folder at `dir`, one of its: its path in the notebook, and for a task also the
    /// one it would have by its short id.
    pub(super) fn places(&self, dir: &str) -> Vec<String> {
        [dir.to_owned()]
            .into_iter()
            .chain(self.named_place(dir))
            .collect()
    }

    /// The place its folder at `dir` would have by its task's short id, should it not have that on the
    /// disk.
    pub(super) fn named_place(&self, dir: &str) -> Option<String> {
        let short = self.task.as_ref()?.short_id.as_ref()?;
        let named = format!("tasks/{short}");
        (!dir.ends_with(&named)).then_some(named)
    }

    fn key(&self) -> String {
        let task = self.task.as_ref().map(|task| task.id.as_str().to_owned());
        task.unwrap_or_else(|| self.dir.to_string_lossy().into_owned())
    }

    /// When what is at `spot` is from: when the file was written, or the brief's task made, or for no
    /// spot the newest of its files, or its task's own time. Where only tasks are wanted, always the
    /// task's.
    fn at(&self, wanted: &Wanted, spot: Option<Spot>) -> String {
        let task = self.task.as_ref();
        let own = || task.and_then(|task| task.at.clone());
        let at = match spot {
            _ if wanted.tasks => own(),
            Some(Spot::File(file)) => self
                .files
                .get(file)
                .map(|listed| listed.file.modified_at.clone()),
            Some(Spot::Brief) => task.and_then(|task| task.made_at.clone()),
            None => {
                let times = self.files.iter().map(|listed| &listed.file.modified_at);
                times.max().cloned().or_else(own)
            }
        };
        at.unwrap_or_default()
    }
}

/// Every thing that was written in, or every task where only they are wanted, the newest first.
fn all(things: &[Thing], wanted: &Wanted) -> Vec<Found> {
    let things = things.iter().enumerate();
    things
        .filter(|(_, thing)| wanted.tasks || !thing.files.is_empty())
        .map(|(at, thing)| Found {
            place: Place {
                part: SearchPart::Text,
                apart: false,
                at: thing.at(wanted, None),
                key: thing.key(),
            },
            thing: at,
            hit: None,
            places: 0,
            pages: 0,
        })
        .collect()
}

/// What came of looking for the words.
struct Looked {
    sights: Vec<Sight>,
    /// How many briefs and files weren't come to in time.
    unread: u64,
    /// How many files were too large, or closed to the daemon.
    closed: u64,
}

/// Every place that has the words.
fn sights(
    things: &[Thing],
    wanted: &Wanted,
    reader: Option<&FileReader>,
    bounds: Bounds,
    goes_on: &(dyn Fn() -> bool + Sync),
) -> Looked {
    let narrows = wanted.kind.is_some() || (!wanted.tasks && wanted.is_timed());
    let briefs = (0..things.len()).filter(|_| !narrows).map(Job::Brief);
    let files = things.iter().enumerate().flat_map(|(thing, of)| {
        let files = of.files.iter().enumerate();
        files
            .filter(|(_, listed)| listed.form.is_read())
            .map(move |(file, _)| Job::File(thing, file))
    });
    let jobs: Vec<Job> = briefs.chain(files).collect();
    let look = |job: &Job| match *job {
        Job::Brief(thing) => {
            let brief = &things.get(thing)?.task.as_ref()?.brief;
            let seen = seen(&Form::Notes.page(brief), &wanted.words)?;
            Some(Ok(Sight {
                thing,
                spot: Spot::Brief,
                seen,
            }))
        }
        Job::File(thing, file) => {
            let listed = things.get(thing)?.files.get(file)?;
            let text = match reader?.words(&listed.at, bounds.file) {
                Ok(Words::Text(text)) => text,
                Ok(Words::Other) => return None,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
                Ok(Words::TooLarge) | Err(_) => return Some(Err(())),
            };
            if !listed.form.may_have(&text, &wanted.words) {
                return None;
            }
            let seen = seen(&listed.form.page(&text), &wanted.words)?;
            Some(Ok(Sight {
                thing,
                spot: Spot::File(file),
                seen,
            }))
        }
    };
    let (looked, unread) = each(&jobs, bounds.readers, goes_on, look);
    let (mut sights, mut closed) = (Vec::new(), 0);
    for look in looked {
        match look {
            Ok(sight) => sights.push(sight),
            Err(()) => closed += 1,
        }
    }
    Looked {
        sights,
        unread,
        closed,
    }
}

/// What `look` answers for each of `jobs`, in no order, `readers` of them looked at at once, and how
/// many weren't come to while `goes_on`.
fn each<J: Sync, T: Send>(
    jobs: &[J],
    readers: usize,
    goes_on: &(dyn Fn() -> bool + Sync),
    look: impl Fn(&J) -> Option<T> + Sync,
) -> (Vec<T>, u64) {
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let looked = Mutex::new(Vec::new());
    let read = || {
        let mut own = Vec::new();
        while goes_on() {
            let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else {
                break;
            };
            own.extend(look(job));
            done.fetch_add(1, Ordering::Relaxed);
        }
        if let Ok(mut looked) = looked.lock() {
            looked.append(&mut own);
        }
    };
    std::thread::scope(|scope| {
        // Where the system gives no more threads, this one reads alone.
        for _ in 1..readers {
            if std::thread::Builder::new()
                .name("search".to_owned())
                .spawn_scoped(scope, read)
                .is_err()
            {
                break;
            }
        }
        read();
    });
    let unread = jobs.len().saturating_sub(done.into_inner());
    (
        looked.into_inner().unwrap_or_default(),
        u64::try_from(unread).unwrap_or(u64::MAX),
    )
}

/// Each thing that has the words, by the best place it has them in.
fn ranked(things: &[Thing], wanted: &Wanted, sights: Vec<Sight>) -> Vec<Found> {
    let mut of: Vec<Vec<Sight>> = things.iter().map(|_| Vec::new()).collect();
    for sight in sights {
        if let Some(of) = of.get_mut(sight.thing) {
            of.push(sight);
        }
    }
    let things = things.iter().enumerate().zip(of);
    things
        .filter_map(|((at, thing), sights)| ranked_one(at, thing, wanted, sights))
        .collect()
}

fn ranked_one(at: usize, thing: &Thing, wanted: &Wanted, sights: Vec<Sight>) -> Option<Found> {
    let places = sights.iter().map(|sight| sight.seen.places).sum();
    let pages = sights
        .iter()
        .filter(|sight| sight.spot != Spot::Brief)
        .count();
    let key = thing.key();
    let sights = sights.into_iter().map(|sight| {
        let place = Place {
            part: sight.seen.part,
            apart: !sight.seen.together,
            at: thing.at(wanted, Some(sight.spot)),
            key: key.clone(),
        };
        (place, sight.spot, sight.seen)
    });
    let (place, spot, seen) =
        sights.min_by(|(a, spot, _), (b, other, _)| a.cmp(b).then(spot.cmp(other)))?;
    Some(Found {
        place,
        thing: at,
        hit: Some((spot, seen)),
        places,
        pages: u64::try_from(pages).unwrap_or(u64::MAX),
    })
}

/// What each project but the one wanted has of what was found.
fn elsewhere(
    things: &[Thing],
    wanted: &Wanted,
    names: &[names::Row],
    found: &[Found],
) -> Vec<SearchElsewhere> {
    let names = names.iter().map(|row| row.shown.project.as_deref());
    let found = found.iter().filter_map(|found| things.get(found.thing));
    let mut counts: BTreeMap<Option<&str>, u64> = BTreeMap::new();
    for project in names.chain(found.map(|thing| thing.project.as_deref())) {
        if !wanted.is_in(project) {
            *counts.entry(project).or_default() += 1;
        }
    }
    let mut elsewhere: Vec<SearchElsewhere> = counts
        .into_iter()
        .map(|(project, count)| SearchElsewhere {
            project: project.map(str::to_owned),
            count,
        })
        .collect();
    elsewhere.sort_by_key(|project| Reverse(project.count));
    elsewhere
}

/// The files of `thing` that its result names, the newest first.
fn newest(thing: &Thing) -> Vec<usize> {
    let mut files: Vec<usize> = (0..thing.files.len()).collect();
    files.sort_by_key(|file| Reverse(thing.files.get(*file).map(|it| &it.file.modified_at)));
    files.truncate(SEARCH_FILES_SHOWN);
    files
}

/// What a task is called, for the words to be found in: its number and title.
fn task_name(short: Option<&ShortId>, title: &str) -> String {
    let short = short.map_or_default(ToString::to_string);
    // A number is often typed without its dash.
    folded(&format!("{short} {title} {}", plain(&short)))
}

/// What each file the results name calls itself, by its place in the lists.
type Titles = HashMap<(usize, usize), String>;

/// What the files that `found` names call themselves, where that is new to who reads its name and its
/// thing's.
fn titles(
    things: &[Thing],
    found: &[Found],
    reader: Option<&FileReader>,
    bounds: Bounds,
    goes_on: &(dyn Fn() -> bool + Sync),
) -> Titles {
    let files = found.iter().flat_map(|found| {
        let named = match (&found.hit, things.get(found.thing)) {
            (Some((Spot::File(file), _)), _) => vec![*file],
            (None, Some(thing)) => newest(thing),
            _ => Vec::new(),
        };
        named.into_iter().map(|file| (found.thing, file))
    });
    let files: Vec<(usize, usize)> = files.collect();
    let (titles, _) = each(&files, bounds.readers, goes_on, |&(thing, file)| {
        let of = things.get(thing)?;
        let around = Around {
            short: of.task.as_ref().and_then(|task| task.short_id.as_ref()),
            name: of.name(),
            project: of.project.as_deref(),
        };
        let at = &of.files.get(file)?.at;
        Some(((thing, file), says(reader?, at, bounds.file, &around)?))
    });
    titles.into_iter().collect()
}

/// The names a page is shown among.
pub(crate) struct Around<'a> {
    /// Its task's number.
    short: Option<&'a ShortId>,
    /// Its task's name, or its folder's.
    name: String,
    project: Option<&'a str>,
}

impl<'a> Around<'a> {
    pub(crate) fn task(short: Option<&'a ShortId>, title: &str, project: Option<&'a str>) -> Self {
        Self {
            short,
            name: task_name(short, title),
            project,
        }
    }

    pub(crate) const fn project(project: Option<&'a str>) -> Self {
        Self {
            short: None,
            name: String::new(),
            project,
        }
    }
}

/// What the page at `at`, a path below the notebook, calls itself, should it have no more than `most`
/// bytes: without its task's number, and only where that says more than the names `around` it do.
pub(crate) fn says(
    reader: &FileReader,
    at: &Path,
    most: u64,
    around: &Around<'_>,
) -> Option<String> {
    let form = Form::of(&at.to_string_lossy());
    if !matches!(form, Form::Web | Form::Notes) {
        return None;
    }
    let Ok(Words::Text(text)) = reader.words(at, most) else {
        return None;
    };
    let title = form.page(&text).title?;
    let plain = |text: &str| -> Vec<String> {
        folded(text)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let own = around
        .short
        .and_then(|short| title.trim_start().strip_prefix(&short.to_string()))
        .map_or(title.as_str(), |rest| {
            rest.trim_start_matches(|c: char| !c.is_alphanumeric())
        });
    let name = at.file_stem().unwrap_or_default().to_string_lossy();
    let known = [
        plain(&name),
        plain(&around.name),
        plain(around.project.unwrap_or_default()),
        vec!["the".to_owned()],
    ]
    .concat();
    let is_new = plain(own).iter().any(|word| !known.contains(word));
    is_new.then(|| {
        shortened(
            own.trim(),
            &super::words::Asked::of(""),
            SEARCH_LINE_MAX_CHARS,
        )
    })
}

fn shown(thing: &Thing, found: Found, wanted: &Wanted, titles: &Titles) -> SearchResult {
    let file = |file: usize| {
        let says = titles.get(&(found.thing, file)).cloned();
        Some(thing.files.get(file)?.shown(says))
    };
    let files = if found.hit.is_none() {
        newest(thing).into_iter().filter_map(file).collect()
    } else {
        Vec::new()
    };
    let hit = found.hit.map(|(spot, seen)| {
        let short = |text: String| shortened(&text, &wanted.words, SEARCH_LINE_MAX_CHARS);
        SearchHit {
            file: match spot {
                Spot::Brief => None,
                Spot::File(at) => file(at),
            },
            under: seen.under.map(short),
            line: short(seen.line),
        }
    });
    SearchResult {
        task: thing.task.as_ref().map(Task::shown),
        project: thing.project.clone(),
        below: thing.below.clone(),
        at: Some(found.place.at).filter(|at| !at.is_empty()),
        part: found.place.part,
        hit,
        places: found.places,
        pages: found.pages,
        files,
        file_count: u64::try_from(thing.files.len()).unwrap_or(u64::MAX),
    }
}
