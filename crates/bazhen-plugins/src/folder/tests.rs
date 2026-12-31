use std::fs;
use std::os::unix::fs::symlink;

use super::super::toml::tests::KNOWN;
use super::*;
use crate::testing::TempDir;

const ABOUT_ALERTS: &str = "api = \"0.1\"\ntitle = \"T\"\n[alerts]\nrun = \"send.sh\"\n";
const SEND: &str = "#!/bin/sh\n";

/// A folder that is a plugin of two files, and what reads it.
pub(crate) struct Folder(TempDir);

impl Folder {
    pub(crate) fn new(name: &str) -> Self {
        let dir = Self(TempDir::new(name));
        fill(&dir.at("p"));
        dir
    }

    fn at(&self, path: &str) -> PathBuf {
        // As it is on a Mac, where the folder for such things is behind a link.
        self.0.path().canonicalize().unwrap().join(path)
    }

    fn put(&self, path: &str, bytes: &[u8]) {
        let at = self.at("p").join(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, bytes).unwrap();
    }

    fn read(&self) -> Result<Plugin, String> {
        plugin_in("p", &self.at("p"), &[], &KNOWN, ANYWHERE)
    }

    /// How many files it is read with, or why it isn't.
    fn count(&self) -> Result<usize, String> {
        self.read().map(|plugin| plugin.whole.files.len())
    }
}

/// Where every page leads, for a test that is of something else.
pub(crate) const ANYWHERE: Place<'static> = &|_, page| Ok(page.to_owned());

/// Gives the plugin in `folder` the part that makes pages.
pub(crate) fn also_links(folder: &Path) {
    let about = format!("{ABOUT_ALERTS}[links]\nrun = \"send.sh\"\n");
    fs::write(folder.join(ABOUT), about).unwrap();
}

/// Makes `folder` a plugin of two files.
pub(crate) fn fill(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(ABOUT), ABOUT_ALERTS).unwrap();
    fs::write(folder.join("send.sh"), SEND).unwrap();
    mark(&folder.join("send.sh"), 0o755);
}

fn mark(file: &Path, mode: u32) {
    fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn reads_each_file_below_it_with_its_text_and_mark() {
    let folder = Folder::new("plugin-reads");
    folder.put("lib/words.txt", "é\n".as_bytes());
    let plugin = folder.read().unwrap();
    let files: Vec<_> = plugin
        .whole
        .files
        .iter()
        .map(|(path, file)| (path.as_str(), file.text.as_str(), file.is_program))
        .collect();
    assert_eq!(
        files,
        [
            ("lib/words.txt", "é\n", false),
            (ABOUT, ABOUT_ALERTS, false),
            ("send.sh", SEND, true),
        ]
    );
    assert_eq!((plugin.title.as_str(), plugin.whole.leads_to), ("T", None));
}

#[test]
fn reads_32_files_and_not_one_more() {
    let folder = Folder::new("plugin-32");
    for n in 2..32 {
        folder.put(&format!("{}/{n}", n % 3), b"");
    }
    assert_eq!(folder.count(), Ok(32));
    folder.put("33rd", b"");
    let more = "it holds more than 32 files, and a person must be able to read all of them";
    let more = Err(more.to_owned());
    assert_eq!(folder.count(), more);
    fs::remove_file(folder.at("p/33rd")).unwrap();
    symlink("send.sh", folder.at("p/33rd")).unwrap();
    assert_eq!(folder.count(), more, "a link counts too");
}

#[test]
fn reads_a_file_of_64_kib_and_not_one_byte_more() {
    let folder = Folder::new("plugin-64k");
    folder.put("words", &vec![b'a'; 65536]);
    assert_eq!(folder.count(), Ok(3));
    folder.put("words", &vec![b'a'; 65537]);
    assert_eq!(
        folder.count(),
        Err("words: it is over 65536 bytes".to_owned())
    );
}

#[test]
fn leaves_out_what_is_hidden_or_filled_by_a_tool_and_neither_counts_nor_enters_it() {
    let folder = Folder::new("plugin-left-out");
    for n in 0..40 {
        folder.put(&format!("node_modules/{n}.js"), &[0xff]);
    }
    for path in [
        ".git/HEAD",
        "lib/__pycache__/a",
        "target/a",
        "venv/bin/python",
        ".env",
    ] {
        folder.put(path, &[0xff]);
    }
    symlink("/", folder.at("p/.away")).unwrap();
    assert_eq!(folder.count(), Ok(2));
    let plugin = folder.read().unwrap();
    assert_eq!(
        plugin.passed_over,
        [
            ".away",
            ".env",
            ".git",
            "lib/__pycache__",
            "node_modules",
            "target",
            "venv"
        ]
    );
}

#[test]
fn refuses_a_link_inside_it_to_a_file_or_a_folder() {
    for to in ["send.sh", "/"] {
        let folder = Folder::new("plugin-link");
        symlink(to, folder.at("p/other")).unwrap();
        let said = "other is a link, and a plugin holds only files of its own";
        assert_eq!(folder.count(), Err(said.to_owned()), "{to}");
    }
}

#[test]
fn follows_the_folder_itself_and_says_where_it_leads() {
    let folder = Folder::new("plugin-followed");
    let link = folder.at("link");
    symlink(folder.at("p"), &link).unwrap();
    let plugin = plugin_in("p", &link, &[], &KNOWN, ANYWHERE).unwrap();
    assert_eq!(plugin.whole.folder, link.to_str().unwrap());
    assert_eq!(plugin.whole.leads_to.as_deref(), folder.at("p").to_str());
    fs::remove_dir_all(folder.at("p")).unwrap();
    let gone = format!("there is no folder at {}", link.display());
    assert_eq!(plugin_in("p", &link, &[], &KNOWN, ANYWHERE), Err(gone));
}

#[test]
fn refuses_a_file_a_person_cant_read_all_of() {
    let folder = Folder::new("plugin-unreadable");
    folder.put("words", b"a\xff");
    assert_eq!(folder.count(), Err("words: it isn't UTF-8 text".to_owned()));
    folder.put("words", "a\nb\u{202e}".as_bytes());
    let hides = "holds a character that doesn't show: U+202E";
    assert_eq!(folder.count(), Err(format!("words: line 2 {hides}")));
    for c in [
        '\r',
        '\u{1b}',
        '\u{a0}',
        '\u{34f}',
        '\u{1160}',
        '\u{2003}',
        '\u{2800}',
        '\u{3000}',
        '\u{3164}',
        '\u{fe0f}',
        '\u{ffa0}',
        '\u{e0100}',
    ] {
        folder.put("words", format!("a\t\u{e9}\n{c}\n").as_bytes());
        let hides = format!(
            "holds a character that doesn't show: U+{:04X}",
            u32::from(c)
        );
        assert_eq!(folder.count(), Err(format!("words: line 2 {hides}")));
    }
    folder.put("words", b"");
    folder.put("a\u{202e}b", b"");
    assert_eq!(
        folder.count(),
        Err(format!("the name of a file in it {hides}"))
    );
}

#[test]
fn says_that_it_has_no_plugin_toml_whatever_else_is_in_it() {
    let folder = Folder::new("plugin-none");
    fs::remove_file(folder.at("p").join(ABOUT)).unwrap();
    for n in 0..40 {
        folder.put(&n.to_string(), &[0xff]);
    }
    assert_eq!(folder.count(), Err("it has no plugin.toml".to_owned()));
}

#[test]
fn a_reason_names_plugin_toml_once_whatever_a_key_of_it_is_called() {
    let folder = Folder::new("plugin-names-toml");
    let why = |text: &str| {
        folder.put(ABOUT, text.as_bytes());
        folder.count().unwrap_err()
    };
    assert_eq!(
        why("api = \"0.2\"\n"),
        "its plugin.toml is for api 0.2 and this Bazhen takes 0.1: see bazhen docs plugins"
    );
    assert_eq!(why("api = \"0.1\"\n"), "plugin.toml: it has no title");
    let of_a_key = why(&format!("{ABOUT_ALERTS}\"its plugin.toml \" = 1\n"));
    assert!(of_a_key.starts_with("plugin.toml: "), "{of_a_key}");
}

#[test]
fn runs_only_a_file_of_its_own_that_is_marked_as_a_program_and_starts_with_what_runs_it() {
    let folder = Folder::new("plugin-run");
    let why = |run: &str| {
        folder.put(ABOUT, ABOUT_ALERTS.replace("send.sh", run).as_bytes());
        folder.count()
    };
    folder.put(".hidden.sh", SEND.as_bytes());
    folder.put("plain.sh", SEND.as_bytes());
    folder.put("words.sh", b"echo\n");
    mark(&folder.at("p/.hidden.sh"), 0o755);
    mark(&folder.at("p/words.sh"), 0o755);
    for other in ["gone.sh", "../p/send.sh", "./send.sh", ".hidden.sh", ""] {
        let said = format!("\"{other}\", which [alerts] runs, isn't one of the plugin's files");
        assert_eq!(why(other), Err(said));
    }
    assert_eq!(
        why("plain.sh"),
        Err("\"plain.sh\", which [alerts] runs, isn't marked as a program: make it one with chmod +x".to_owned())
    );
    assert_eq!(
        why("words.sh"),
        Err("\"words.sh\", which [alerts] runs, doesn't start with #! and what runs it".to_owned())
    );
}

/// Each change is to one field that a person confirms.
#[test]
fn the_fingerprint_changes_with_each_thing_a_person_confirms() {
    let folder = Folder::new("plugin-fingerprint");
    folder.put("b", b"text");
    also_links(&folder.at("p"));
    let of = |name: &str, at: &str, pages: &[&str]| {
        let pages: Vec<_> = pages.iter().map(|&page| page.to_owned()).collect();
        plugin_in(name, &folder.at(at), &pages, &KNOWN, ANYWHERE)
            .unwrap()
            .fingerprint
    };
    let now = || of("p", "p", &[]);
    let first = now();
    let mut seen = vec![first.clone(), of("q", "p", &[]), of("p", "p", &["a", "b"])];
    seen.push(of("p", "p", &["ab"]));
    symlink(folder.at("p"), folder.at("link")).unwrap();
    seen.push(of("p", "link", &[]));
    mark(&folder.at("p/b"), 0o755);
    seen.push(now());
    mark(&folder.at("p/b"), 0o644);
    folder.put("b", b"texts");
    seen.push(now());
    fs::rename(folder.at("p/b"), folder.at("p/c")).unwrap();
    folder.put("c", b"text");
    seen.push(now());
    fs::rename(folder.at("p/c"), folder.at("p/b")).unwrap();
    assert_eq!(now(), first, "the same again");
    fs::rename(folder.at("p"), folder.at("moved")).unwrap();
    seen.push(of("p", "moved", &[]));
    fs::remove_file(folder.at("link")).unwrap();
    symlink(folder.at("moved"), folder.at("link")).unwrap();
    seen.push(of("p", "link", &[]));
    let different: std::collections::BTreeSet<_> = seen.iter().collect();
    assert_eq!(different.len(), seen.len(), "{seen:#?}");
}

#[test]
fn pages_past_the_most_or_without_a_page_part_can_t_be_confirmed() {
    let folder = Folder::new("plugin-pages");
    let place = |_: &PluginPart, page: &str| match page {
        "gone" => Err("no project is called gone".to_owned()),
        page => Ok(page.to_owned()),
    };
    let with = |pages: &[String]| {
        let read = plugin_in("p", &folder.at("p"), pages, &KNOWN, &place);
        read.map(|plugin| plugin.whole.pages.len())
    };
    let pages = |n: usize| (0..n).map(|n| format!("{n}.html")).collect::<Vec<_>>();
    let without = with(&pages(1));
    also_links(&folder.at("p"));
    assert_eq!(
        [
            without,
            with(&pages(16)),
            with(&pages(17)),
            with(&["a".to_owned(), "gone".to_owned()]),
        ],
        [
            Err("config.toml gives it pages, and its plugin.toml has no [links]".to_owned()),
            Ok(16),
            Err("config.toml gives it 17 pages, and a plugin makes at most 16".to_owned()),
            Err("no project is called gone".to_owned()),
        ]
    );
}

/// The digest was worked out apart from this code. One that comes out otherwise would stop every
/// plugin a person confirmed, until they confirm it again, and leave its copy behind under the old
/// name.
#[test]
fn the_fingerprint_of_a_plugin_stays_what_it_was_when_it_was_confirmed() {
    let file = |text: &str, is_program| PluginFile {
        text: text.to_owned(),
        is_program,
    };
    let about = "api = \"0.1\"\ntitle = \"Tickets\"\n[alerts]\nrun = \"send.sh\"\n";
    let plugin = WholePlugin {
        name: "tickets".to_owned(),
        folder: "/home/ann/plugins/tickets".to_owned(),
        leads_to: Some("/home/ann/work/tickets".to_owned()),
        files: [
            ("send.sh".to_owned(), file("#!/bin/sh\necho é\n", true)),
            (ABOUT.to_owned(), file(about, false)),
        ]
        .into(),
        pages: ["notes", "work"]
            .map(|page| PluginPage {
                page: page.to_owned(),
                leads_to: format!("in/{page}"),
            })
            .into(),
    };
    assert_eq!(
        fingerprint(&plugin),
        "5515ebb28b4070eb014910c926e0237c6df6f3fb76ed292b4fbc68641f231835"
    );
    let without = WholePlugin {
        pages: Vec::new(),
        ..plugin
    };
    assert_eq!(
        fingerprint(&without),
        "81490064c3e766130399f68659606fb33b25f354d42b07e41fa687b1215b97a4"
    );
}

/// One file whose text holds what the other plugin's second file would add to the input.
#[test]
fn no_text_passes_for_the_start_of_another_file() {
    let file = |text: &str| PluginFile {
        text: text.to_owned(),
        is_program: false,
    };
    let with = |files: &[(&str, &str)]| {
        let plugin = WholePlugin {
            name: "p".to_owned(),
            folder: "/p".to_owned(),
            leads_to: None,
            files: files
                .iter()
                .map(|&(path, text)| (path.to_owned(), file(text)))
                .collect(),
            pages: Vec::new(),
        };
        fingerprint(&plugin)
    };
    assert_ne!(with(&[("a", "x0:1:b1:y")]), with(&[("a", "x"), ("b", "y")]));
    assert_ne!(with(&[("a", "bc")]), with(&[("ab", "c")]));
}

#[test]
fn a_files_text_is_shown_by_its_length_alone() {
    let folder = Folder::new("plugin-debug");
    folder.put("words", b"s3cret");
    let shown = format!("{:?}", folder.read().unwrap());
    assert!(shown.contains("text: 6"), "{shown}");
    assert!(!shown.contains("s3cret"), "{shown}");
}

/// Its `[links]` is checked by the layer that brings the part, so here any value of its keys is.
#[test]
fn each_example_for_links_can_be_used_and_holds_two_files() {
    let links = PluginPart {
        name: "links",
        keys: &["every_minutes", "patterns"],
        check: |_| Ok(()),
        both_want: |_, _| false,
        leads_to: None,
    };
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/plugins");
    for name in ["github-links", "jira-links"] {
        let folder = examples.canonicalize().unwrap().join(name);
        let plugin = plugin_in(name, &folder, &[], &[links], ANYWHERE);
        let holds = plugin.map(|plugin| {
            let files: Vec<_> = plugin.whole.files.into_keys().collect();
            (plugin.parts[0].run.clone(), files, plugin.passed_over)
        });
        let files = vec!["links.sh".to_owned(), ABOUT.to_owned()];
        assert_eq!(
            holds,
            Ok(("links.sh".to_owned(), files, Vec::new())),
            "{name}"
        );
    }
}
