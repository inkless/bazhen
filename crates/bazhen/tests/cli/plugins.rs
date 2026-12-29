//! `bazhen plugins example`, which asks no daemon and writes a folder of files.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use crate::support::{Ran, Res, Scene};

const EXAMPLE: [&str; 3] = ["plugins", "example", "jira-links"];

fn plugins(s: &Scene) -> PathBuf {
    s.home.join("config/plugins")
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// The name of each entry of `dir`, hidden ones too, in order.
fn names(dir: &Path) -> Res<Vec<String>> {
    let entries = fs::read_dir(dir)?;
    let mut names = entries
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<Res<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

#[test]
fn plugins_example_writes_the_folder_the_docs_show_and_says_where_and_what_comes_next() -> Res<()> {
    let s = Scene::new()?;
    let ran = s.bazhen(&EXAMPLE)?;
    let at = plugins(&s).join("jira-links");
    let said = format!(
        "jira-links is in {}\nNext, put in your Jira site's address and your token. The comments in \
         its two files, plugin.toml and links.sh, say what goes where; docs/plugins.md says more.\n",
        text(&at)
    );
    assert_eq!((ran.code, ran.stdout, ran.stderr.as_str()), (0, said, ""));
    assert_eq!(names(&plugins(&s))?, ["jira-links"]);
    assert_eq!(names(&at)?, ["links.sh", "plugin.toml"]);
    let shown =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/plugins/jira-links");
    for file in ["links.sh", "plugin.toml"] {
        let mode = |dir: &Path| -> Res<bool> {
            Ok(fs::metadata(dir.join(file))?.permissions().mode() & 0o100 != 0)
        };
        assert_eq!(fs::read(at.join(file))?, fs::read(shown.join(file))?);
        assert_eq!(mode(&at)?, mode(&shown)?, "{file}");
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

#[test]
fn plugins_example_writes_into_the_home_of_home_and_through_a_linked_plugins_folder() -> Res<()> {
    let s = Scene::new()?;
    let (other, kept) = (s.root.join("other"), s.root.join("kept"));
    fs::create_dir_all(other.join("config"))?;
    fs::create_dir(&kept)?;
    symlink(&kept, other.join("config/plugins"))?;
    let home = text(&other);
    let ran = s.bazhen(&[&EXAMPLE[..], &["--home", &home]].concat())?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(names(&kept)?, ["jira-links"]);
    assert!(!plugins(&s).exists());
    Ok(())
}

#[test]
fn plugins_example_writes_over_nothing_of_its_name() -> Res<()> {
    let s = Scene::new()?;
    let at = plugins(&s).join("jira-links");
    let refused = Ran {
        code: 1,
        stdout: String::new(),
        stderr: format!(
            "{} is there already, and nothing was written. Move it away first.\n",
            text(&at)
        ),
    };
    fs::create_dir_all(&at)?;
    assert_eq!(s.bazhen(&EXAMPLE)?, refused, "an empty folder");
    assert_eq!(names(&at)?, [""; 0]);
    fs::write(at.join("links.sh"), "mine")?;
    assert_eq!(s.bazhen(&EXAMPLE)?, refused, "a folder");
    assert_eq!(fs::read_to_string(at.join("links.sh"))?, "mine");
    fs::remove_dir_all(&at)?;
    fs::write(&at, "mine")?;
    assert_eq!(s.bazhen(&EXAMPLE)?, refused, "a file");
    assert_eq!(fs::read_to_string(&at)?, "mine");
    fs::remove_file(&at)?;
    symlink("nowhere", &at)?;
    assert_eq!(s.bazhen(&EXAMPLE)?, refused, "a link");
    assert_eq!(fs::read_link(&at)?, Path::new("nowhere"));
    assert_eq!(names(&plugins(&s))?, ["jira-links"]);
    Ok(())
}

#[test]
fn plugins_example_names_those_there_are_for_an_unknown_name_or_none() -> Res<()> {
    let s = Scene::new()?;
    let unknown = s.bazhen(&["plugins", "example", "../x"])?;
    assert_eq!(unknown.code, 2);
    assert_eq!(
        unknown.stderr,
        "there is no example ../x, only: jira-links\n"
    );
    let none = s.bazhen(&["plugins", "example"])?;
    assert_eq!(none.code, 2);
    let needs = "plugins example needs a name: jira-links\nusage: bazhen plugins example <name>";
    assert!(none.stderr.starts_with(needs), "{}", none.stderr);
    assert!(!plugins(&s).exists());
    Ok(())
}
