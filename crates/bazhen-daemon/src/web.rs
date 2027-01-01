//! The built web client, for every GET or HEAD that reached no API route. A path whose first
//! segment is `v1` or `files` is a route's, never the app's, so a URL there can only reach what its
//! route serves. Under `assets` a path is that file or a 404, never the app served as a script. Any
//! other path is the bundle's file there or, failing one, the app, dots and all, so a reload on any
//! of its views works. The bundle is read on each request, so a rebuild needs no restart, and a
//! daemon started before the first build serves it once it exists.
//!
//! The path is read as it was sent. The TypeScript daemon's router decoded escapes, and the URL
//! parser in front of it dropped `.` and `..` segments; a browser sends neither for the bundle's
//! files, and here a segment that still carries one names no file.
//!
//! A daemon may carry the build in its own program instead, packed (`packed`). It then serves that
//! one and looks at no folder, by the same rules for a path and with the same answers.

mod gzip;
mod packed;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bazhen_client::layout::Layout;
use bazhen_folders::plain_name;
use bazhen_fs_trust::{Refused, Untrusted, Writers, ancestry_refusal, untrusted};
use bazhen_protocol::nullable::Nullable;

use gzip::accepts_gzip;
use packed::Packed;

/// What the page answers when there is no bundle to serve.
pub(crate) const NOT_BUILT: &str = "The web app isn't built. Run `make build`, then reload.";

/// The same from an install, whose page is in the daemon's program. It names no folder, as anyone who
/// can reach the page reads it.
const NO_PAGE: &str = "This install of Bazhen has no page in it, so it is broken. Install Bazhen \
                       again, then reload.";

/// The first segments of a path the app never takes: the API's, and the file grants'. Matched as
/// sent, as the router matches them: any other spelling reaches no route, and loads the app.
const ROUTED: [&str; 2] = ["v1", "files"];

/// The first segment of the bundle's scripts and styles. Vite names these by their content, so a
/// new build never reuses a name.
const ASSETS: &str = "assets";

/// The file the web build names itself in, by what its files hold.
const BUILD_ID: &str = "/build-id";

/// On every page response: no sniffing a type, no referrer, and no framing by another site.
const HEADERS: [(&str, &str); 3] = [
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
    ("content-security-policy", "frame-ancestors 'none'"),
];

/// The web client: the build this program carries, or else none in an install, and in a checkout the
/// one where `make build` leaves it: `apps/web/dist` in the checkout whose
/// `target/<profile>` this binary runs from, served only while no one but `uid` can change it.
///
/// Whoever else could write what the page serves would run their script on the daemon's own
/// origin, with the key of each browser that opens it. So `dist` and all it holds must be
/// `uid`'s and writable by no one else: the build leaves it so. Every directory from `dist` up to
/// the checkout must be `uid`'s, and writable by no one outside its group. That trusts the group
/// no further than the checkout already does: a member who can rename `apps/` aside and plant
/// another can as well edit the source the daemon is built from. A binary run from anywhere
/// else, as `/tmp/x/release/` or a `CARGO_TARGET_DIR` outside a checkout, names whatever is three
/// directories up from it, and serves nothing another user could have put there.
#[derive(Debug, Clone)]
pub(crate) struct Bundle {
    cache: Arc<dyn gzip::Cache>,
    development: bool,
    checkout: PathBuf,
    dist: PathBuf,
    uid: u32,
    /// The build there was as the daemon started, if one was.
    found: Option<String>,
    /// The build the daemon carries, which it serves in place of whatever `dist` holds.
    carried: Option<Carried>,
    /// The daemon's program, in an install that carries no build: then no folder is looked at.
    pageless: Option<PathBuf>,
}

/// A build the daemon carries in its own program: only who can change the program can change it, so
/// there is no folder to check, and it is always the daemon's own.
#[derive(Debug, Clone)]
struct Carried {
    program: PathBuf,
    pack: Arc<dyn Packed>,
}

/// What the bundle has to serve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    Served,
    Unbuilt,
    /// There is a build, but someone besides the daemon's user could change it: why, and the fix.
    Refused(String),
    /// The install is broken: what shows it.
    Broken(String),
}

/// Only build assets vary, including when development always picks the plain copy.
fn varies(request: &str, path: &Path, kind: &str) -> bool {
    first(request) == ASSETS
        && matches!(
            kind,
            "text/javascript; charset=utf-8" | "text/css; charset=utf-8"
        )
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("js") || ext.eq_ignore_ascii_case("css"))
}

impl Bundle {
    pub(crate) fn with_dev_port(mut self, port: Option<u16>) -> Self {
        self.development = port.is_some();
        self
    }

    pub(crate) fn of(exe: &Path, uid: u32) -> Self {
        if let Some(pack) = packed::in_program() {
            return Self::carried(exe, pack);
        }
        if Layout::of(exe).is_install() {
            return Self {
                pageless: Some(exe.to_owned()),
                ..Self::nowhere()
            };
        }
        let checkout = exe
            .ancestors()
            .nth(3)
            .unwrap_or_else(|| Path::new("/"))
            .to_path_buf();
        Self::at(checkout.join("apps/web/dist"), checkout, uid)
    }

    /// The bundle at `dist`, with the build it holds now taken for the daemon's own. It blocks.
    fn at(dist: PathBuf, checkout: PathBuf, uid: u32) -> Self {
        Self {
            found: named(&dist),
            dist,
            checkout,
            uid,
            ..Self::nowhere()
        }
    }

    /// A bundle of no folder.
    fn nowhere() -> Self {
        Self {
            cache: gzip::cache(),
            development: false,
            checkout: PathBuf::new(),
            dist: PathBuf::new(),
            uid: 0,
            found: None,
            carried: None,
            pageless: None,
        }
    }

    /// The build `pack` holds, which the daemon that runs from `program` carries.
    fn carried(program: &Path, pack: Arc<dyn Packed>) -> Self {
        Self {
            carried: Some(Carried {
                program: program.to_path_buf(),
                pack,
            }),
            ..Self::nowhere()
        }
    }

    /// Where the build is, as the log and doctor name it: its folder, or the program it is in.
    pub(crate) fn place(&self) -> &Path {
        let carried = self.carried.as_ref().map(|carried| &carried.program);
        carried
            .or(self.pageless.as_ref())
            .map_or_else(|| self.dist(), PathBuf::as_path)
    }

    /// What the page says while there is none to serve.
    fn no_page(&self) -> &'static str {
        if self.carried.is_some() || self.pageless.is_some() {
            NO_PAGE
        } else {
            NOT_BUILT
        }
    }

    pub(crate) fn dist(&self) -> &Path {
        &self.dist
    }

    /// Whether it is built, and served. It blocks, reading the bundle.
    pub(crate) fn state(&self) -> State {
        if let Some(carried) = &self.carried {
            return if carried.pack.has_page() {
                State::Served
            } else {
                State::Broken(format!(
                    "the page in {} can't be read",
                    carried.program.display()
                ))
            };
        }
        if let Some(program) = &self.pageless {
            return State::Broken(format!("{} has no page in it", program.display()));
        }
        if std::fs::symlink_metadata(&self.dist)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return State::Unbuilt;
        }
        let refused = ancestry_refusal(&self.dist, &self.checkout, self.uid, Writers::Group)
            .or_else(|| self.tree_refusal());
        match refused {
            Some(refused) => State::Refused(self.fix(&refused)),
            None if bundled(&self.dist, "/index.html").is_some() => State::Served,
            None => State::Unbuilt,
        }
    }

    /// The build it serves, while that is the one the daemon started with. One built since came with
    /// a daemon that hasn't started yet, so a page is told of it only once that one runs. It blocks,
    /// reading the bundle.
    pub(crate) fn build(&self) -> Option<String> {
        if let Some(carried) = &self.carried {
            return carried.pack.build();
        }
        if self.pageless.is_some() {
            return None;
        }
        named(&self.dist)
            .filter(|build| self.found.as_ref() == Some(build) && self.state() == State::Served)
    }

    /// The build's file at a request's path, and its type. It blocks, reading the file.
    fn file(&self, path: &str, gzip: bool) -> Option<File> {
        if let Some(carried) = &self.carried {
            return carried.pack.file(path, gzip);
        }
        let (file, body) = bundled(&self.dist, path)?;
        let kind = content_type(&file);
        let vary = varies(path, &file, kind);
        let packed = if vary && gzip {
            self.cache.packed(&file, &body)
        } else {
            None
        };
        Some(File {
            kind,
            vary,
            gzip: packed.is_some(),
            body: packed.map_or_else(|| Body::from(body), Body::from),
        })
    }

    /// The first entry in `dist`, itself included, that isn't the user's alone to change. A
    /// symlink in it is neither followed nor refused: the page serves only what one leads to
    /// inside `dist`, which this has read on its own.
    fn tree_refusal(&self) -> Option<Refused> {
        let mut entries = vec![self.dist.clone()];
        while let Some(path) = entries.pop() {
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(source) => return Some(Refused::Unreadable { path, source }),
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if let Some(why) = untrusted(&meta, self.uid, Writers::Owner) {
                return Some(Refused::Untrusted { path, why });
            }
            if meta.is_dir() {
                match std::fs::read_dir(&path) {
                    Ok(dir) => entries.extend(dir.filter_map(|e| e.ok().map(|e| e.path()))),
                    Err(source) => return Some(Refused::Unreadable { path, source }),
                }
            }
        }
        None
    }

    /// What is refused, and what serves it again.
    fn fix(&self, refused: &Refused) -> String {
        let fix = match refused {
            Refused::Untrusted {
                path,
                why: Untrusted::Writable,
            } if path.starts_with(&self.dist) => format!(
                "`chmod -R g-w,o-w {}` fixes it, as `make build` leaves it",
                self.dist.display()
            ),
            _ => "the daemon serves only a build in a checkout of this user's that no other user \
                  can write"
                .to_owned(),
        };
        format!("{refused}; {fix}")
    }
}

/// The bundle as doctor names it: its place once it's served, null before, and why a build it
/// found isn't served.
pub(crate) fn app(bundle: &Bundle, state: &State) -> (Nullable<String>, Option<String>) {
    match state {
        State::Served => (
            Nullable::Value(bundle.place().to_string_lossy().into_owned()),
            None,
        ),
        State::Unbuilt => (Nullable::Null, None),
        State::Refused(why) => (Nullable::Null, Some(why.clone())),
        // Whoever asks doctor is told there what that means, and what to do.
        State::Broken(what) => (Nullable::Null, Some(what.clone())),
    }
}

/// The page at the request's path, from the bundle at `root`.
pub(crate) async fn page(bundle: Arc<Bundle>, request: Request) -> Response {
    let path = request.uri().path().to_owned();
    if !matches!(*request.method(), Method::GET | Method::HEAD) || ROUTED.contains(&first(&path)) {
        return crate::routes::not_found();
    }
    let no_page = bundle.no_page();
    let gzip = !bundle.development && accepts_gzip(request.headers());
    match tokio::task::spawn_blocking(move || look(&bundle, &path, gzip)).await {
        Ok(Page::File(file, asset)) => {
            let cache = if asset {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            let mut response = (
                HEADERS,
                [
                    (header::CONTENT_TYPE, file.kind),
                    (header::CACHE_CONTROL, cache),
                ],
                file.body,
            )
                .into_response();
            let headers = response.headers_mut();
            if file.vary {
                headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
            }
            if file.gzip {
                headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            }
            response
        }
        Ok(Page::Missing) => crate::routes::not_found(),
        Ok(Page::NotBuilt) => (
            StatusCode::NOT_FOUND,
            HEADERS,
            [(header::CONTENT_TYPE, "text/plain; charset=UTF-8")],
            no_page,
        )
            .into_response(),
        Err(err) => crate::routes::internal(&crate::joined::said(&err)),
    }
}

#[derive(Debug)]
pub(crate) struct File {
    kind: &'static str,
    vary: bool,
    gzip: bool,
    body: Body,
}

/// What the bundle has for a path.
#[derive(Debug)]
enum Page {
    File(File, bool),
    /// The bundle is built, but has nothing at the path.
    Missing,
    NotBuilt,
}

fn look(bundle: &Bundle, path: &str, gzip: bool) -> Page {
    // A build refused is served as none: its page could be anyone's.
    if bundle.state() != State::Served {
        return Page::NotBuilt;
    }
    let asset = first(path) == ASSETS;
    let file = bundle.file(path, gzip).or_else(|| {
        if asset {
            None
        } else {
            bundle.file("/index.html", false)
        }
    });
    match file {
        Some(file) => Page::File(file, asset),
        None => Page::Missing,
    }
}

/// The name the build at `root` gives itself: a hash in hex. None where it has none, as while it is
/// being built.
fn named(root: &Path) -> Option<String> {
    let (_, body) = bundled(root, BUILD_ID)?;
    build_name(body)
}

/// The name a `BUILD_ID` file holding `body` gives its build, if it is a hash in hex.
fn build_name(body: Vec<u8>) -> Option<String> {
    let name = String::from_utf8(body).ok()?.trim().to_owned();
    let is_hash = name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit());
    is_hash.then_some(name)
}

/// The first segment of a request's path, as it was sent.
fn first(path: &str) -> &str {
    path.split('/').nth(1).unwrap_or_default()
}

/// A path segment, as it was sent, that can name only a file inside the directory it is in: a
/// plain name with no escape left in it.
fn plain(segment: &str) -> bool {
    plain_name(segment) && !segment.contains('%')
}

/// `path`, a request's, as a path from the build's root, if each of its segments is `plain`.
fn inside(path: &str) -> Option<&str> {
    let below = path.strip_prefix('/')?;
    below.split('/').all(plain).then_some(below)
}

/// The bundle's file at `path`, where it really is, and what it holds. Only a plain file inside
/// the bundle counts: no dotfile, no empty, `.` or `..` segment, no escape left encoded, no name
/// spelled other than the bundle spells it, and nothing a symlink leads out to.
fn bundled(root: &Path, path: &str) -> Option<(PathBuf, Vec<u8>)> {
    let below = inside(path)?;
    let segments: Vec<&str> = below.split('/').collect();
    let base = std::fs::canonicalize(root).ok()?;
    if !spelled(&base, &segments) {
        return None;
    }
    let file = std::fs::canonicalize(base.join(below)).ok()?;
    let inside = file
        .strip_prefix(&base)
        .is_ok_and(|rest| !rest.as_os_str().is_empty());
    if !inside || !std::fs::metadata(&file).ok()?.is_file() {
        return None;
    }
    // Read here too: a rebuild empties the bundle, and a file gone since is simply not found.
    let body = std::fs::read(&file).ok()?;
    Some((file, body))
}

/// Whether each of `segments` is, byte for byte, the name of an entry in the folder the ones
/// before it lead to. A filesystem that folds case or normalizes names would open `ASSETS` as
/// `assets`, so a name is matched as the request sent it, never as the filesystem resolves it.
fn spelled(base: &Path, segments: &[&str]) -> bool {
    let mut folder = base.to_path_buf();
    segments.iter().all(|segment| {
        let named = std::fs::read_dir(&folder).is_ok_and(|mut entries| {
            entries.any(|entry| entry.is_ok_and(|entry| entry.file_name() == *segment))
        });
        folder.push(segment);
        named
    })
}

/// A file's type by its extension, from Hono's table, as the TypeScript daemon typed it.
pub(crate) fn content_type(file: &Path) -> &'static str {
    let name = file.to_string_lossy();
    name.rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
        .and_then(|ext| {
            let ext = ext.to_ascii_lowercase();
            MIMES.iter().find(|(e, _)| *e == ext).map(|(_, kind)| *kind)
        })
        .unwrap_or("application/octet-stream")
}

/// `hono/utils/mime`'s `baseMimes`.
const MIMES: &[(&str, &str)] = &[
    ("aac", "audio/aac"),
    ("avi", "video/x-msvideo"),
    ("avif", "image/avif"),
    ("av1", "video/av1"),
    ("bin", "application/octet-stream"),
    ("bmp", "image/bmp"),
    ("css", "text/css; charset=utf-8"),
    ("csv", "text/csv; charset=utf-8"),
    ("eot", "application/vnd.ms-fontobject"),
    ("epub", "application/epub+zip"),
    ("gif", "image/gif"),
    ("gz", "application/gzip"),
    ("htm", "text/html; charset=utf-8"),
    ("html", "text/html; charset=utf-8"),
    ("ico", "image/x-icon"),
    ("ics", "text/calendar; charset=utf-8"),
    ("jpeg", "image/jpeg"),
    ("jpg", "image/jpeg"),
    ("js", "text/javascript; charset=utf-8"),
    ("json", "application/json"),
    ("jsonld", "application/ld+json"),
    ("map", "application/json"),
    ("mid", "audio/x-midi"),
    ("midi", "audio/x-midi"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
    ("mpeg", "video/mpeg"),
    ("oga", "audio/ogg"),
    ("ogv", "video/ogg"),
    ("ogx", "application/ogg"),
    ("opus", "audio/opus"),
    ("otf", "font/otf"),
    ("pdf", "application/pdf"),
    ("png", "image/png"),
    ("rtf", "application/rtf"),
    ("svg", "image/svg+xml; charset=utf-8"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
    ("ts", "video/mp2t"),
    ("ttf", "font/ttf"),
    ("txt", "text/plain; charset=utf-8"),
    ("wasm", "application/wasm"),
    ("webm", "video/webm"),
    ("weba", "audio/webm"),
    ("webmanifest", "application/manifest+json"),
    ("webp", "image/webp"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("xhtml", "application/xhtml+xml; charset=utf-8"),
    ("xml", "application/xml; charset=utf-8"),
    ("zip", "application/zip"),
    ("3gp", "video/3gpp"),
    ("3g2", "video/3gpp2"),
    ("gltf", "model/gltf+json"),
    ("glb", "model/gltf-binary"),
];

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use axum::Router;
    use proptest::prelude::*;
    use tower::ServiceExt;

    use super::*;
    use crate::guard;
    use crate::routes::{Shared, Stop, http_router};
    use crate::testing::TempDir;

    const HOST: &str = "127.0.0.1:7900";
    const INDEX: &str = "<!doctype html><title>Bazhen</title>";
    const SCRIPT: &str = "console.log('app')";
    const ICON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>";

    /// This process's uid, which the daemon serves a bundle for.
    fn me() -> u32 {
        rustix::process::getuid().as_raw()
    }

    fn chmod(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// A built bundle as Vite lays one out, with a secret beside it that it must never serve.
    fn bundle(dir: &TempDir) -> PathBuf {
        build(&dir.path().join("dist"))
    }

    /// The same, at `root`, left as `make build` leaves it: no one but its owner may write
    /// anything in it, whatever the umask.
    fn build(root: &Path) -> PathBuf {
        let dir = root.parent().unwrap();
        let root = root.to_path_buf();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("index.html"), INDEX).unwrap();
        std::fs::write(root.join("assets/index-abc123.js"), SCRIPT).unwrap();
        std::fs::write(root.join("icon.svg"), ICON).unwrap();
        std::fs::write(root.join(".env"), "SECRET=1").unwrap();
        std::fs::write(dir.join("secret.txt"), "SECRET=1").unwrap();
        std::os::unix::fs::symlink(dir.join("secret.txt"), root.join("linked.txt")).unwrap();
        // Names a still-encoded or Windows-style path would land on, were it read literally.
        std::fs::write(root.join("assets/up%2fsecret.txt"), "SECRET=1").unwrap();
        std::fs::write(root.join("assets/up\\secret.txt"), "SECRET=1").unwrap();
        for entry in [&root, &root.join("assets")] {
            chmod(entry, 0o755);
        }
        for file in [".env", "index.html", "icon.svg", "assets/index-abc123.js"] {
            chmod(&root.join(file), 0o644);
        }
        for file in ["assets/up%2fsecret.txt", "assets/up\\secret.txt"] {
            chmod(&root.join(file), 0o644);
        }
        root
    }

    /// The bundle the daemon finds from a binary in `checkout`'s `target/release`.
    fn found(checkout: &Path) -> Bundle {
        Bundle::of(&checkout.join("target/release/bazhen-daemon"), me())
    }

    /// The bundle at `root`, found in the checkout it is in.
    fn at(root: &Path) -> Bundle {
        Bundle::at(
            root.to_path_buf(),
            root.parent().unwrap().to_path_buf(),
            me(),
        )
    }

    /// The daemon's loopback HTTP routes over the bundle at `root`, as a browser yet to pair asks
    /// them.
    fn daemon(root: &Path) -> Router {
        serving(at(root))
    }

    fn serving(bundle: Bundle) -> Router {
        routed(bundle, |shared| http(&shared))
    }

    /// The same, as a browser that is let in asks them.
    fn let_in(root: &Path) -> Router {
        routed(at(root), |shared| {
            crate::testing::let_in(shared, |shared| http(&shared))
        })
    }

    fn http(shared: &Shared) -> Router {
        http_router(shared, guard::allowlists(7900, &[], &[]))
    }

    fn routed(bundle: Bundle, router: impl FnOnce(Shared) -> Router) -> Router {
        crate::testing::on_an_empty_store(|writer| {
            router(Shared::new("f".repeat(64).as_str(), Stop::default(), writer).with_web(bundle))
        })
    }

    /// An answer's status, the headers asked for, and its body as text.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Answer {
        status: u16,
        headers: Vec<Option<String>>,
        body: String,
    }

    fn ask(router: &Router, method: &str, path: &str, headers: &[(&str, &str)]) -> Answer {
        asking(router, method, path, headers, &[])
    }

    fn asking(
        router: &Router,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        read: &[&str],
    ) -> Answer {
        let (parts, body) = transfer(router, method, path, headers);
        let value = |v: &HeaderValue| v.to_str().unwrap().to_owned();
        let headers = read
            .iter()
            .map(|name| parts.headers.get(*name).map(value))
            .collect();
        Answer {
            status: parts.status.as_u16(),
            headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    fn transfer(
        router: &Router,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (axum::http::response::Parts, axum::body::Bytes) {
        let mut request = Request::builder().method(method).uri(path);
        // The daemon's own Host, unless the test names another in its place.
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("host"))
        {
            request = request.header("host", HOST);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::empty()).unwrap();
        crate::testing::runtime().block_on(async {
            let response = router.clone().oneshot(request).await.unwrap();
            let (parts, body) = response.into_parts();
            (parts, axum::body::to_bytes(body, 1 << 20).await.unwrap())
        })
    }

    #[test]
    fn gzip_requires_a_readable_offer_and_explicit_refusal_beats_a_wildcard() {
        for (offer, expected) in [
            ("br, GZip ; Q=0.01", true),
            ("x-gzip", true),
            ("*", true),
            ("gzip;q=1.000", true),
            ("gzip;q=0, x-gzip", false),
            ("gzip;q=0.000, *", false),
            ("gzip;q=bad", false),
            ("gzip;q=1.1", false),
            ("gzip;q=0.0001", false),
            ("br", false),
            ("", false),
        ] {
            let request = Request::builder()
                .header(header::ACCEPT_ENCODING, "deflate")
                .header(header::ACCEPT_ENCODING, offer)
                .body(())
                .unwrap();
            assert_eq!(accepts_gzip(request.headers()), expected, "{offer}");
        }
    }

    const GZIP: &[(&str, &str)] = &[("accept-encoding", "gzip")];

    #[test]
    fn gzip_only_for_build_scripts_and_styles_outside_development() {
        use std::io::Read as _;
        let dir = TempDir::new("web");
        let root = bundle(&dir);
        for file in [
            "assets/a.css",
            "assets/a.woff2",
            "assets/a.png",
            "outside.js",
        ] {
            std::fs::write(root.join(file), "body{}").unwrap();
            chmod(&root.join(file), 0o644);
        }
        for build in [at(&root), carried(&root)] {
            let router = serving(build.clone());
            let dev = serving(build.with_dev_port(Some(6227)));
            for path in ["/assets/index-abc123.js", "/assets/a.css"] {
                let plain = std::fs::read(root.join(path.trim_start_matches('/'))).unwrap();
                for (app, offer, gzip) in [
                    (&router, Some("gzip"), true),
                    (&router, None, false),
                    (&router, Some("gzip;q=0"), false),
                    (&dev, Some("gzip"), false),
                ] {
                    let offer = offer.map(|v| ("accept-encoding", v));
                    let (get, body) = transfer(app, "GET", path, offer.as_slice());
                    let (head, empty) = transfer(app, "HEAD", path, offer.as_slice());
                    assert!(empty.is_empty());
                    for part in [get, head] {
                        assert_eq!(part.status, 200);
                        let h = part.headers;
                        assert_eq!(h.get(header::VARY).unwrap(), "Accept-Encoding");
                        assert_eq!(h[header::CONTENT_LENGTH], body.len().to_string());
                        assert_eq!(
                            h.get(header::CONTENT_ENCODING).map(HeaderValue::as_bytes),
                            gzip.then_some(&b"gzip"[..])
                        );
                    }
                    let mut decoded = Vec::new();
                    if gzip {
                        flate2::read::GzDecoder::new(&body[..])
                            .read_to_end(&mut decoded)
                            .unwrap();
                    } else {
                        decoded = body.to_vec();
                    }
                    assert_eq!(decoded, plain);
                }
            }
            for path in [
                "/",
                "/outside.js",
                "/assets/a.png",
                "/assets/a.woff2",
                "/assets/gone.js",
                "/v1/health",
                "/files/private.js",
            ] {
                let (parts, _) = transfer(&router, "GET", path, GZIP);
                assert!(
                    !parts.headers.contains_key(header::CONTENT_ENCODING),
                    "{path}"
                );
                assert!(!parts.headers.contains_key(header::VARY), "{path}");
            }
        }
    }

    #[test]
    fn gzip_tracks_same_size_rewrites_and_checks_permissions_again() {
        let dir = TempDir::new("web");
        let root = bundle(&dir);
        let router = daemon(&root);
        let path = "/assets/index-abc123.js";
        let get = || transfer(&router, "GET", path, GZIP).1;
        let first = get();
        assert!(first.starts_with(&[31, 139]));
        assert_eq!(first.as_ptr(), get().as_ptr());
        let file = root.join(path.trim_start_matches('/'));
        std::fs::write(&file, SCRIPT.replace("app", "new")).unwrap();
        assert_ne!(first, get());
        chmod(&file, 0o666);
        assert_eq!(ask(&router, "GET", path, GZIP).status, 404);
    }

    fn unbuilt(dir: &TempDir) -> PathBuf {
        dir.path().join("dist")
    }

    /// Names the build at `root` `name`, as the web build does.
    fn name(root: &Path, name: &str) {
        std::fs::write(root.join("build-id"), name).unwrap();
        chmod(&root.join("build-id"), 0o644);
    }

    /// The build health says the daemon serves.
    fn said(router: &Router) -> Option<String> {
        let health = ask(router, "GET", "/v1/health", &[]);
        assert_eq!(health.status, 200, "{health:?}");
        let health: serde_json::Value = serde_json::from_str(&health.body).unwrap();
        health["build"].as_str().map(str::to_owned)
    }

    /// A build made while the daemon runs came with the next daemon, so its page may not fit this one.
    #[test]
    fn says_in_health_which_build_it_serves_only_while_it_is_the_one_it_started_with() {
        let dir = TempDir::new("web");
        let root = bundle(&dir);
        let (one, two) = ("1".repeat(64), "2".repeat(64));
        name(&root, &one);
        let router = let_in(&root);
        let mut heard = vec![said(&router)];
        name(&root, &two);
        heard.push(said(&router));
        heard.push(said(&let_in(&root)));
        name(&root, &one);
        heard.push(said(&router));
        assert_eq!(
            heard,
            [Some(one.clone()), None, Some(two), Some(one)],
            "at its start, after a build, from a daemon started since, and with the first build back"
        );
    }

    #[test]
    fn says_no_build_in_health_where_it_serves_none_or_the_build_names_none() {
        let dir = TempDir::new("web");
        let root = bundle(&dir);
        let unnamed = said(&let_in(&root));
        name(&root, "not a hash");
        let misnamed = said(&let_in(&root));
        name(&root, &"1".repeat(64));
        let router = let_in(&root);
        let served = said(&router).is_some();
        // Another user could change it, so its page isn't served.
        chmod(&root, 0o777);
        let refused = said(&router);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            (unnamed, misnamed, served, refused, said(&router)),
            (None, None, true, None, None)
        );
    }

    #[test]
    fn serves_the_app_to_a_browser_that_hasnt_paired_and_still_asks_it_to_pair_for_the_api() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let forwarded = [("x-forwarded-for", "192.168.1.30, 127.0.0.1")];
        let page = ask(&router, "GET", "/", &forwarded);
        let api = ask(&router, "GET", "/v1/health", &forwarded);
        assert_eq!(
            (page.status, page.body.as_str(), api.status),
            (200, INDEX, 401)
        );
    }

    #[test]
    fn loads_the_app_on_a_path_that_names_no_file_so_a_reload_on_any_view_works() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        assert_eq!(
            asking(&router, "GET", "/agents/agent_1", &[], &["content-type"]),
            Answer {
                status: 200,
                headers: vec![Some("text/html; charset=utf-8".to_owned())],
                body: INDEX.to_owned(),
            }
        );
    }

    #[test]
    fn loads_the_app_on_a_path_with_dots_so_a_notebook_file_s_path_reaches_it() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let read = [
            "content-type",
            "cache-control",
            "content-security-policy",
            "x-content-type-options",
            "referrer-policy",
        ];
        let page = Answer {
            status: 200,
            headers: [
                "text/html; charset=utf-8",
                "no-cache",
                "frame-ancestors 'none'",
                "nosniff",
                "no-referrer",
            ]
            .map(|v| Some(v.to_owned()))
            .to_vec(),
            body: INDEX.to_owned(),
        };
        let answers = ["/notebook/notes/plan.md", "/favicon.ico", "/a.b/c"]
            .map(|path| asking(&router, "GET", path, &[], &read));
        assert_eq!(answers, [page.clone(), page.clone(), page]);
    }

    #[test]
    fn answers_a_head_on_a_deep_path_with_the_pages_headers_and_no_body() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let read = ["content-type", "cache-control", "content-security-policy"];
        assert_eq!(
            asking(&router, "HEAD", "/notebook/notes/plan.md", &[], &read),
            Answer {
                status: 200,
                headers: [
                    "text/html; charset=utf-8",
                    "no-cache",
                    "frame-ancestors 'none'"
                ]
                .map(|v| Some(v.to_owned()))
                .to_vec(),
                body: String::new(),
            }
        );
    }

    #[test]
    fn never_loads_the_app_under_files_or_assets_but_does_on_a_name_that_only_starts_so() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let refused = [
            "/files",
            "/files/",
            "/files/grant/plan.md",
            "/files/grant/notes",
            "/assets",
            "/assets/",
            "/assets/index-gone.js",
            "/assets/view",
        ]
        .map(|path| {
            let answer = ask(&router, "GET", path, &[]);
            (answer.status, answer.body.contains(INDEX))
        });
        assert_eq!(refused, [(404, false); 8]);
        let beside =
            ["/filesx/a", "/assetsy", "/v1x/a.md"].map(|path| ask(&router, "GET", path, &[]));
        assert_eq!(
            beside.map(|answer| (answer.status, answer.body == INDEX)),
            [(200, true); 3]
        );
    }

    #[test]
    fn answers_a_files_path_with_a_plain_404_while_the_app_isnt_built() {
        let empty = TempDir::new("web-unbuilt");
        let router = daemon(&unbuilt(&empty));
        let answers = ["/files/grant/plan.md", "/notebook/plan.md"].map(|path| {
            let answer = ask(&router, "GET", path, &[]);
            (answer.status, answer.body == NOT_BUILT)
        });
        assert_eq!(answers, [(404, false), (404, true)]);
    }

    /// A reserved name is matched as the request sent it, as the router matches `/v1`: any other
    /// spelling reaches no route, so it is the app's to answer.
    #[test]
    fn loads_the_app_on_any_other_spelling_of_a_reserved_name() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let spellings = [
            "/V1/health",
            "/%76%31/health",
            "/Files/grant/plan.md",
            "/%66iles/grant/plan.md",
            "/ASSETS/index-abc123.js",
        ]
        .map(|path| ask(&router, "GET", path, &[]).body == INDEX);
        assert_eq!(spellings, [true; 5]);
        let sent = [
            "/v1/health",
            "/files/grant/plan.md",
            "/assets/index-abc123.js",
        ]
        .map(|path| ask(&router, "GET", path, &[]).body == INDEX);
        assert_eq!(sent, [false; 3]);
    }

    #[test]
    fn takes_a_name_only_as_the_bundle_spells_it() {
        let dir = TempDir::new("web");
        let root = std::fs::canonicalize(bundle(&dir)).unwrap();
        assert_eq!(
            [
                ["assets", "index-abc123.js"],
                ["ASSETS", "index-abc123.js"],
                ["assets", "INDEX-abc123.js"],
                ["assets", "index-abc123.jsx"],
            ]
            .map(|segments| spelled(&root, &segments)),
            [true, false, false, false]
        );
    }

    #[test]
    fn serves_a_file_at_the_bundles_root_as_itself() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        assert_eq!(
            asking(
                &router,
                "GET",
                "/icon.svg",
                &[],
                &["content-type", "cache-control"]
            ),
            Answer {
                status: 200,
                headers: vec![
                    Some("image/svg+xml; charset=utf-8".to_owned()),
                    Some("no-cache".to_owned()),
                ],
                body: ICON.to_owned(),
            }
        );
    }

    #[test]
    fn caches_hashed_assets_for_good_and_the_apps_page_not_at_all() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let read = ["cache-control", "content-type"];
        let asset = asking(&router, "GET", "/assets/index-abc123.js", &[], &read);
        let page = asking(&router, "GET", "/", &[], &read);
        assert_eq!(
            (asset.body.as_str(), asset.headers, page.headers),
            (
                SCRIPT,
                vec![
                    Some("public, max-age=31536000, immutable".to_owned()),
                    Some("text/javascript; charset=utf-8".to_owned()),
                ],
                vec![
                    Some("no-cache".to_owned()),
                    Some("text/html; charset=utf-8".to_owned()),
                ],
            )
        );
    }

    #[test]
    fn answers_a_missing_file_404_rather_than_serving_the_apps_page_in_its_place() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let statuses = [
            "/assets/index-gone.js",
            "/assets/gone/index.html",
            "/assets/view",
        ]
        .map(|path| ask(&router, "GET", path, &[]).status);
        assert_eq!(statuses, [404; 3]);
    }

    #[test]
    fn forbids_framing_and_type_sniffing_on_what_it_serves_built_or_not() {
        let (dir, empty) = (TempDir::new("web"), TempDir::new("web-unbuilt"));
        let (router, unbuilt) = (daemon(&bundle(&dir)), daemon(&unbuilt(&empty)));
        let read = [
            "content-security-policy",
            "x-content-type-options",
            "referrer-policy",
        ];
        let headers = [
            asking(&router, "GET", "/", &[], &read).headers,
            asking(&router, "GET", "/assets/index-abc123.js", &[], &read).headers,
            asking(&unbuilt, "GET", "/", &[], &read).headers,
        ];
        let expected =
            ["frame-ancestors 'none'", "nosniff", "no-referrer"].map(|v| Some(v.to_owned()));
        assert_eq!(
            headers,
            [expected.to_vec(), expected.to_vec(), expected.to_vec()]
        );
    }

    #[test]
    fn serves_no_dotfile_and_nothing_a_symlink_leads_out_of_the_bundle_to() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let answers = ["/.env", "/linked.txt"].map(|path| ask(&router, "GET", path, &[]));
        assert_eq!(answers.map(|a| a.body), [INDEX; 2].map(str::to_owned));
    }

    #[test]
    fn finds_no_file_by_a_name_that_still_carries_an_escape_or_a_backslash() {
        let dir = TempDir::new("web");
        let root = bundle(&dir);
        let found =
            ["/assets/up%2fsecret.txt", "/assets/up\\secret.txt"].map(|path| bundled(&root, path));
        assert_eq!(found, [None, None]);
    }

    #[test]
    fn finds_no_file_for_a_path_that_climbs_out_of_the_bundle_however_it_is_spelled() {
        let dir = TempDir::new("web");
        let root = bundle(&dir);
        let paths = [
            "/../secret.txt",
            "/assets/../../secret.txt",
            "/%2e%2e/secret.txt",
            "/assets/..%2f..%2fsecret.txt",
            "/assets\\..\\..\\secret.txt",
            "/./index.html",
            "//index.html",
        ];
        let found = paths.map(|path| bundled(&root, path).is_some());
        assert_eq!(found, [false; 7]);
        // And what the same root does serve, so it is the spelling that finds nothing.
        assert!(bundled(&root, "/index.html").is_some());
    }

    /// A request's path is read as it was sent, escapes and dot segments too, where Hono decodes
    /// them: whatever its spelling, it reaches nothing outside the bundle, not even through a
    /// symlink to a directory beside it.
    #[test]
    fn serves_nothing_from_outside_the_bundle_by_any_spelling_of_a_climb() {
        let dir = TempDir::new("web");
        let root = bundle(&dir);
        std::os::unix::fs::symlink(dir.path(), root.join("out")).unwrap();
        let router = daemon(&root);
        let paths = [
            "/../secret.txt",
            "/assets/../../secret.txt",
            "/%2e%2e/secret.txt",
            "/%2E%2E/secret.txt",
            "/assets/%2e%2e/%2e%2e/secret.txt",
            "/assets/..%2f..%2fsecret.txt",
            "/./../secret.txt",
            "/out/secret.txt",
            "/out/secret",
            "/linked.txt",
        ];
        let leaked = paths.map(|path| ask(&router, "GET", path, &[]).body.contains("SECRET"));
        assert_eq!(leaked, [false; 10]);
        // What the symlink leads to is there, so it is the bundle's bounds that keep it out.
        assert!(
            std::fs::read_to_string(root.join("out/secret.txt"))
                .unwrap()
                .contains("SECRET")
        );
    }

    /// The segments a path is drawn from: the bundle's own names, the names beside it and the
    /// links out of it, every spelling of a climb, and anything at all, up to past a name's limit.
    fn segment() -> impl Strategy<Value = String> {
        let known = prop::sample::select(vec![
            "",
            ".",
            "..",
            "...",
            "%2e%2e",
            "%2E%2e",
            "..%2f..",
            "..\\..",
            "\\",
            "%",
            "%00",
            "index.html",
            "assets",
            "index-abc123.js",
            ".env",
            "linked.txt",
            "out",
            "secret.txt",
            "up%2fsecret.txt",
            "up\\secret.txt",
            "dist",
            "é",
            "\u{202e}",
            "\u{fffd}",
            // Whole climbs, so a path reaches past the bundle often enough to be checked.
            "../secret.txt",
            "assets/../../secret.txt",
            "out/secret.txt",
            "out/dist/index.html",
        ])
        .prop_map(str::to_owned);
        prop_oneof![
            6 => known,
            1 => any::<String>(),
            1 => "[./%a-z0-9\\\\]{1,8}",
            1 => "[a-z]{200,600}",
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1024))]

        /// Whatever path a request carries, what it finds is a file inside the bundle, where it
        /// really is: never the bundle itself, nothing beside it, and nothing a link leads out to.
        #[test]
        fn any_path_finds_a_file_inside_the_bundle_or_nothing(
            segments in prop::collection::vec(segment(), 1..5),
        ) {
            let dir = TempDir::new("web-any");
            let root = bundle(&dir);
            std::os::unix::fs::symlink(dir.path(), root.join("out")).unwrap();
            // A request's path always starts at the root.
            let path = format!("/{}", segments.join("/"));
            if let Some((file, body)) = bundled(&root, &path) {
                let base = std::fs::canonicalize(&root).unwrap();
                prop_assert!(file.starts_with(&base) && file != base, "{path:?} found {file:?}");
                prop_assert_eq!(std::fs::canonicalize(&file).unwrap(), file.clone());
                prop_assert!(std::fs::metadata(&file).unwrap().is_file());
                prop_assert!(!String::from_utf8_lossy(&body).contains("SECRET"), "{path:?}");
            }
        }
    }

    #[test]
    fn puts_every_spelling_of_an_api_path_behind_pairing_or_reaches_no_api_route() {
        let dir = TempDir::new("web");
        let root = bundle(&dir);
        let router = daemon(&root);
        let spellings = [
            "/v1",
            "/v1/health",
            "//v1/health",
            "/v1//health",
            "/v1/./health",
            "/%76%31/health",
            "/V1/health",
            "/v1%2Fhealth",
        ];
        let answered =
            spellings.map(|path| ask(&router, "GET", path, &[]).body.contains("protocolId"));
        assert_eq!(answered, [false; 8]);
        // A browser let in is answered: it is the gate that held the API back.
        assert!(
            ask(&let_in(&root), "GET", "/v1/health", &[])
                .body
                .contains("protocolId")
        );
    }

    #[test]
    fn keeps_an_unknown_api_path_an_api_404_never_the_apps_page() {
        let dir = TempDir::new("web");
        let router = let_in(&bundle(&dir));
        let answer = ask(&router, "GET", "/v1/nothing", &[]);
        assert_eq!((answer.status, answer.body.contains(INDEX)), (404, false));
    }

    #[test]
    fn answers_only_get_and_head_off_the_api() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let origin = [("origin", "http://127.0.0.1:7900")];
        let statuses = ["HEAD", "POST", "PUT", "DELETE"]
            .map(|method| ask(&router, method, "/", &origin).status);
        assert_eq!(statuses, [200, 404, 404, 404]);
    }

    #[test]
    fn refuses_the_page_to_a_host_it_doesnt_admit_as_it_refuses_the_api() {
        let dir = TempDir::new("web");
        let router = daemon(&bundle(&dir));
        let answer = ask(&router, "GET", "/", &[("host", "evil.example:7900")]);
        assert_eq!((answer.status, answer.body.contains(INDEX)), (421, false));
    }

    #[test]
    fn looks_for_the_bundle_where_the_web_clients_build_leaves_it() {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let found = found(&checkout);
        let built = found.dist();
        // Its parent, not `dist/..`, which the kernel resolves only once `dist` exists.
        let web = built.parent().unwrap();
        assert_eq!(
            [
                web.join("vite.config.ts").exists(),
                web.join("index.html").exists(),
                built.ends_with("apps/web/dist"),
            ],
            [true; 3]
        );
        assert_eq!(
            Bundle::of(Path::new("/repo/target/debug/bazhen-daemon"), 0).dist(),
            Path::new("/repo/apps/web/dist")
        );
    }

    #[test]
    fn says_to_build_the_app_when_there_is_no_bundle_and_serves_the_api_regardless() {
        let empty = TempDir::new("web-unbuilt");
        let router = daemon(&unbuilt(&empty));
        let page = ask(&router, "GET", "/", &[]);
        let pairing = ask(&router, "POST", "/v1/pairing", &[]);
        assert_eq!(
            (page.status, page.body.as_str(), pairing.status),
            (404, NOT_BUILT, 403)
        );
    }

    #[test]
    fn an_install_without_its_page_says_it_is_broken_and_looks_at_no_folder_for_one() {
        // Where a checkout's daemon would find a build: three folders up.
        let dir = TempDir::new("web-install");
        build(&dir.path().join("apps/web/dist"));
        let program = dir.path().join("tools/bazhen/bazhen-daemon");
        let bundle = Bundle::of(&program, me());
        let (page, doctor) = seen(&bundle);
        let why = format!("{} has no page in it", program.display());
        assert_eq!(
            (page.status, page.body.as_str(), bundle.build(), doctor),
            (404, NO_PAGE, None, (Nullable::Null, Some(why)))
        );
    }

    #[test]
    fn names_the_bundle_to_doctor_once_it_is_built_and_null_before() {
        let (dir, empty) = (TempDir::new("web"), TempDir::new("web-unbuilt"));
        let (built, none) = (at(&bundle(&dir)), at(&unbuilt(&empty)));
        assert_eq!(
            [app(&built, &built.state()), app(&none, &none.state())],
            [
                (
                    Nullable::Value(built.dist().to_string_lossy().into_owned()),
                    None
                ),
                (Nullable::Null, None)
            ]
        );
    }

    /// A checkout as `make build` leaves one under a umask of 002: the directories up to the
    /// build writable by the user's group, and the build by no one but the user.
    fn checkout(dir: &TempDir) -> Bundle {
        let bundle = found(dir.path());
        build(bundle.dist());
        for entry in [
            dir.path(),
            &dir.path().join("apps"),
            &dir.path().join("apps/web"),
        ] {
            chmod(entry, 0o775);
        }
        bundle
    }

    /// What the page, doctor and the start-up line make of `bundle`.
    fn seen(bundle: &Bundle) -> (Answer, (Nullable<String>, Option<String>)) {
        let page = ask(&serving(bundle.clone()), "GET", "/", &[]);
        (page, app(bundle, &bundle.state()))
    }

    fn refused(why: &str) -> (Answer, (Nullable<String>, Option<String>)) {
        let page = Answer {
            status: 404,
            headers: vec![],
            body: NOT_BUILT.to_owned(),
        };
        (page, (Nullable::Null, Some(why.to_owned())))
    }

    const NOT_THEIRS: &str =
        "the daemon serves only a build in a checkout of this user's that no other user can write";

    #[test]
    fn serves_a_build_in_a_checkout_its_owners_group_may_write_above_the_build() {
        let dir = TempDir::new("web-checkout");
        let bundle = checkout(&dir);
        let (page, doctor) = seen(&bundle);
        assert_eq!(
            (page.status, page.body.as_str(), doctor),
            (
                200,
                INDEX,
                (
                    Nullable::Value(bundle.dist().to_string_lossy().into_owned()),
                    None
                )
            )
        );
    }

    #[test]
    fn serves_nothing_from_a_checkout_other_users_may_write_and_names_the_directory() {
        let dir = TempDir::new("web-shared");
        let bundle = checkout(&dir);
        // As /tmp is: anyone may make a directory in it.
        chmod(dir.path(), 0o1777);
        assert_eq!(
            seen(&bundle),
            refused(&format!(
                "{}: other users may write it; {NOT_THEIRS}",
                dir.path().display()
            ))
        );
    }

    /// The uid the daemon runs as is the seam: no test can make a directory another uid owns.
    #[test]
    fn serves_nothing_from_a_checkout_another_user_owns() {
        let dir = TempDir::new("web-theirs");
        let bundle = Bundle {
            uid: me() + 1,
            ..checkout(&dir)
        };
        assert_eq!(
            seen(&bundle),
            refused(&format!(
                "{}: it belongs to uid {}; {NOT_THEIRS}",
                dir.path().display(),
                me()
            ))
        );
    }

    #[test]
    fn serves_nothing_from_a_build_its_group_may_write_and_says_the_chmod_that_fixes_it() {
        let (dir, file) = (TempDir::new("web-group"), TempDir::new("web-group-file"));
        let (by_dir, by_file) = (checkout(&dir), checkout(&file));
        chmod(&by_dir.dist().join("assets"), 0o775);
        chmod(&by_file.dist().join("index.html"), 0o664);
        let fix = |bundle: &Bundle, entry: &str| {
            refused(&format!(
                "{}: other users may write it; `chmod -R g-w,o-w {}` fixes it, as `make build` leaves it",
                bundle.dist().join(entry).display(),
                bundle.dist().display()
            ))
        };
        assert_eq!(
            [seen(&by_dir), seen(&by_file)],
            [fix(&by_dir, "assets"), fix(&by_file, "index.html")]
        );
    }

    #[test]
    fn serves_nothing_a_symlink_on_the_way_to_the_build_leads_to_however_sound_that_build_is() {
        let (dir, elsewhere) = (TempDir::new("web-linked"), TempDir::new("web-elsewhere"));
        let bundle = checkout(&dir);
        let planted = build(&elsewhere.path().join("dist"));
        chmod(elsewhere.path(), 0o755);
        std::fs::remove_dir_all(bundle.dist()).unwrap();
        std::os::unix::fs::symlink(&planted, bundle.dist()).unwrap();
        assert_eq!(
            seen(&bundle),
            refused(&format!(
                "{}: it is a symlink; {NOT_THEIRS}",
                bundle.dist().display()
            ))
        );
        // What it leads to would be served from where it is: it is the link that keeps it out.
        assert_eq!(at(&planted).state(), State::Served);
    }

    /// Every header an answer of the page's may carry.
    const READ: [&str; 6] = [
        "content-type",
        "cache-control",
        "content-security-policy",
        "x-content-type-options",
        "referrer-policy",
        "content-length",
    ];

    /// Where the daemon that carries a build runs from, with no checkout around it.
    const PROGRAM: &str = "/opt/bazhen/bazhen-daemon";

    /// The build at `root`, as a daemon carries it.
    fn carried(root: &Path) -> Bundle {
        Bundle::carried(
            Path::new(PROGRAM),
            packed::read(packed::tests::packed(root)),
        )
    }

    /// A build in a folder and the same one carried are one page: whatever the path and however it
    /// is spelled, the status, the headers and the body are the same.
    #[test]
    fn answers_every_path_from_a_build_it_carries_as_from_the_same_build_in_a_folder() {
        let dir = TempDir::new("web-carried");
        let root = bundle(&dir);
        name(&root, &"1".repeat(64));
        let (folder, program) = (serving(at(&root)), serving(carried(&root)));
        let paths = [
            "/",
            "/index.html",
            "/icon.svg",
            "/build-id",
            "/assets/index-abc123.js",
            "/agents/agent_1",
            "/notebook/notes/plan.md",
            "/favicon.ico",
            "/a.b/c",
            "/assets",
            "/assets/",
            "/assets/index-gone.js",
            "/assets/gone/index.html",
            "/ASSETS/index-abc123.js",
            "/assets/INDEX-abc123.js",
            "/%61ssets/index-abc123.js",
            "/Icon.svg",
            "/icon.svg/",
            "//icon.svg",
            "/./icon.svg",
            "/.env",
            "/linked.txt",
            "/../secret.txt",
            "/%2e%2e/secret.txt",
            "/assets/../../secret.txt",
            "/assets/..%2f..%2fsecret.txt",
            "/assets/up%2fsecret.txt",
            "/files",
            "/files/grant/plan.md",
            "/v1/nothing",
            "/V1/health",
        ];
        for path in paths {
            for method in ["GET", "HEAD", "POST"] {
                let asked = |router| asking(router, method, path, &[], &READ);
                assert_eq!(asked(&program), asked(&folder), "{method} {path}");
            }
        }
        let page = asking(&program, "GET", "/assets/index-abc123.js", &[], &[]);
        assert_eq!((page.status, page.body.as_str()), (200, SCRIPT));
    }

    #[test]
    fn finds_no_file_in_a_build_it_carries_by_a_name_no_request_may_give() {
        let dir = TempDir::new("web-carried");
        let program = carried(&bundle(&dir));
        let found = [
            "/icon.svg",
            "/.env",
            "/assets/up%2fsecret.txt",
            "/assets/up\\secret.txt",
            "icon.svg",
        ]
        .map(|path| program.file(path, false).is_some());
        assert_eq!(found, [true, false, false, false, false]);
    }

    #[test]
    fn says_in_health_the_name_of_the_build_it_carries_if_that_is_a_hash() {
        let dir = TempDir::new("web-carried");
        let root = bundle(&dir);
        let health = |bundle| {
            said(&routed(bundle, |shared| {
                crate::testing::let_in(shared, |shared| http(&shared))
            }))
        };
        let unnamed = health(carried(&root));
        name(&root, "not a hash");
        let misnamed = health(carried(&root));
        name(&root, &"1".repeat(64));
        assert_eq!(
            [unnamed, misnamed, health(carried(&root))],
            [None, None, Some("1".repeat(64))]
        );
    }

    #[test]
    fn names_its_program_to_doctor_as_where_a_build_it_carries_is() {
        let dir = TempDir::new("web-carried");
        let (page, doctor) = seen(&carried(&bundle(&dir)));
        assert_eq!(
            (page.status, page.body.as_str(), doctor),
            (200, INDEX, (Nullable::Value(PROGRAM.to_owned()), None))
        );
    }

    #[test]
    fn serves_no_page_from_a_pack_it_cant_read_and_says_so_to_doctor() {
        let bundle = Bundle::carried(Path::new(PROGRAM), packed::read(b"not a pack".to_vec()));
        let (page, doctor) = seen(&bundle);
        let why = format!("the page in {PROGRAM} can't be read");
        assert_eq!(
            (page.status, page.body.as_str(), doctor),
            (404, NO_PAGE, (Nullable::Null, Some(why)))
        );
    }

    #[test]
    fn types_a_file_by_its_extension_as_hono_does() {
        let types = [
            "/b/index.html",
            "/b/assets/a.CSS",
            "/b/assets/font.woff2",
            "/b/assets/a.map",
            "/b/x.unknown",
            "/b/no-extension",
            "/b.d/plain",
            "/b/x.d-ts",
        ]
        .map(|path| content_type(Path::new(path)));
        assert_eq!(
            types,
            [
                "text/html; charset=utf-8",
                "text/css; charset=utf-8",
                "font/woff2",
                "application/json",
                "application/octet-stream",
                "application/octet-stream",
                "application/octet-stream",
                "application/octet-stream",
            ]
        );
    }
}
