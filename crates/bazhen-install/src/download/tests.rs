use std::collections::BTreeMap;
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bazhen_client::sha256::sha256;

use super::*;
use crate::places::Places;
use crate::testing::{TempDir, archived, names};

const SYSTEM: &str = "x86_64-unknown-linux-gnu";
const SUMS_AT: &str = "/download/v0.2.0/SHA256SUMS";
const ARCHIVE_AT: &str = "/download/v0.2.0/bazhen-0.2.0-x86_64-unknown-linux-gnu.tar.gz";

fn version() -> Released {
    Released::parse("0.2.0").unwrap()
}

/// A server on this computer in GitHub's place, which keeps the path of each request it got.
struct StandIn {
    port: u16,
    got: Arc<Mutex<Vec<String>>>,
}

impl StandIn {
    /// One that gives each request, by its path, to `answers`, with the connection to answer on.
    fn with(answers: impl Fn(&str, &mut TcpStream) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let got = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&got);
        // It ends with the test's process.
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let mut connection = connection.unwrap();
                let (mut head, mut byte) = (Vec::new(), [0]);
                while !head.ends_with(b"\r\n\r\n") && connection.read(&mut byte).unwrap() == 1 {
                    head.extend(byte);
                }
                let head = String::from_utf8(head).unwrap();
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                kept.lock().unwrap().push(path.clone());
                answers(&path, &mut connection);
            }
        });
        Self { port, got }
    }

    /// One that has `files`, by their paths, each stored elsewhere on it as GitHub stores them.
    fn having(files: BTreeMap<&'static str, Vec<u8>>) -> Self {
        Self::with(move |path, connection| {
            let stored = path.strip_prefix("/stored");
            match (stored, files.get(stored.unwrap_or(path))) {
                (Some(_), Some(file)) => send(connection, 200, "", file),
                (None, Some(_)) => {
                    let to = format!("Location: /stored{path}\r\n");
                    send(connection, 302, &to, b"Moved, and this is no file.");
                }
                (_, None) => send(connection, 404, "", b"Not Found"),
            }
        })
    }

    fn source(&self) -> Source {
        Source::here(self.port, Duration::from_mins(1))
    }

    fn got(&self) -> Vec<String> {
        self.got.lock().unwrap().clone()
    }
}

/// What the other end does with it is the other end's: a curl that has enough hangs up.
fn send(connection: &mut TcpStream, status: u16, headers: &str, body: &[u8]) {
    let length = body.len();
    let head = format!(
        "HTTP/1.1 {status} It\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    let _ = connection.write_all(&[head.as_bytes(), body].concat());
}

/// The archive of 0.2.0, whose files say `text`.
fn archive(text: &str) -> Vec<u8> {
    archived(&folder_name(version(), SYSTEM), text).zipped()
}

/// The files of a release: `archive`, and the sum of `summed`.
fn release(archive: Vec<u8>, summed: &[u8]) -> BTreeMap<&'static str, Vec<u8>> {
    let sums = format!(
        "{}  {}\n",
        hex(&sha256(summed)),
        archive_name(version(), SYSTEM)
    );
    BTreeMap::from([(SUMS_AT, sums.into()), (ARCHIVE_AT, archive)])
}

/// What comes of getting 0.2.0 from `source` into the install at `places`.
fn fetched(places: &Places, source: &Source) -> Result<Put, String> {
    let install = Install::begin(places).unwrap();
    let put = install.fetch(source, version(), SYSTEM);
    put.map_err(|why| why.to_string())
}

#[test]
fn puts_a_release_there_whole_and_not_in_use_then_asks_for_it_no_more() {
    let dir = TempDir::new("fetched");
    let places = Places::of_home(dir.path());
    let archive = archive("new");
    let github = StandIn::having(release(archive.clone(), &archive));
    assert_eq!(fetched(&places, &github.source()), Ok(Put::New));
    let folder = places.root.join("0.2.0");
    assert_eq!(names(&places.root), [".lock", "0.2.0"]);
    assert_eq!(
        fs::read_to_string(folder.join("bazhen-daemon")).unwrap(),
        "bazhen-daemon new"
    );
    let said = fs::read_to_string(folder.join("install.json")).unwrap();
    assert!(said.contains(r#""by":"bazhen""#), "{said}");
    assert_eq!(places.version_in_use(), None);
    let stored = [SUMS_AT, ARCHIVE_AT].map(|at| [at.to_owned(), format!("/stored{at}")]);
    assert_eq!(github.got(), stored.concat());
    assert_eq!(fetched(&places, &github.source()), Ok(Put::Same));
    assert_eq!(github.got().len(), 4);
    // One of its files is missing: it is got again.
    fs::remove_file(folder.join("bazhen-hook")).unwrap();
    assert_eq!(fetched(&places, &github.source()), Ok(Put::Mended));
}

#[test]
fn puts_a_later_releases_further_files_there_and_minds_them_as_the_others() {
    let dir = TempDir::new("further");
    let places = Places::of_home(dir.path());
    let folder = folder_name(version(), SYSTEM);
    let mut later = archived(&folder, "new");
    for name in ["bazhen-more", "notes.txt"] {
        later
            .files
            .push((format!("{folder}/{name}"), b"more".to_vec()));
    }
    later.unrun.push("notes.txt");
    let later = later.zipped();
    let github = StandIn::having(release(later.clone(), &later));
    assert_eq!(fetched(&places, &github.source()), Ok(Put::New));
    let folder = places.root.join("0.2.0");
    let modes = ["bazhen-more", "notes.txt", "bazhen", "licences.txt"].map(|name| {
        fs::metadata(folder.join(name))
            .unwrap()
            .permissions()
            .mode()
            & 0o100
    });
    assert_eq!(modes, [0o100, 0, 0o100, 0]);
    let said = fs::read_to_string(folder.join("install.json")).unwrap();
    assert!(said.contains(&hex(&sha256(b"more"))), "{said}");
    assert_eq!(fetched(&places, &github.source()), Ok(Put::Same));
    fs::write(folder.join("bazhen-more"), "changed").unwrap();
    assert_eq!(fetched(&places, &github.source()), Ok(Put::Mended));
    fs::remove_file(folder.join("notes.txt")).unwrap();
    assert_eq!(fetched(&places, &github.source()), Ok(Put::Mended));
    assert_eq!(names(&folder).len(), 8);
}

#[test]
fn leaves_all_as_it_was_where_what_comes_is_not_what_it_has_to_be() {
    let dir = TempDir::new("refused");
    let places = Places::of_home(dir.path());
    let name = archive_name(version(), SYSTEM);
    let (good, other) = (archive("new"), archive("other"));
    let folder = folder_name(version(), SYSTEM);
    let mut leads_out = archived(&folder, "new");
    leads_out.files[0].0 = "../../bazhen".to_owned();
    let leads_out = leads_out.zipped();
    let cut = &good[..good.len() / 2];
    let twice = [good.clone(), good.clone()].concat();
    let mut no_sums = release(good.clone(), &good);
    no_sums.remove(SUMS_AT);
    let mut no_archive = release(good.clone(), &good);
    no_archive.remove(ARCHIVE_AT);
    let mut unsaid = release(good.clone(), &good);
    unsaid.insert(SUMS_AT, b"0a  another.tar.gz\n".to_vec());
    let cases = [
        (
            release(other, &good),
            format!("{name} came damaged: it isn't what the release says it is"),
        ),
        (
            release(leads_out.clone(), &leads_out),
            "the archive isn't one of Bazhen's: a file in it has a name that no release has"
                .to_owned(),
        ),
        (
            release(twice.clone(), &twice),
            "the archive isn't one of Bazhen's: something comes after its files".to_owned(),
        ),
        (
            release(cut.to_vec(), cut),
            "the archive can't be read: ".to_owned(),
        ),
        (no_sums, "GitHub doesn't have the file".to_owned()),
        (no_archive, "GitHub doesn't have the file".to_owned()),
        (
            unsaid,
            format!("the release doesn't say what {name} has to be"),
        ),
    ];
    for (files, why) in cases {
        let said = fetched(&places, &StandIn::having(files).source()).unwrap_err();
        assert!(said.starts_with(&why), "{said:?} isn't {why:?}");
        assert_eq!(names(&places.root), [".lock"], "{why}");
    }
}

#[test]
fn asks_for_no_archive_whose_sum_the_release_does_not_say() {
    let dir = TempDir::new("no-sum");
    let good = archive("new");
    let mut files = release(good.clone(), &good);
    files.insert(SUMS_AT, Vec::new());
    let github = StandIn::having(files);
    fetched(&Places::of_home(dir.path()), &github.source()).unwrap_err();
    assert_eq!(
        github.got(),
        [SUMS_AT.to_owned(), format!("/stored{SUMS_AT}")]
    );
}

#[test]
fn names_the_place_that_cannot_be_written() {
    let dir = TempDir::new("unwritten");
    let places = Places::of_home(dir.path());
    let good = archive("new");
    let install = Install::begin(&places).unwrap();
    let part = places.root.join("0.2.0.part");
    fs::create_dir(&part).unwrap();
    let github = StandIn::having(release(good.clone(), &good));
    let why = install.fetch(&github.source(), version(), SYSTEM);
    let start = format!("{} can't be written: ", part.display());
    let why = why.unwrap_err().to_string();
    assert!(why.starts_with(&start), "{why}");
}

/// What comes of asking `source` for its checksums.
fn sums(source: &Source) -> Result<usize, String> {
    let file = small(source.sums(version()));
    file.map(|file| file.len()).map_err(|why| why.to_string())
}

#[test]
fn takes_a_file_as_long_as_it_may_be_and_none_that_is_longer() {
    let most = usize::try_from(crate::release::SUMS_MAX).unwrap();
    let [longest, longer] = [most, most + 1]
        .map(|length| StandIn::having(BTreeMap::from([(SUMS_AT, vec![b'x'; length])])));
    assert_eq!(sums(&longest.source()), Ok(most));
    assert_eq!(
        sums(&longer.source()),
        Err("the file is too big".to_owned())
    );
}

#[test]
fn keeps_no_more_than_the_file_may_have_of_an_answer_that_never_ends() {
    let mut to = Vec::new();
    assert!(kept(io::repeat(b'x'), 100_000, &mut to).unwrap());
    assert!(to.len() <= 100_000, "{}", to.len());
    let mut to = Vec::new();
    assert!(!kept(&*vec![b'x'; 100_000], 100_000, &mut to).unwrap());
    assert_eq!(to.len(), 100_000);
}

#[test]
fn says_what_an_answer_was_that_is_longer_than_the_file_may_be() {
    let page = StandIn::with(|_, connection| send(connection, 503, "", &vec![b'x'; 40_000]));
    assert_eq!(
        sums(&page.source()),
        Err("GitHub answered with the status 503".to_owned())
    );
}

/// A program in curl's place that brings `bytes` bytes, says `status` once all were taken, and ends well.
/// As an old curl, it doesn't look how many there may be. The shell writes them itself: some systems'
/// `head` ends well too where nobody reads on.
fn an_old_curl(dir: &TempDir, bytes: u64, status: u16) -> Source {
    let curl = dir.path().join(format!("curl-{bytes}"));
    let script =
        format!("#!/bin/sh\nprintf '%{bytes}s' '' || exit 23\nprintf '\\n{status} ' >&2\n");
    fs::write(&curl, script).unwrap();
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    Source {
        curl: curl.display().to_string(),
        ..Source::github()
    }
}

#[test]
fn an_old_curl_that_brings_too_much_is_heard_to_its_end() {
    let dir = TempDir::new("old-curl");
    let most = crate::release::SUMS_MAX;
    assert_eq!(sums(&an_old_curl(&dir, most, 200)), Ok(16 * 1024));
    assert_eq!(
        sums(&an_old_curl(&dir, most + 1, 200)),
        Err("the file is too big".to_owned())
    );
    // More than a pipe holds, so it ends by itself only where it is read on.
    assert_eq!(
        sums(&an_old_curl(&dir, 500_000, 503)),
        Err("GitHub answered with the status 503".to_owned())
    );
}

#[test]
fn says_that_there_is_no_curl() {
    let github = StandIn::with(|_, _| ());
    let source = Source {
        curl: "/no/curl".to_owned(),
        ..github.source()
    };
    assert_eq!(
        sums(&source),
        Err("Bazhen asks with curl, which isn't there".to_owned())
    );
}

#[test]
fn gives_curl_the_persons_environment_but_what_has_it_write_a_file() {
    let command = command(&Source::github().latest());
    let changed: Vec<_> = command.get_envs().collect();
    assert_eq!(
        changed,
        ["QLOGDIR", "SSLKEYLOGFILE"].map(|name| (name.as_ref(), None))
    );
}

#[test]
fn asks_over_https_alone() {
    let plain = StandIn::with(|_, connection| send(connection, 200, "", b"x"));
    let source = Source {
        releases: plain.source().releases,
        ..Source::github()
    };
    assert_eq!(
        sums(&source),
        Err("GitHub couldn't be reached (curl's error 1)".to_owned())
    );
    assert_eq!(plain.got(), Vec::<String>::new());
}

#[test]
fn reads_which_release_is_the_newest() {
    let file = r#"{"version":"0.3.0","date":"2027-02-14","news":["One press."],"holder":"1.0"}"#;
    let at = "/latest/download/latest.json";
    let [good, bad] = [file, "<html>"]
        .map(|file| StandIn::having(BTreeMap::from([(at, file.as_bytes().to_vec())])));
    assert_eq!(latest(&good.source()).unwrap().version, "0.3.0");
    assert_eq!(
        latest(&bad.source()).unwrap_err().to_string(),
        "the file isn't one this Bazhen can read"
    );
}
