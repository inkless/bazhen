//! What is called so: each task, each folder at any depth and each file, by the list of them alone, so
//! no file is read. What is called exactly so comes first, then what has words that start so, then what
//! has it in the middle of one, then what its name and its place have together, then what has it only
//! across its words, as `foo-bar` has "foobar", and last what has it only from a name on its way on, as
//! `foo/bar` has. In each the newest comes first, and old versions after all others.

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::files::{Listed, Thing};
use super::place::{Below, Fit};
use super::words::{Asked, Word, folded};
use super::{SearchName, SearchNamed, Wanted};
use crate::notebook::below_project;
use crate::notebook_file::Projects;

/// How many of one name each have a row; more of them share one.
const MOST_ALIKE: u64 = 3;

/// The fewest letters that are looked for in the middle of a word, or across several.
const WITHIN_MIN: usize = 3;

/// How well a name has what was typed, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Class {
    /// It is it, but for its ending, dashes, spaces and case; or it is the task's number, or the place.
    Whole,
    /// Its words start so.
    Begun,
    /// Some in the middle of a word.
    Within,
    /// The name is some of it, and the place has the rest.
    Placed,
    /// The name starts so, and the place has the rest.
    PlacedBegun,
    /// Some of it runs on from one of its words into the next, or is part of one that was typed as two.
    Run,
    /// Some of it runs on into the name from those on its way, as `foo/bar` has "foobar".
    RunOn,
    /// The whole name is like it, a typing mistake set aside.
    Like,
    /// Some of its words are.
    LikeIn,
    /// Some of its words are once they are taken together.
    LikeRun,
}

/// Where a name is in the order. The next page goes on by it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Rank {
    class: Class,
    /// How many better fits a place that was typed has.
    behind: u8,
    /// Whether it is an old version of a file.
    old: bool,
    /// Empty for no time, which is the oldest.
    at: String,
    /// What tells two of the same time apart.
    key: String,
}

impl Rank {
    fn order(&self) -> impl Ord + '_ {
        (
            self.class,
            self.behind,
            self.old,
            Reverse(&self.at),
            &self.key,
        )
    }
}

impl PartialOrd for Rank {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Rank {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.order().cmp(&other.order())
    }
}

/// What was found by its name, and its place in the order.
#[derive(Debug, Clone)]
pub(super) struct Row {
    pub rank: Rank,
    pub shown: SearchName,
}

impl Row {
    /// Whether it has what was typed only across its words, or those before it.
    pub(super) fn is_run(&self) -> bool {
        matches!(self.rank.class, Class::Run | Class::RunOn)
    }

    /// What tells its task, folder or file from every other.
    pub(super) fn key(&self) -> &str {
        &self.rank.key
    }
}

/// `name` in lower case, each run of anything but letters and digits as one space, so that a dash is as
/// good as a space.
fn spaced(name: &str) -> String {
    let mut spaced = String::with_capacity(name.len());
    for letter in name.chars() {
        if letter.is_ascii_alphanumeric() {
            spaced.push(letter.to_ascii_lowercase());
        } else if letter.is_alphanumeric() {
            spaced.extend(letter.to_lowercase());
        } else if !spaced.is_empty() && !spaced.ends_with(' ') {
            spaced.push(' ');
        }
    }
    spaced.truncate(spaced.trim_end().len());
    spaced
}

/// The letters of `name` by which it is told from another: not its case, its spaces, dashes,
/// underscores and dots.
fn letters(name: &str) -> impl Iterator<Item = char> + '_ {
    name.chars()
        .filter(|letter| !letter.is_whitespace() && !matches!(letter, '-' | '_' | '.'))
        .flat_map(char::to_lowercase)
}

/// Whether `name` has the letters and digits `typed` from the start of one of its words on, whatever
/// stands between its words. "plans" is more than one plan, and not the start of `plan-scroll`.
fn runs(name: &str, typed: &str) -> bool {
    let mut is_within = false;
    name.char_indices().any(|(at, letter)| {
        let is_start = letter.is_alphanumeric() && !is_within;
        is_within = letter.is_alphanumeric();
        is_start && name.get(at..).is_some_and(|rest| starts_with(rest, typed))
    })
}

fn starts_with(rest: &str, typed: &str) -> bool {
    let own = rest.char_indices().filter(|(_, it)| it.is_alphanumeric());
    let mut own = own.flat_map(|(at, letter)| letter.to_lowercase().map(move |low| (at, low)));
    let mut last = 0;
    for letter in typed.chars() {
        let Some((at, _)) = own.next().filter(|(_, own)| *own == letter) else {
            return false;
        };
        last = at;
    }
    let is_letter = |it: Option<char>| it.is_some_and(char::is_alphanumeric);
    let (before, from) = rest.split_at_checked(last).unwrap_or((rest, ""));
    let is_plural =
        typed.ends_with('s') && !is_letter(before.chars().last()) && is_letter(from.chars().nth(1));
    !is_plural
}

/// The names on a way, one after the other.
struct Way {
    /// Their letters and digits, folded.
    letters: String,
    /// Where in those each word starts.
    starts: Vec<usize>,
}

impl Way {
    fn of<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        let (mut letters, mut starts) = (String::new(), Vec::new());
        for name in names {
            for word in name.split(|it: char| !it.is_alphanumeric()) {
                if !word.is_empty() {
                    starts.push(letters.len());
                    letters.extend(word.chars().flat_map(char::to_lowercase));
                }
            }
        }
        Self { letters, starts }
    }

    /// What of `typed` is left for the name it leads to, for each word from whose start on it has the
    /// rest.
    fn left<'a>(&self, typed: &'a str) -> impl Iterator<Item = &'a str> {
        let ends = self.starts.iter().filter_map(|&at| self.letters.get(at..));
        let left = ends.filter_map(|end| typed.strip_prefix(end));
        left.filter(|left| !left.is_empty())
    }
}

/// The letters and digits of `typed`, folded, should they be enough to be looked for across words.
fn run_of(typed: &str) -> Option<String> {
    let run: String = typed.chars().filter(|it| it.is_alphanumeric()).collect();
    (run.chars().count() >= WITHIN_MIN).then_some(run)
}

/// `name` without the ending that says what kind of file it is.
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// A word or a phrase that was typed, as names are asked for it.
struct Piece {
    word: Word,
    /// Whether it has other marks than those between a name's words, as `#12` has: then it is looked
    /// for as it was typed.
    is_marked: bool,
    /// Its letters and digits, where it may be found across a name's words.
    run: Option<String>,
}

/// What was typed, as names are asked for it.
pub(super) struct Typed {
    letters: String,
    pieces: Vec<Piece>,
    /// The letters and digits of all of them, where several may be found as one word.
    run: Option<String>,
}

/// The names on the way to what is in a folder.
struct Before {
    texts: Texts,
    /// Whether one of them has each `Piece` across its words.
    has_run: Vec<bool>,
    /// What the name itself is to start with for each `Piece` to run on into it: the end that they lack.
    left: Vec<Vec<String>>,
}

/// A name, or its place, as `Piece`s are looked for in it.
struct Texts {
    spaced: String,
    /// Empty where no piece has other marks.
    marked: String,
}

impl Texts {
    fn for_piece(&self, piece: &Piece) -> &str {
        if piece.is_marked {
            &self.marked
        } else {
            &self.spaced
        }
    }
}

impl Typed {
    pub(super) fn of(asked: &Asked) -> Self {
        let pieces: Vec<Piece> = (asked.words.iter().map(|word| {
            let is_between = |c: char| matches!(c, '-' | '_' | '.' | '/') || c.is_whitespace();
            let text = spaced(&word.text);
            let is_marked = text.is_empty()
                || (word.text.chars()).any(|c| !c.is_alphanumeric() && !is_between(c));
            let is_plain = !is_marked && !word.is_quoted;
            Piece {
                run: is_plain.then(|| run_of(&text)).flatten(),
                word: Word {
                    text: if is_marked { word.text.clone() } else { text },
                    is_quoted: word.is_quoted,
                },
                is_marked,
            }
        }))
        .collect();
        let is_plain = |piece: &Piece| !piece.is_marked && !piece.word.is_quoted;
        let is_one = pieces.len() > 1 && pieces.iter().all(is_plain);
        Self {
            letters: letters(&asked.together).collect(),
            run: is_one.then(|| run_of(&asked.together)).flatten(),
            pieces,
        }
    }

    fn texts(&self, name: &str) -> Texts {
        let is_marked = self.pieces.iter().any(|piece| piece.is_marked);
        Texts {
            spaced: spaced(name),
            marked: if is_marked {
                folded(name)
            } else {
                String::new()
            },
        }
    }

    /// What it needs of the `names` on the way to a file, which are `together` as they are searched for;
    /// along each of `ways` a word may run on from one of them into the next.
    fn before(&self, together: &str, names: &[&str], ways: &[Way]) -> Before {
        let has = |run: &str| names.iter().any(|name| runs(name, run));
        let left = |run: &str| -> Vec<String> {
            let left = ways.iter().flat_map(|way| way.left(run));
            left.map(str::to_owned).collect()
        };
        let runs = || self.pieces.iter().map(|piece| piece.run.as_deref());
        Before {
            texts: self.texts(together),
            has_run: runs().map(|run| run.is_some_and(has)).collect(),
            left: runs().map(|run| run.map_or_else(Vec::new, left)).collect(),
        }
    }

    /// Whether the names on its way count for a name.
    fn has_way(&self) -> bool {
        self.has_parts() || self.pieces.iter().any(|it| it.run.is_some())
    }

    /// Whether a name can have some of it and its place the rest.
    fn has_parts(&self) -> bool {
        self.pieces.len() > 1
            || self
                .pieces
                .iter()
                .any(|it| it.word.text.contains([' ', '/']))
    }

    /// How well a name has it, in `place`.
    fn class(&self, asking: &Asking<'_>, place: Option<&Before>) -> Option<Class> {
        let Asking {
            name, text, wholes, ..
        } = *asking;
        let is_whole =
            |name: &&str| !self.letters.is_empty() && letters(name).eq(self.letters.chars());
        if wholes.iter().any(is_whole) {
            return Some(Class::Whole);
        }
        let own = self.texts(text);
        let begins = |piece: &Piece| piece.word.start(own.for_piece(piece)).is_some();
        if self.pieces.iter().all(begins) {
            return Some(Class::Begun);
        }
        let is_within = |piece: &Piece| {
            !piece.word.is_quoted
                && piece.word.text.chars().count() >= WITHIN_MIN
                && own.for_piece(piece).contains(&piece.word.text)
        };
        if self
            .pieces
            .iter()
            .all(|piece| begins(piece) || is_within(piece))
        {
            return Some(Class::Within);
        }
        let has = |run: &Option<String>| run.as_deref().is_some_and(|run| runs(name, run));
        if let Some(placed) = place.and_then(|place| self.placed(wholes, &own, place, &has)) {
            return Some(placed);
        }
        let is_own = |piece: &Piece| begins(piece) || is_within(piece) || has(&piece.run);
        if has(&self.run) || self.pieces.iter().all(is_own) {
            return Some(Class::Run);
        }
        (self.runs_on(name, place?, &is_own)).then_some(Class::RunOn)
    }

    /// Whether some of it runs on into `name` from what is `before` it, and the rest is in either;
    /// `is_own` says what the name has by itself.
    fn runs_on(&self, name: &str, before: &Before, is_own: &dyn Fn(&Piece) -> bool) -> bool {
        let mut has_crossed = false;
        for (piece, (has_run, left)) in
            (self.pieces.iter()).zip(before.has_run.iter().zip(&before.left))
        {
            if is_own(piece) {
                continue;
            }
            if left.iter().any(|left| starts_with(name, left)) {
                has_crossed = true;
            } else if !has_run && piece.word.start(before.texts.for_piece(piece)).is_none() {
                return false;
            }
        }
        has_crossed
    }

    /// How well a name that is one of `wholes`, as `own` has it, has it together with what is `before`
    /// it; `has` says whether it has some letters across its words.
    fn placed(
        &self,
        wholes: &[&str],
        own: &Texts,
        Before {
            texts: before,
            has_run,
            ..
        }: &Before,
        has: &dyn Fn(&Option<String>) -> bool,
    ) -> Option<Class> {
        if !self.has_parts() {
            return None;
        }
        let all = Texts {
            spaced: format!("{} {}", before.spaced, own.spaced),
            marked: format!("{} {}", before.marked, own.marked),
        };
        let mut of_name = String::new();
        let mut is_run = false;
        for (piece, is_before) in self.pieces.iter().zip(has_run) {
            if piece.word.start(all.for_piece(piece)).is_none() {
                let run = piece.run.as_deref()?;
                is_run = true;
                if has(&piece.run) {
                    of_name.push_str(run);
                } else if !is_before {
                    return None;
                }
                continue;
            }
            let from = before.for_piece(piece).len();
            let mut starts = piece.word.starts(all.for_piece(piece));
            if starts.any(|at| at + piece.word.text.len() > from + 1) {
                of_name.extend(letters(&piece.word.text));
            }
        }
        if of_name.is_empty() {
            return None;
        }
        if is_run {
            return Some(Class::Run);
        }
        let is_end = |name: &&str| of_name.ends_with(&letters(name).collect::<String>());
        Some(if wholes.iter().any(is_end) {
            Class::Placed
        } else {
            Class::PlacedBegun
        })
    }

    /// The words of `name` that are like those typed, each by itself, and whether they are all of it.
    fn like(&self, name: &str) -> Option<(Class, String)> {
        if self
            .pieces
            .iter()
            .any(|it| it.is_marked || it.word.is_quoted)
        {
            return None;
        }
        let name = spaced(name);
        let words: Vec<&str> = name.split(' ').collect();
        let typed = self.pieces.iter().flat_map(|it| it.word.text.split(' '));
        let mut is_run = false;
        let like = typed.map(|typed| {
            if words.iter().any(|word| word.starts_with(typed)) {
                return Some(typed);
            }
            let like = words.iter().copied().find(|word| is_like(typed, word));
            like.or_else(|| {
                is_run = true;
                run_like(typed, &name)
            })
        });
        let like: Vec<&str> = like.collect::<Option<_>>()?;
        let class = if is_run {
            Class::LikeRun
        } else if like.len() == words.len() {
            Class::Like
        } else {
            Class::LikeIn
        };
        Some((class, like.join(" ")))
    }
}

/// The words of `name`, as `spaced` has it, that are like `typed` once they are taken together.
fn run_like<'a>(typed: &str, name: &'a str) -> Option<&'a str> {
    let most = typed.len() + MISTAKES_MAX;
    let starts = std::iter::once(0).chain(name.match_indices(' ').map(|(at, _)| at + 1));
    let mut starts = starts.filter(|&at| {
        let first = name.get(at..).and_then(|rest| rest.chars().next());
        first == typed.chars().next()
    });
    starts.find_map(|from| {
        let rest = name.get(from..)?;
        let ends = rest.match_indices(' ').map(|(at, _)| at);
        let ends = ends.chain([rest.len()]).skip(1);
        let mut runs = ends.filter_map(|end| rest.get(..end));
        runs.by_ref()
            .take_while(|run| run.len() - run.matches(' ').count() <= most)
            .find(|run| is_like(typed, &run.replace(' ', "")))
    })
}

/// The most mistakes a word may have.
const MISTAKES_MAX: usize = 2;

/// Whether `word` is `typed` with a mistake in it, two in a long one. The first letter is hardly ever
/// the wrong one, and another number is another thing.
fn is_like(typed: &str, word: &str) -> bool {
    // Of all the words there are, nearly every one ends here.
    if typed.chars().next() != word.chars().next() {
        return false;
    }
    let [typed, word]: [Vec<char>; 2] = [typed, word].map(|it| it.chars().collect());
    let most = match typed.len() {
        0..=3 => return false,
        4..=7 => 1,
        _ => MISTAKES_MAX,
    };
    typed.iter().all(|letter| letter.is_alphabetic())
        && typed.len().abs_diff(word.len()) <= most
        && has_at_most(most, &typed, &word)
}

/// Whether at `most` so many letters are missing, too many, wrong, or swapped with the one after.
fn has_at_most(most: usize, typed: &[char], word: &[char]) -> bool {
    let first: Vec<usize> = (0..=word.len()).collect();
    let (mut two_up, mut up) = (first.clone(), first);
    let mut before = None;
    for (row, letter) in typed.iter().enumerate() {
        let mut own = vec![row + 1];
        let mut left = row + 1;
        for (column, other) in word.iter().enumerate() {
            let at =
                |line: &[usize], column: usize| line.get(column).copied().unwrap_or(usize::MAX);
            let mut least = (at(&up, column) + usize::from(letter != other))
                .min(at(&up, column + 1) + 1)
                .min(left + 1);
            if let Some(beside) = column.checked_sub(1)
                && before == Some(other)
                && word.get(beside) == Some(letter)
            {
                least = least.min(at(&two_up, beside) + 1);
            }
            own.push(least);
            left = least;
        }
        // No later row has fewer than the least of this one.
        if own.iter().all(|&least| least > most) {
            return false;
        }
        two_up = std::mem::replace(&mut up, own);
        before = Some(letter);
    }
    up.last().is_some_and(|&least| least <= most)
}

/// What is asked of each name: how well it has the words, or, where none has, whether it is like them.
struct Look<'a> {
    wanted: &'a Wanted,
    typed: Typed,
    is_like: bool,
    goes_on: &'a dyn Fn() -> bool,
    /// How many names were asked about, and whether that is to end.
    asked: Cell<usize>,
    is_cut: Cell<bool>,
}

/// A name as it is asked about.
struct Asking<'a> {
    /// What it is shown as.
    name: &'a str,
    /// What it is searched for as.
    text: &'a str,
    /// What it is called, each of which may be all that was typed; the first without a file's ending.
    wholes: &'a [&'a str],
    /// How well it fits the number or the place that was typed.
    fit: Option<Fit>,
}

/// How well a name is what was asked for: its class, and the fit in it, with what of it is like that.
type Answer = (Class, u8, Option<String>);

/// How many names are asked about between one look at the time and the next.
const NAMES_AT_ONCE: usize = 1_000;

impl Look<'_> {
    /// Whether one name more is to be asked about.
    fn goes_on(&self) -> bool {
        let asked = self.asked.get() + 1;
        self.asked.set(asked);
        if asked.is_multiple_of(NAMES_AT_ONCE) && !(self.goes_on)() {
            self.is_cut.set(true);
        }
        !self.is_cut.get()
    }

    fn at(&self, asking: &Asking<'_>, place: Option<&Before>) -> Option<Answer> {
        if self.is_like {
            let (class, like) = self.typed.like(asking.wholes.first()?)?;
            return Some((class, 0, Some(like)));
        }
        if let Some(fit) = asking.fit {
            return Some((Class::Whole, fit as u8, None));
        }
        let class = self.typed.class(asking, place)?;
        Some((class, 0, None))
    }

    /// Whether `name` is what each is to be called, where that was asked for.
    fn is_called(&self, name: &str) -> bool {
        let called = self.wanted.called.as_ref();
        called.is_none_or(|called| folded(name) == *called)
    }

    fn task(&self, thing: &Thing) -> Option<Row> {
        let task = thing.task.as_ref()?;
        let wanted = self.wanted;
        // One row stands only for folders and files of its name.
        if wanted.called.is_some() {
            return None;
        }
        if wanted.state.is_some_and(|state| task.stands != state) {
            return None;
        }
        let times = (thing.files.iter()).map(|listed| listed.file.modified_at.as_str());
        let newest = times.filter(|at| wanted.in_time(Some(at))).max();
        let at = newest.filter(|_| !wanted.tasks).or(task.at.as_deref());
        if !wanted.in_time(at) {
            return None;
        }
        let is_there = || {
            let written = wanted.written.as_ref();
            written.is_some_and(|it| it.is_folder(&thing.places(&thing.dir.to_string_lossy())))
        };
        let is_it = thing.is_numbered(&wanted.words.together) || is_there();
        let asking = Asking {
            name: &task.title,
            text: &thing.name(),
            wholes: &[&task.title],
            fit: is_it.then_some(Fit::Whole),
        };
        let (class, behind, like) = self.at(&asking, None)?;
        Some(Row {
            rank: Rank {
                class,
                behind,
                old: false,
                at: at.unwrap_or_default().to_owned(),
                key: task.id.as_str().to_owned(),
            },
            shown: SearchName {
                of: SearchNamed::Task,
                name: task.title.clone(),
                task: Some(task.shown()),
                project: thing.project.clone(),
                below: String::new(),
                path: String::new(),
                at: at.map(str::to_owned),
                file: None,
                file_count: 0,
                alike: 0,
                like,
            },
        })
    }

    /// The row of the file `listed`, called `name`, `within` its folder, should it be asked for.
    fn file(&self, within: &Within<'_>, name: &str, listed: &Listed) -> Option<Row> {
        let kind = self.wanted.kind;
        if kind.is_some_and(|kind| !kind.has(listed.form)) || !self.is_called(name) {
            return None;
        }
        let asking = Asking {
            name,
            text: name,
            wholes: &[stem(name), name],
            fit: within.fit(name),
        };
        let (class, behind, like) = self.at(&asking, within.place.as_ref())?;
        let at = &listed.file.modified_at;
        Some(Row {
            rank: Rank {
                class,
                behind,
                old: listed.file.kept,
                at: at.clone(),
                key: listed.at.to_string_lossy().into_owned(),
            },
            shown: SearchName {
                file: Some(listed.shown(None)),
                at: Some(at.clone()),
                like,
                ..within.shown(SearchNamed::File, name)
            },
        })
    }

    /// The row of the folder at `path`, called `name`, `within` the one above it.
    fn folder(&self, within: &Within<'_>, name: &str, path: &str, held: &Held<'_>) -> Option<Row> {
        let own = path.rsplit_once('/').map_or(path, |(_, own)| own);
        if !self.is_called(name) {
            return None;
        }
        let asking = Asking {
            name,
            text: name,
            wholes: &[name, own],
            fit: within.fit(own),
        };
        let (class, behind, like) = self.at(&asking, within.place.as_ref())?;
        Some(Row {
            rank: Rank {
                class,
                behind,
                old: false,
                at: held.newest.to_owned(),
                key: path.to_owned(),
            },
            shown: SearchName {
                path: path.to_owned(),
                at: Some(held.newest.to_owned()),
                file_count: held.files,
                like,
                ..within.shown(SearchNamed::Folder, name)
            },
        })
    }
}

/// A folder of the notebook, as what is directly in it is asked about.
struct Within<'a> {
    /// The task in whose folder it is, or whose it is.
    task: Option<&'a Thing>,
    project: Option<String>,
    /// Its path below that task's folder, or else its project's.
    below: String,
    /// What of the place that was typed leads to it.
    ways: Option<Below<'a>>,
    /// The names on the way to it, where a name can have some of what was typed and these the rest.
    place: Option<Before>,
}

impl<'a> Within<'a> {
    /// The one at `dir`, in the folder of `task`, whose path is so long.
    fn of(
        dir: &str,
        task: Option<(&'a Thing, usize)>,
        projects: &Projects,
        look: &'a Look<'_>,
    ) -> Self {
        let mut dirs = vec![dir.to_owned()];
        let (project, below) = if let Some((thing, base)) = task {
            let rest = dir.get(base..).unwrap_or_default();
            dirs.extend(
                thing
                    .named_place(dir.get(..base).unwrap_or_default())
                    .map(|own| own + rest),
            );
            (
                thing.project.clone(),
                rest.trim_start_matches('/').to_owned(),
            )
        } else if dir == "projects" {
            (None, String::new())
        } else {
            let (folder, below) = below_project(dir.as_ref());
            let project = folder.map(|it| projects.get(&it).cloned().unwrap_or(it));
            (project, below.to_string_lossy().into_owned())
        };
        let place = || {
            let project = project.as_deref().unwrap_or_default();
            let named = task.map_or_else(String::new, |(thing, _)| thing.name());
            let task = task.and_then(|(thing, _)| thing.task.as_ref());
            let title = task.map(|task| task.title.as_str());
            let way = |task| [project].into_iter().chain(task).chain(below.split('/'));
            // A task goes by its title or its number.
            let short = task.and_then(|task| Some(task.short_id.as_ref()?.to_string()));
            let mut ways = vec![Way::of(way(title))];
            ways.extend(short.as_deref().map(|short| Way::of(way(Some(short)))));
            let on_way: Vec<&str> = way(title).collect();
            (look.typed).before(&format!("{project} {named} {below}"), &on_way, &ways)
        };
        Self {
            place: (look.typed.has_way() && !look.is_like).then(place),
            ways: look
                .wanted
                .written
                .as_ref()
                .map(|written| written.below(&dirs)),
            task: task.map(|(thing, _)| thing),
            project,
            below,
        }
    }

    fn fit(&self, name: &str) -> Option<Fit> {
        self.ways.as_ref()?.fit(name)
    }

    /// What is in it and called `name`, with nothing more said of it.
    fn shown(&self, of: SearchNamed, name: &str) -> SearchName {
        SearchName {
            of,
            name: name.to_owned(),
            task: (self.task.and_then(|thing| thing.task.as_ref())).map(super::store::Task::shown),
            project: self.project.clone(),
            below: self.below.clone(),
            path: String::new(),
            at: None,
            file: None,
            file_count: 0,
            alike: 0,
            like: None,
        }
    }
}

/// What a folder holds, at any depth.
#[derive(Clone, Copy)]
struct Held<'a> {
    newest: &'a str,
    files: u64,
    /// The task in whose folder it is, by its place in the list, and how long that folder's path is.
    task: Option<(usize, usize)>,
}

impl Held<'_> {
    fn add(&mut self, other: Self) {
        self.newest = self.newest.max(other.newest);
        self.files += other.files;
        self.task = self.task.or(other.task);
    }
}

/// Each folder above the files that `direct` has by the one they are directly in.
fn above<'a>(direct: &HashMap<&'a str, Held<'a>>) -> HashMap<&'a str, Held<'a>> {
    let mut all: HashMap<&str, Held<'_>> = HashMap::new();
    for (dir, held) in direct {
        let mut at = *dir;
        while !at.is_empty() {
            let task = held.task.filter(|(_, base)| at.len() >= *base);
            let held = Held { task, ..*held };
            (all.entry(at))
                .and_modify(|all| all.add(held))
                .or_insert(held);
            at = at.rsplit_once('/').map_or("", |(above, _)| above);
        }
    }
    all
}

/// Each task, folder and file of `things` that is called as `wanted` says, or like it where `is_like`,
/// the best first, whatever its project, and whether it was told to stop before it had asked of all;
/// `projects` has their names by their folders.
pub(super) fn rows(
    things: &[Thing],
    projects: &Projects,
    wanted: &Wanted,
    is_like: bool,
    goes_on: &dyn Fn() -> bool,
) -> (Vec<Row>, bool) {
    let look = Look {
        wanted,
        typed: Typed::of(&wanted.words),
        is_like,
        goes_on,
        asked: Cell::new(0),
        is_cut: Cell::new(false),
    };
    let mut rows: Vec<Row> = Vec::new();
    if wanted.kind.is_none() && !wanted.files {
        let asked = things.iter().take_while(|_| look.goes_on());
        rows.extend(asked.filter_map(|thing| look.task(thing)));
    }
    if !wanted.tasks && wanted.state.is_none() {
        in_folders(&look, things, projects, &mut rows);
    }
    rows.sort_unstable_by(|a, b| a.rank.cmp(&b.rank));
    (rows, look.is_cut.get())
}

/// Adds the files and the folders to `rows`.
fn in_folders(look: &Look<'_>, things: &[Thing], projects: &Projects, rows: &mut Vec<Row>) {
    let mut direct: HashMap<&str, Held<'_>> = HashMap::new();
    let mut within: HashMap<&str, Within<'_>> = HashMap::new();
    for (at, thing) in things.iter().enumerate() {
        for listed in &thing.files {
            if !look.goes_on() {
                return;
            }
            let newest = listed.file.modified_at.as_str();
            let path = listed
                .at
                .to_str()
                .filter(|_| look.wanted.in_time(Some(newest)));
            let Some(path) = path else {
                continue;
            };
            let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
            let base = path.len().saturating_sub(listed.file.path.len() + 1);
            let task = thing.task.is_some().then_some((at, base));
            let held = Held {
                newest,
                files: 1,
                task,
            };
            (direct.entry(dir))
                .and_modify(|all| all.add(held))
                .or_insert(held);
            let within = within.entry(dir).or_insert_with(|| {
                Within::of(dir, task.map(|(_, base)| (thing, base)), projects, look)
            });
            rows.extend(look.file(within, name, listed));
        }
    }
    if look.wanted.kind.is_some() || look.wanted.is_empty() {
        return;
    }
    for (path, held) in above(&direct) {
        if !look.goes_on() {
            return;
        }
        // A task's own folder is the task, and the notebook's own two are no one's.
        if held.task.is_some_and(|(_, base)| path.len() == base) || !path.contains('/') {
            continue;
        }
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        let of_project =
            (dir == "projects").then(|| projects.get(name).map_or(name, String::as_str));
        let name = of_project.unwrap_or(name);
        let within = within.entry(dir).or_insert_with(|| {
            let task = held
                .task
                .and_then(|(at, base)| Some((things.get(at)?, base)));
            Within::of(dir, task, projects, look)
        });
        rows.extend(look.folder(within, name, path, &held).map(|mut row| {
            if let Some(project) = of_project {
                row.shown.project = Some(project.to_owned());
            }
            row
        }));
    }
}

/// Leaves one row, the first, for more than a few folders and files of one name, and says how many it
/// stands for.
pub(super) fn gather(rows: &mut Vec<Row>) {
    let key = |row: &Row| match row.shown.of {
        SearchNamed::Task => None,
        SearchNamed::Folder | SearchNamed::File => Some(folded(&row.shown.name)),
    };
    let mut alike: HashMap<String, u64> = HashMap::new();
    for name in rows.iter().filter_map(key) {
        *alike.entry(name).or_default() += 1;
    }
    alike.retain(|_, count| *count > MOST_ALIKE);
    let mut told = HashSet::new();
    rows.retain_mut(|row| {
        let Some((name, count)) = key(row).and_then(|name| alike.get_key_value(&name)) else {
            return true;
        };
        row.shown.alike = count - 1;
        told.insert(name)
    });
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::folders::{FolderFile, FolderFiles};
    use proptest::prelude::*;

    use super::super::{Asked as Query, files};
    use super::*;

    /// The names of the notebook that has a file at each of `paths`, for what was typed.
    fn named(paths: &[String], find: &str, is_like: bool) -> Vec<Row> {
        let folders = paths.iter().enumerate().map(|(n, path)| {
            let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
            let file = FolderFile {
                path: name.to_owned(),
                address: path.clone(),
                bytes: 1,
                modified_at: format!("2026-12-24T10:00:{:02}.000Z", n % 60),
                kept: false,
            };
            let files = FolderFiles {
                files: vec![file],
                more: false,
                pinned: Vec::new(),
            };
            (dir.into(), files)
        });
        let wanted = Wanted::of(Query {
            find: find.to_owned(),
            ..Query::default()
        });
        let projects = Projects::default();
        let things = files::things(folders.collect(), Vec::new(), &projects);
        rows(&things, &projects, &wanted.unwrap(), is_like, &|| true).0
    }

    fn class(name: &str, find: &str) -> Option<Class> {
        let is = |row: Row| (row.shown.name == name).then_some(row.rank.class);
        let rows = named(&[format!("tasks/safe/{name}")], find, false);
        rows.into_iter().find_map(is)
    }

    #[test]
    fn a_name_is_of_the_best_class_that_fits() {
        for (name, find, fits) in [
            ("page-check.html", "Page check", Some(Class::Whole)),
            ("page-check.html", "pagecheck.html", Some(Class::Whole)),
            ("the-page-check.html", "page ch", Some(Class::Begun)),
            ("housewarden.md", "warden", Some(Class::Within)),
            ("housewarden.md", "en", None),
            ("house-warden.md", "ewar", None),
            ("housewarden.md", "\"warden\"", None),
            ("log.md", "safe log", Some(Class::Placed)),
            ("log-1.md", "safe log", Some(Class::PlacedBegun)),
            ("log.md", "safe", None),
            ("c#12.md", "#12", Some(Class::Begun)),
            ("c12.md", "#12", None),
        ] {
            assert_eq!(class(name, find), fits, "{name} for {find}");
        }
    }

    #[test]
    fn a_word_typed_is_in_a_name_that_has_its_letters_from_a_word_s_start_on() {
        let run = Some(Class::Run);
        for (name, find, fits) in [
            ("foo-bar-notes.md", "foobar", run),
            ("foo-bar-notes.md", "foob", run),
            ("foo-bar-notes.md", "barnotes", run),
            ("foo-bar-notes.md", "Notes_FooBar", None),
            ("foo-bar-notes.md", "notes foobar", run),
            ("the foo.bar.md", "foobar", run),
            ("foobar-notes.md", "foo-bar", run),
            ("foobar.md", "foo-bar", Some(Class::Whole)),
            ("foo-bar-notes.md", "foobarn", run),
            ("step2-notes.md", "step 2", run),
            ("step-2-notes.md", "step2", run),
            ("notes-v1.3.md", "v13", run),
            ("don't-foo.md", "dont", run),
            ("house-warden-keys.md", "ewar", None),
            ("foo-bar-notes.md", "oobar", None),
            ("foo-bar-notes.md", "foonotes", None),
            ("a-b-notes.md", "ab", None),
            ("foo-bar-notes.md", "\"foobar\"", None),
            ("foo-bar-notes.md", "\"foobar\" bar", None),
            ("plan-scroll.md", "plans", None),
            ("plan-scroll.md", "plansc", run),
            ("cat-s-look.md", "cats", run),
            ("foo-bar-notes.md", "safe foobar", run),
            ("foo-bar-notes.md", "safefoo", Some(Class::RunOn)),
            ("notes.md", "sa-fe notes", run),
            ("notes.md", "sa-fe", None),
        ] {
            assert_eq!(class(name, find), fits, "{name} for {find}");
        }
    }

    #[test]
    fn a_word_typed_runs_on_from_the_names_on_the_way_into_the_one_they_lead_to() {
        let on = Some(Class::RunOn);
        for (path, find, fits) in [
            ("tasks/foo/bar-notes.md", "foobar", on),
            ("tasks/foo/bar-notes.md", "foob", on),
            ("tasks/foo/bar-notes.md", "Foo-BarNotes", on),
            ("tasks/the-foo/bar.md", "foobar", on),
            ("tasks/foo/bar/notes.md", "foobarnotes", on),
            ("projects/atlas/foo/bar.md", "atlasfoobar", on),
            ("tasks/foo/bar-notes.md", "notes foobar", on),
            ("tasks/safe/foo/bar.md", "safe foobar", on),
            ("tasks/safe/foo/bar.md", "\"safe\" foobar", on),
            // It ends in the name, or all in the folder would have it.
            ("tasks/foo/bar/notes.md", "foobar", None),
            ("tasks/foo-bar/notes.md", "foobar", None),
            ("tasks/foo/bar-notes.md", "oobar", None),
            ("tasks/foo/bar-notes.md", "foonotes", None),
            ("tasks/foo/bar-notes.md", "foobar other", None),
            ("tasks/foo/bar-notes.md", "\"foobar\"", None),
            ("tasks/a/b-notes.md", "ab", None),
            ("tasks/plan/scroll.md", "plans", None),
            ("tasks/plan/scroll.md", "plansc", on),
            ("tasks/foo/bar.md", "foo bar", Some(Class::Placed)),
            ("tasks/foo/foo-bar.md", "foobar", Some(Class::Whole)),
            ("tasks/foo/foo-bar-2.md", "foobar", Some(Class::Run)),
        ] {
            let rows = named(&[path.to_owned()], find, false);
            let file = rows.iter().find(|row| row.shown.of == SearchNamed::File);
            assert_eq!(file.map(|row| row.rank.class), fits, "{path} for {find}");
        }
    }

    #[test]
    fn a_word_with_one_mistake_or_two_in_a_long_one_is_like_another() {
        for (typed, word, like) in [
            ("mermiad", "mermaid", true),
            ("mermad", "mermaid", true),
            ("mermaaid", "mermaid", true),
            ("mermeid", "mermaid", true),
            ("mreamid", "mermaid", false),
            ("housewaden", "housewarden", true),
            ("hosewaden", "housewarden", true),
            ("hsewaden", "housewarden", false),
            ("nermaid", "mermaid", false),
            ("mre", "mer", false),
            ("plna", "plan", true),
            ("plan1", "plan2", false),
            ("\u{e9}t\u{e9}s", "\u{e9}t\u{e9}", true),
        ] {
            assert_eq!(is_like(typed, word), like, "{typed} for {word}");
        }
    }

    /// Paths of files a few folders down, their names of few words, so that many are alike.
    fn paths() -> impl Strategy<Value = Vec<String>> {
        let name = "(plan|lead|old-mail|mailbox|Page_check|\u{8bf4}\u{660e}|a b)(-(plan|box|2))?";
        let path = (prop::collection::vec(name, 1..4), name, "(\\.md|\\.html)?");
        let path = path.prop_map(|(folders, name, ending)| {
            format!("tasks/{}/{name}{ending}", folders.join("/"))
        });
        prop::collection::btree_set(path, 1..12).prop_map(|paths| {
            // A file is no folder of another.
            let is_file = |path: &&String| {
                let within = format!("{path}/");
                !paths.iter().any(|other| other.starts_with(&within))
            };
            paths.iter().filter(is_file).cloned().collect()
        })
    }

    proptest! {
        #[test]
        fn a_name_typed_whole_is_above_every_other_class(
            paths in paths(), at in any::<prop::sample::Index>(),
        ) {
            let name = at.get(&paths).rsplit('/').next().unwrap();
            let rows = named(&paths, name, false);
            let first = rows.first().unwrap();
            prop_assert_eq!(first.rank.class, Class::Whole);
            prop_assert!(rows.is_sorted_by_key(|row| row.rank.class));
            let own = rows.iter().find(|row| row.shown.name == name).unwrap();
            prop_assert_eq!(own.rank.class, Class::Whole);
        }

        #[test]
        fn nothing_has_two_rows_and_those_gathered_are_counted_once(
            paths in paths(), find in "(plan|mail|lead page|b|check)", is_like in any::<bool>(),
        ) {
            let mut rows = named(&paths, &find, is_like);
            let keys: HashSet<_> = rows.iter().map(|row| row.rank.key.clone()).collect();
            prop_assert_eq!(keys.len(), rows.len());
            let all = u64::try_from(rows.len()).unwrap();
            gather(&mut rows);
            prop_assert_eq!(rows.iter().map(|row| 1 + row.shown.alike).sum::<u64>(), all);
        }

        #[test]
        fn whatever_is_typed_has_an_answer(paths in paths(), find in "[ -~\u{201c}\u{201d}\u{e9}\u{130}\u{8bf4}]{1,12}") {
            for is_like in [false, true] {
                let rows = named(&paths, &find, is_like);
                prop_assert!(rows.is_sorted_by(|a, b| a.rank < b.rank));
            }
        }
    }
}
