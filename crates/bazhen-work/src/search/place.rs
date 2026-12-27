//! A file found by where it is: its path from its folder's name on, or from further up, to the disk's
//! own top. Each name on the way may be written by its start alone, and its dashes, underscores, dots
//! and case don't count. A path inside a folder, as `pictures/index.html`, is a place in each folder
//! that has it. The web app's Go to finds a file so too, in `apps/web/src/subjects/place.ts`.

use super::words::folded;

/// How well a file fits the place written, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Fit {
    /// It is that place.
    Whole,
    /// Its path ends in that place, which names no folder.
    Inside,
    /// It is once more is written.
    Begun,
    /// Some names below its folder's are written by their starts alone.
    Shortened,
    /// Its folder's name is too, or one above it.
    FolderShortened,
}

/// `name` as one is compared with another.
pub(crate) fn plain(name: &str) -> String {
    let low = folded(name);
    let plain = low.replace(['-', '_', '.'], "");
    // One of nothing else, as `..`, would be the start of every other.
    if plain.is_empty() { low } else { plain }
}

/// The names in `path`.
fn parts(path: &str) -> Vec<String> {
    let parts = path.split('/').filter(|part| !part.is_empty());
    parts.map(plain).collect()
}

/// Whether each of `some` starts the one of `others` at its place.
fn start(some: &[String], others: &[String]) -> bool {
    some.len() <= others.len() && some.iter().zip(others).all(|(a, b)| b.starts_with(a))
}

/// How well the names of `path` fit those `written`, which start them.
fn fit(written: &[String], path: &[String], whole: Fit) -> Option<Fit> {
    if !start(written, path) {
        return None;
    }
    let on_the_way = written
        .split_last()
        .map_or(written, |(_, on_the_way)| on_the_way);
    Some(if !path.starts_with(on_the_way) {
        Fit::Shortened
    } else if path == written {
        whole
    } else {
        Fit::Begun
    })
}

/// Whether `way` leads to the folder at `dir`: by the end of its place, answering false where a name
/// is written by its start alone; or by all of it, with what is above the notebook on the disk.
fn leads(way: &[String], dir: &[String]) -> Option<bool> {
    if dir.is_empty() {
        return None;
    }
    if let Some(above) = dir.len().checked_sub(way.len()) {
        let end = dir.get(above..)?;
        return start(way, end).then_some(way == end);
    }
    let above = way.strip_suffix(dir)?;
    // The tasks in no project have a folder of the name that each project's have.
    let of_project = dir.first().is_some_and(|top| top == "tasks")
        && matches!(above, [.., projects, _] if projects == "projects");
    (!of_project).then_some(true)
}

/// A place as it was written.
pub(crate) struct Written(Vec<String>);

impl Written {
    /// `find` as a place; none where it has no `/`, or nothing else.
    pub(crate) fn of(find: &str) -> Option<Self> {
        let parts = parts(find);
        (find.contains('/') && !parts.is_empty()).then_some(Self(parts))
    }

    /// Whether it is the folder's at one of `dirs`, whole.
    pub(crate) fn is_folder(&self, dirs: &[String]) -> bool {
        let mut dirs = dirs.iter().map(|dir| parts(dir));
        dirs.any(|dir| leads(&self.0, &dir) == Some(true))
    }

    /// What is written below the folder at one of `dirs`, in each way it leads there.
    pub(crate) fn below(&self, dirs: &[String]) -> Below<'_> {
        let ways = dirs.iter().flat_map(|dir| {
            let dir = parts(dir);
            (1..self.0.len()).filter_map(move |at| {
                let (way, rest) = self.0.split_at_checked(at)?;
                Some((leads(way, &dir)?, rest))
            })
        });
        Below {
            all: &self.0,
            ways: ways.collect(),
        }
    }
}

/// What is written, seen from one folder.
pub(crate) struct Below<'a> {
    all: &'a [String],
    /// What is below it in each way that leads to it, and whether that is written whole.
    ways: Vec<(bool, &'a [String])>,
}

impl Below<'_> {
    /// How well the file at `path` in the folder fits, by its folder's name or by its path alone.
    pub(crate) fn fit(&self, path: &str) -> Option<Fit> {
        let path = parts(path);
        let by_folder = self.ways.iter().filter_map(|(is_whole, rest)| {
            let fit = fit(rest, &path, Fit::Whole)?;
            Some(if *is_whole { fit } else { Fit::FolderShortened })
        });
        let inside = (0..path.len()).filter_map(|at| fit(self.all, path.get(at..)?, Fit::Inside));
        by_folder.chain(inside).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(find: &str, dir: &str, path: &str) -> Option<Fit> {
        Written::of(find)?.below(&[dir.to_owned()]).fit(path)
    }

    #[test]
    fn a_place_fits_by_as_much_of_the_way_as_is_written_and_by_the_starts_of_its_names() {
        let own = |find| fit(find, "projects/lark/tasks/LK-214", "pictures/index.html");
        for (find, fits) in [
            ("LK-214/pictures/index.html", Some(Fit::Whole)),
            ("/lk214/Pictures/index_html/", Some(Fit::Whole)),
            (
                "~/n/projects/lark/tasks/LK-214/pictures/index.html",
                Some(Fit::Whole),
            ),
            ("LK-214/pictures", Some(Fit::Begun)),
            ("tasks/LK-214/pictures/ind", Some(Fit::Begun)),
            ("LK214/pic/index.html", Some(Fit::Shortened)),
            ("LK21/pictures/index.html", Some(Fit::FolderShortened)),
            (
                "la/tasks/LK-214/pictures/index.html",
                Some(Fit::FolderShortened),
            ),
            ("LK-214/index.html", None),
            ("LK-214/tures/index.html", None),
            ("K-214/pictures/index.html", None),
            ("LK-214/pictures/index.html/more", None),
            ("lark/LK-214/pictures", None),
            ("../pictures/index.html", None),
            ("~/n/projects/la/tasks/LK-214/pictures/index.html", None),
            ("pictures/index.html", Some(Fit::Inside)),
            ("/index.html", Some(Fit::Inside)),
            ("/pictures/", Some(Fit::Begun)),
            ("pic/index.html", Some(Fit::Shortened)),
            ("tures/index.html", None),
            ("tasks/LK-214", None),
            ("LK-214", None),
            ("/", None),
        ] {
            assert_eq!(own(find), fits, "{find}");
        }
        assert_eq!(fit("a/b.md", "", "a/b.md"), Some(Fit::Inside));
    }

    #[test]
    fn a_folder_of_no_project_isn_t_the_one_of_its_name_in_a_project() {
        let whole = "/n/projects/lark/tasks/notes/a.md";
        assert_eq!(fit(whole, "tasks/notes", "a.md"), None);
        assert_eq!(
            fit("/n/tasks/notes/a.md", "tasks/notes", "a.md"),
            Some(Fit::Whole)
        );
    }
}
