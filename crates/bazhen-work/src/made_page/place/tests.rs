use std::fs;
use std::os::unix::fs::symlink;

use bazhen_daemon::testing::TempDir;

use super::*;

fn projects() -> Vec<Named> {
    let named = |name: &str| Named {
        name: name.to_owned(),
        folder: String::new(),
    };
    vec![named("website"), named("Home Lab"), named("a/b")]
}

/// Where `page` leads, by its name alone.
fn at(page: &str) -> Result<String, String> {
    let projects = projects();
    named(&projects, page).map(|(project, at)| format!("{}: {}", project.name, at.display()))
}

#[test]
fn a_page_may_stand_in_a_project_s_folder_and_a_task_s_and_notes_still_not() {
    let home = folder(Path::new(""), "Home Lab");
    let home = home.display();
    for (page, leads) in [
        (
            "website/status.html",
            "website: projects/website/status.html".to_owned(),
        ),
        (
            "Website/tasks/WEB-1/a b.html",
            "website: projects/website/tasks/WEB-1/a b.html".to_owned(),
        ),
        ("home lab/x/y.html", format!("Home Lab: {home}/x/y.html")),
    ] {
        assert_eq!(at(page), Ok(leads), "{page}");
    }
    let notes = |asked| crate::notes_folder::found(&projects(), asked);
    assert!(notes("website/research").is_ok());
    assert!(notes("website").is_err());
    assert!(notes("website/tasks/WEB-1").is_err());
}

#[test]
fn a_page_that_can_t_be_made_says_what_is_wrong_with_it() {
    for (page, why) in [
        ("webiste/a.html", "no project is called \"webiste\""),
        ("/a.html", "no project is called \"\""),
        (
            "projects/website/a.html",
            "\"projects/website/a.html\" starts with no project's name: leave out projects/",
        ),
        (
            "website",
            "\"website\" names no file: write one in website, as website/status.html",
        ),
        ("website/a.txt", "\"website/a.txt\" doesn't end in .html"),
        (
            "website/../a.html",
            "\"website/../a.html\" can't be a page: no name in it may be empty or start with a dot",
        ),
        (
            "website/x//.html",
            "\"website/x//.html\" can't be a page: no name in it may be empty or start with a dot",
        ),
        (
            "website/node_modules/a.html",
            "\"website/node_modules/a.html\" is in a folder that tools fill, which no list shows: \
             name another",
        ),
        (
            "website/a\\b.html",
            "\"website/a\\\\b.html\" can't be a page: it has a backslash in it",
        ),
    ] {
        assert_eq!(at(page), Err(why.to_owned()), "{page}");
    }
    let named = |name: usize| at(&format!("website/x/{}.html", "é".repeat(name)));
    assert!(named(122).is_ok());
    let long = named(123).unwrap_err();
    let why = "can't be a page: the name of its file is longer than 250 bytes";
    assert!(long.ends_with(why), "{long}");
}

/// A notebook with the folder of a project, and what finds folders in it.
struct Notebook {
    dir: TempDir,
    folders: Folders,
}

const STATUS: &str = "projects/website/status.html";

impl Notebook {
    fn new(name: &str) -> Self {
        let dir = TempDir::try_new(name).unwrap();
        fs::create_dir_all(dir.path().join("projects/website")).unwrap();
        let folders = Folders::new(Some(folder), dir.path(), Skips::default());
        Self { dir, folders }
    }

    fn path(&self, below: &str) -> PathBuf {
        self.dir.path().join(below)
    }

    fn way(&self, at: &str) -> Result<Way, String> {
        Way::to(&self.folders, Path::new(at))
    }
}

#[test]
fn writes_nothing_where_a_folder_swapped_for_a_link_leads() {
    let notebook = Notebook::new("page-swapped");
    let (project, elsewhere) = (
        notebook.path("projects/website"),
        notebook.path("elsewhere"),
    );
    fs::create_dir(&elsewhere).unwrap();
    let way = notebook.way(STATUS).unwrap();
    way.put("<p>before</p>").unwrap();
    // Looked at while it is a folder, then swapped before the writing.
    let way = notebook.way(STATUS).unwrap();
    fs::rename(&project, notebook.path("projects/moved")).unwrap();
    symlink(&elsewhere, &project).unwrap();
    assert!(way.put("<p>after</p>").is_err());
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    let before = fs::read_to_string(notebook.path("projects/moved/status.html"));
    assert_eq!(before.unwrap(), "<p>before</p>");
}

#[test]
fn a_page_is_made_in_place_of_the_one_before_and_no_folder_is_made_for_it() {
    let notebook = Notebook::new("page-put");
    let way = notebook.way(STATUS).unwrap();
    let none = way.made().unwrap();
    way.put("<p>one</p>").unwrap();
    way.put("<p>two</p>").unwrap();
    assert!(none.is_none() && way.made().unwrap().is_some());
    assert_eq!(fs::read_to_string(way.whole()).unwrap(), "<p>two</p>");
    let gone = notebook.way("projects/website/later/a.html").unwrap();
    assert_eq!(
        gone.put("<p>x</p>"),
        Err("the notebook has no folder \"projects/website/later\": make it first".to_owned())
    );
    assert!(!notebook.path("projects/website/later").exists());
}

#[test]
fn a_link_or_a_folder_in_a_page_s_place_and_a_link_on_the_way_are_refused() {
    let notebook = Notebook::new("page-links");
    fs::write(notebook.path("other.html"), "mine").unwrap();
    symlink(notebook.path("other.html"), notebook.path(STATUS)).unwrap();
    fs::create_dir(notebook.path("projects/website/folder.html")).unwrap();
    symlink(
        notebook.path("projects/website"),
        notebook.path("projects/led"),
    )
    .unwrap();
    let why = |at: &str| notebook.way(at).map(|_| ()).unwrap_err();
    for at in [STATUS, "projects/website/folder.html"] {
        let is = format!("\"{at}\" is a link or a folder: name another");
        assert_eq!(why(at), is);
    }
    assert_eq!(
        why("projects/led/a.html"),
        "a part of the path of \"projects/led/a.html\" is a link or a file: name another"
    );
    assert_eq!(
        fs::read_to_string(notebook.path("other.html")).unwrap(),
        "mine"
    );
}
