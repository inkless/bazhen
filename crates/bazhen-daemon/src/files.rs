//! One folder's files, read-only, for the human: `GET /v1/files/<path>` answers a file's bytes, and
//! `POST` a ticket that opens that one file by a link, which carries no pass.
//! What the folder holds and how it is laid out is not the daemon's to know: a path is a path.
//!
//! Agents write this folder, and an HTML or SVG file opened at its address would run on the
//! daemon's origin, where the human's key is kept. So every answer is sandboxed
//! with no scripts: that is the line that keeps a file from acting as the human. The trust check
//! is only a sanity line beside it. It refuses a file another user could have changed, but the
//! user's private group can have other members (a sync daemon, say), and an agent is the user.
//!
//! A page of another site can't read a file either: it may not frame one, and a `<script>`,
//! stylesheet or image it points here is refused, by `Sec-Fetch-Site` where the browser sends it
//! and by `Cross-Origin-Resource-Policy` where it doesn't. `same-site` is refused too, so a client
//! served from another port of the same host reads a file only through the proxy, as one origin.
//!
//! A path is read as it was sent and each segment decoded once, here: a `%25` names a file with a
//! `%` in its name, never another escape. No symlink is followed below the folder, wherever it
//! leads, even one a folder was swapped for after its path was checked: the file is opened by a
//! walk no link can turn (`bazhen_fs_trust::open_beneath`). The folders' trust is still checked by
//! path, so a swap may pass that check, but it can't lead out of the folder or through a link.
//! Nothing the daemon serves from here has its mode changed.

use std::fs::File;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get};
use bazhen_fs_trust::{Refused, Untrusted, Writers, ancestry_refusal, open_beneath, untrusted};
use bazhen_protocol::daemon::ErrorCode;

use crate::routes::Shared;

/// On every answer: an inert, opaque document, whatever the file holds, that shows its own styles
/// and written-in pictures and loads nothing else, can't be framed, and no page of another origin
/// may load, and whose type is never sniffed.
const HEADERS: [(&str, &str); 5] = [
    (
        "content-security-policy",
        "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; frame-ancestors 'none'",
    ),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
    ("cache-control", "no-cache"),
    ("cross-origin-resource-policy", "same-origin"),
];

/// What a browser says of a request a page of another site made, which this route refuses.
const OTHER_SITES: [&str; 2] = ["cross-site", "same-site"];

/// The folder served, and who may write what it serves.
#[derive(Debug)]
pub(crate) struct Tree {
    root: PathBuf,
    uid: u32,
    writers: Writers,
}

/// Why a file isn't served.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
enum Refusal {
    #[error("no such file")]
    Missing,
    #[error("this file isn't served, as someone else could change it or a folder on its way: {0}")]
    Untrusted(Untrusted),
    #[error("a file isn't served to a page of another site")]
    OtherSite,
}

impl Tree {
    /// The folder at `root`, its entries trusted when they are `uid`'s and no one outside
    /// `writers` may write them.
    pub(crate) fn new(root: PathBuf, uid: u32, writers: Writers) -> Self {
        Self { root, uid, writers }
    }

    /// Where the folder is, as the config or the environment names it; none for a path that isn't
    /// text.
    pub(crate) fn folder(&self) -> Option<&str> {
        self.root.to_str()
    }

    /// The file at `below`, opened once and checked by its handle.
    fn open(&self, below: &Path) -> Result<File, Refusal> {
        let root = std::fs::canonicalize(&self.root).map_err(|_| Refusal::Missing)?;
        let path = root.join(below);
        let folder = path.parent().unwrap_or(&root);
        if let Some(refused) = ancestry_refusal(folder, &root, self.uid, self.writers) {
            return Err(match refused {
                Refused::Untrusted { why, .. } if why != Untrusted::Symlink => {
                    Refusal::Untrusted(why)
                }
                _ => Refusal::Missing,
            });
        }
        // Not blocking, so a FIFO is answered rather than waited on.
        let file = open_beneath(&root, below).map_err(|err| {
            if let Some(cause) = system_cause(&err).filter(|cause| first_time(cause)) {
                tracing::warn!("bazhen: files: a file isn't served, as {cause}");
            }
            Refusal::Missing
        })?;
        let meta = file.metadata().map_err(|_| Refusal::Missing)?;
        if !meta.is_file() {
            return Err(Refusal::Missing);
        }
        match untrusted(&meta, self.uid, self.writers) {
            Some(why) => Err(Refusal::Untrusted(why)),
            None => Ok(file),
        }
    }
}

/// Why `err` refused a file where the system, not the file, is the cause: said in the log, as
/// the human sees only a 404. Never the path.
fn system_cause(err: &std::io::Error) -> Option<&'static str> {
    use rustix::io::Errno;
    let code = err.raw_os_error();
    if code == Some(Errno::NOSYS.raw_os_error()) {
        Some("the kernel has no openat2 (Linux 5.6 has it), so no file is")
    } else if code == Some(Errno::PERM.raw_os_error()) {
        Some("openat2 isn't permitted here, as a seccomp filter may forbid it, so no file is")
    } else if code == Some(Errno::XDEV.raw_os_error()) {
        Some("a folder below the folder served is another mount, which isn't crossed")
    } else if err.kind() == std::io::ErrorKind::Unsupported {
        Some("this system can't open a file without following a link, so no file is")
    } else {
        None
    }
}

/// Whether `cause` is said for the first time since the daemon started.
fn first_time(cause: &'static str) -> bool {
    static SAID: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    first_in(&SAID, cause)
}

/// Whether `cause` isn't in `said` yet, which it is afterwards.
fn first_in(said: &std::sync::Mutex<Vec<&'static str>>, cause: &'static str) -> bool {
    said.lock().is_ok_and(|mut said| {
        let first = !said.contains(&cause);
        if first {
            said.push(cause);
        }
        first
    })
}

/// The path below the folder that `raw`, as it was sent, names: each segment decoded once, then
/// a plain name. `None` for any other.
pub fn below(raw: &str) -> Option<PathBuf> {
    raw.split('/')
        .map(|segment| decoded(segment).filter(|name| crate::web::plain_name(name)))
        .collect()
}

/// `segment` with each `%XX` decoded once, or `None` where an escape is cut short or isn't hex, or
/// what it decodes to isn't UTF-8.
fn decoded(segment: &str) -> Option<String> {
    let hex = |b: Option<u8>| {
        b.and_then(|b| char::from(b).to_digit(16))
            .and_then(|d| u8::try_from(d).ok())
    };
    let mut bytes = Vec::with_capacity(segment.len());
    let mut rest = segment.bytes();
    while let Some(b) = rest.next() {
        if b == b'%' {
            let high = hex(rest.next())?;
            let low = hex(rest.next())?;
            bytes.push(high << 4 | low);
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8(bytes).ok()
}

/// The route: `GET` (and so `HEAD`) served, `POST` answered with a ticket, any other method as no
/// route, and every answer, whichever, refused to another site's page and carrying `HEADERS`.
pub(crate) fn route() -> MethodRouter<crate::routes::Shared> {
    get(serve)
        .post(crate::paired::ticket)
        .fallback(crate::routes::unrouted)
        .layer(middleware::from_fn(fenced))
}

/// `request` answered, unless a page of another site made it, with `HEADERS` on the answer.
async fn fenced(request: Request, next: Next) -> Response {
    let site = request.headers().get("sec-fetch-site");
    let mut answer = if site.is_some_and(|site| OTHER_SITES.iter().any(|other| site == *other)) {
        refused(&Refusal::OtherSite)
    } else {
        next.run(request).await
    };
    with_headers(&mut answer);
    answer
}

fn with_headers(answer: &mut Response) {
    for (name, value) in HEADERS {
        answer.headers_mut().insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    }
}

/// What a link whose ticket has run out opens, as a reload of it does.
pub(crate) fn run_out() -> Response {
    let page = "<!doctype html><meta charset=\"utf-8\">\
        <meta name=\"viewport\" content=\"width=device-width\"><title>Bazhen</title>\
        <p style=\"font: 16px system-ui; margin: 2rem\">Open it again from Bazhen.</p>";
    let mut answer = (StatusCode::UNAUTHORIZED, axum::response::Html(page)).into_response();
    with_headers(&mut answer);
    answer
}

/// `GET /v1/files/<path>`.
async fn serve(State(shared): State<Shared>, uri: Uri) -> Response {
    let named = uri.path().strip_prefix("/files/").and_then(below);
    let (Some(tree), Some(below)) = (shared.files, named) else {
        return refused(&Refusal::Missing);
    };
    let kind = crate::web::content_type(&below);
    match tokio::task::spawn_blocking(move || tree.open(&below)).await {
        Ok(Ok(file)) => (
            [(header::CONTENT_TYPE, kind)],
            Body::from_stream(tokio_util::io::ReaderStream::new(
                tokio::fs::File::from_std(file),
            )),
        )
            .into_response(),
        Ok(Err(refusal)) => refused(&refusal),
        Err(err) => crate::routes::internal(&crate::joined::said(&err)),
    }
}

/// The answer to a path that names no file.
pub(crate) fn missing() -> Response {
    refused(&Refusal::Missing)
}

fn refused(refusal: &Refusal) -> Response {
    let (status, code) = match refusal {
        Refusal::Missing => (StatusCode::NOT_FOUND, ErrorCode::NotFound),
        Refusal::Untrusted(_) | Refusal::OtherSite => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
    };
    crate::routes::fail(status, code, &refusal.to_string())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    use std::sync::Arc;

    use axum::Router;
    use axum::extract::Request;
    use tower::ServiceExt as _;

    use super::*;
    use crate::guard;
    use crate::routes::{Stop, http_router};
    use crate::testing::TempDir;

    const HOST: &str = "127.0.0.1:7900";

    fn me() -> u32 {
        rustix::process::getuid().as_raw()
    }

    fn chmod(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        std::fs::symlink_metadata(path).unwrap().mode() & 0o7777
    }

    /// A folder to serve, beside a secret it must never reach, every entry writable by its owner
    /// alone whatever the umask: `root/notes/plan.md` among names a climb or a second decode would
    /// land on.
    fn folder(dir: &TempDir) -> PathBuf {
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(dir.path().join("secret.txt"), "SECRET").unwrap();
        for (name, body) in [
            ("notes/plan.md", "PLAN"),
            ("notes/page.html", "<script>alert(1)</script>"),
            ("a b.md", "SPACED"),
            ("%41.md", "PERCENT"),
            ("A.md", "SECRET: decoded twice"),
            ("notes\\plan.md", "SECRET: a backslash"),
            (".secret", "SECRET: a dotfile"),
            (".hidden/x.md", "SECRET: a dotfolder"),
        ] {
            std::fs::write(root.join(name), body).unwrap();
            chmod(&root.join(name), 0o644);
        }
        for entry in [&root, &root.join("notes"), &root.join(".hidden")] {
            chmod(entry, 0o755);
        }
        root
    }

    fn tree(root: &Path, writers: Writers) -> Tree {
        Tree::new(root.to_path_buf(), me(), writers)
    }

    fn serving(files: Option<Arc<Tree>>) -> Router {
        with_a_stranger(files).0
    }

    /// A daemon as one it lets in asks it, and as one that shows no pass does.
    fn with_a_stranger(files: Option<Arc<Tree>>) -> (Router, Router) {
        let http = |shared| http_router(&shared, guard::allowlists(7900, &[], &[]));
        let mut stranger = None;
        let let_in = crate::testing::on_an_empty_store(|writer| {
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer);
            shared.files = files;
            stranger = Some(http(shared.clone()));
            crate::testing::let_in(shared, http)
        });
        (let_in, stranger.unwrap())
    }

    fn daemon(tree: Tree) -> Router {
        serving(Some(Arc::new(tree)))
    }

    /// An answer's status, the headers named, and its body as text.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Answer {
        status: u16,
        headers: Vec<Option<String>>,
        body: String,
    }

    const READ: [&str; 6] = [
        "content-type",
        "content-security-policy",
        "x-content-type-options",
        "referrer-policy",
        "cache-control",
        "cross-origin-resource-policy",
    ];

    fn ask(router: &Router, method: &str, path: &str) -> Answer {
        ask_with(router, method, path, &[])
    }

    fn ask_with(router: &Router, method: &str, path: &str, headers: &[(&str, &str)]) -> Answer {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", HOST);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(axum::body::Body::empty()).unwrap();
        crate::testing::runtime().block_on(async {
            let response = router.clone().oneshot(request).await.unwrap();
            let headers = READ
                .iter()
                .map(|name| {
                    response
                        .headers()
                        .get(*name)
                        .map(|v| v.to_str().unwrap().to_owned())
                })
                .collect();
            let status = response.status().as_u16();
            let body = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            Answer {
                status,
                headers,
                body: String::from_utf8_lossy(&body).into_owned(),
            }
        })
    }

    fn get(router: &Router, path: &str) -> (u16, String) {
        let answer = ask(router, "GET", path);
        (answer.status, answer.body)
    }

    fn sandboxed(kind: &str) -> Vec<Option<String>> {
        [
            kind,
            "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; frame-ancestors 'none'",
            "nosniff",
            "no-referrer",
            "no-cache",
            "same-origin",
        ]
        .map(|v| Some(v.to_owned()))
        .to_vec()
    }

    const MISSING: &str = r#"{"error":"not_found","message":"no such file"}"#;

    /// A link carries no pass, so a ticket opens its one file to whoever has it, as often as a
    /// browser fetches it, and nothing else.
    #[test]
    fn opens_the_one_file_a_ticket_names_to_a_caller_nobody_was_seen_to_be() {
        let dir = TempDir::new("files-ticket");
        let (router, stranger) =
            with_a_stranger(Some(Arc::new(tree(&folder(&dir), Writers::Owner))));
        let given = ask(&router, "POST", "/v1/files/a%20b.md");
        let given: serde_json::Value = serde_json::from_str(&given.body).unwrap();
        let ticket = given["ticket"].as_str().unwrap();
        let through = |method, address: &str, ticket: &str| {
            let path = format!("/v1/files/{address}?ticket={ticket}");
            ask(&stranger, method, &path)
        };
        for (method, body) in [("GET", "SPACED"), ("HEAD", ""), ("GET", "SPACED")] {
            let answer = through(method, "a%20b.md", ticket);
            assert_eq!((answer.status, answer.body.as_str()), (200, body));
            assert_eq!(answer.headers[1..], sandboxed("")[1..]);
        }
        let run_out = through("GET", "a%20b.md", "another");
        assert_eq!(run_out.status, 401);
        assert!(run_out.body.contains("Open it again from Bazhen"));
        assert_eq!(run_out.headers, sandboxed("text/html; charset=utf-8"));
        assert_eq!(through("GET", "notes/plan.md", ticket), run_out);
        // Neither another ticket, nor any other route.
        assert_eq!(through("POST", "a%20b.md", ticket).status, 401);
        let state = format!("/v1/state?ticket={ticket}");
        assert_eq!(ask(&stranger, "GET", &state).status, 401);
        let upgrade = [("connection", "Upgrade"), ("upgrade", "websocket")];
        let address = format!("/v1/files/a%20b.md?ticket={ticket}");
        assert_eq!(ask_with(&stranger, "GET", &address, &upgrade).status, 401);
        assert_eq!(ask(&router, "POST", "/v1/files/../secret.txt").status, 404);
    }

    #[test]
    fn serves_a_file_s_bytes_by_its_type_sandboxed_so_no_page_of_it_runs_as_the_human() {
        let dir = TempDir::new("files");
        let router = daemon(tree(&folder(&dir), Writers::Owner));
        assert_eq!(
            [
                ask(&router, "GET", "/v1/files/notes/page.html"),
                ask(&router, "HEAD", "/v1/files/notes/page.html"),
            ],
            [
                Answer {
                    status: 200,
                    headers: sandboxed("text/html; charset=utf-8"),
                    body: "<script>alert(1)</script>".to_owned(),
                },
                Answer {
                    status: 200,
                    headers: sandboxed("text/html; charset=utf-8"),
                    body: String::new(),
                },
            ]
        );
    }

    #[test]
    fn sandboxes_a_refusal_too() {
        let dir = TempDir::new("files");
        let router = daemon(tree(&folder(&dir), Writers::Owner));
        assert_eq!(
            ask(&router, "GET", "/v1/files/notes/gone.md"),
            Answer {
                status: 404,
                headers: sandboxed("application/json"),
                body: MISSING.to_owned(),
            }
        );
    }

    #[test]
    fn refuses_a_file_to_a_page_of_another_site_but_serves_its_own_and_one_the_human_opened() {
        let dir = TempDir::new("files");
        let router = daemon(tree(&folder(&dir), Writers::Owner));
        let asked = |site: Option<&str>| {
            let headers: Vec<_> = site
                .map(|site| ("sec-fetch-site", site))
                .into_iter()
                .collect();
            ask_with(&router, "GET", "/v1/files/notes/plan.md", &headers)
        };
        let other = Answer {
            status: 403,
            headers: sandboxed("application/json"),
            body:
                r#"{"error":"forbidden","message":"a file isn't served to a page of another site"}"#
                    .to_owned(),
        };
        let served = Answer {
            status: 200,
            headers: sandboxed("application/octet-stream"),
            body: "PLAN".to_owned(),
        };
        assert_eq!(
            [
                Some("cross-site"),
                Some("same-site"),
                Some("same-origin"),
                Some("none"),
                None
            ]
            .map(asked),
            [other.clone(), other, served.clone(), served.clone(), served]
        );
    }

    #[test]
    fn sandboxes_the_answer_to_a_method_it_doesnt_serve() {
        let dir = TempDir::new("files");
        let router = daemon(tree(&folder(&dir), Writers::Owner));
        let answer = ask(&router, "PUT", "/v1/files/notes/plan.md");
        assert_eq!(
            (
                answer.status,
                &answer.headers[1..],
                answer.body.contains("PLAN")
            ),
            (404, &sandboxed("")[1..], false)
        );
    }

    #[test]
    fn decodes_each_segment_once_so_an_escaped_percent_names_a_file_with_one() {
        let dir = TempDir::new("files");
        let router = daemon(tree(&folder(&dir), Writers::Owner));
        assert_eq!(
            [
                "/v1/files/a%20b.md",
                "/v1/files/%2541.md",
                "/v1/files/notes/plan%2Emd",
            ]
            .map(|path| get(&router, path)),
            [
                (200, "SPACED".to_owned()),
                (200, "PERCENT".to_owned()),
                (200, "PLAN".to_owned()),
            ]
        );
    }

    #[test]
    fn serves_nothing_by_a_name_that_climbs_hides_or_joins_segments_however_it_is_spelled() {
        let dir = TempDir::new("files");
        let router = daemon(tree(&folder(&dir), Writers::Owner));
        let paths = [
            "/v1/files/../secret.txt",
            "/v1/files/%2e%2e/secret.txt",
            "/v1/files/%2E%2E/secret.txt",
            "/v1/files/notes/%2e%2e/%2e%2e/secret.txt",
            "/v1/files/notes/..%2f..%2fsecret.txt",
            "/v1/files/%252e%252e/secret.txt",
            "/v1/files/./notes/plan.md",
            "/v1/files/notes//plan.md",
            "/v1/files/notes%2Fplan.md",
            "/v1/files/notes%5Cplan.md",
            "/v1/files/notes/plan.md%00",
            "/v1/files/.secret",
            "/v1/files/%2esecret",
            "/v1/files/.hidden/x.md",
            "/v1/files/%41.md%",
            "/v1/files/%4",
            "/v1/files/%zz.md",
            "/v1/files/%ff.md",
        ];
        let answers = paths.map(|path| get(&router, path));
        let served: Vec<_> = paths
            .iter()
            .zip(&answers)
            .filter(|(_, (status, body))| *status != 404 || body.contains("SECRET"))
            .collect();
        assert_eq!(served, Vec::<(&&str, &(u16, String))>::new());
        // The same folder serves its own file, so it is each spelling that reaches nothing.
        assert_eq!(
            get(&router, "/v1/files/notes/plan.md"),
            (200, "PLAN".to_owned())
        );
    }

    #[test]
    fn follows_no_symlink_below_the_folder_even_one_that_leads_inside_it() {
        let dir = TempDir::new("files");
        let root = folder(&dir);
        std::os::unix::fs::symlink(dir.path(), root.join("out")).unwrap();
        std::os::unix::fs::symlink(root.join("notes/plan.md"), root.join("inside.md")).unwrap();
        std::os::unix::fs::symlink(root.join("notes"), root.join("linked")).unwrap();
        let router = daemon(tree(&root, Writers::Owner));
        assert_eq!(
            [
                "/v1/files/out/secret.txt",
                "/v1/files/inside.md",
                "/v1/files/linked/plan.md",
            ]
            .map(|path| get(&router, path)),
            [
                (404, MISSING.to_owned()),
                (404, MISSING.to_owned()),
                (404, MISSING.to_owned())
            ]
        );
        // What each leads to is there, and served by its own name.
        assert_eq!(
            [
                std::fs::read_to_string(root.join("linked/plan.md")).unwrap(),
                get(&router, "/v1/files/notes/plan.md").1,
            ],
            ["PLAN", "PLAN"]
        );
    }

    #[test]
    fn follows_a_symlink_to_the_folder_itself_as_the_user_configured_it() {
        let dir = TempDir::new("files");
        let root = folder(&dir);
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let router = daemon(tree(&link, Writers::Owner));
        assert_eq!(
            get(&router, "/v1/files/notes/plan.md"),
            (200, "PLAN".to_owned())
        );
    }

    #[test]
    fn serves_no_folder_no_fifo_and_never_waits_on_one() {
        let dir = TempDir::new("files");
        let root = folder(&dir);
        let made = std::process::Command::new("mkfifo")
            .arg(root.join("pipe"))
            .status()
            .unwrap();
        assert!(made.success(), "mkfifo: {made}");
        let router = daemon(tree(&root, Writers::Owner));
        assert_eq!(
            [
                "/v1/files/notes",
                "/v1/files/pipe",
                "/v1/files/",
                "/v1/files/notes/plan.md",
            ]
            .map(|path| get(&router, path).0),
            [404, 404, 404, 200]
        );
    }

    #[test]
    fn serves_nothing_where_no_folder_is_given() {
        let dir = TempDir::new("files");
        let root = folder(&dir);
        let given = daemon(tree(&root, Writers::Owner));
        assert_eq!(
            [&serving(None), &given].map(|router| get(router, "/v1/files/notes/plan.md").0),
            [404, 200]
        );
    }

    #[test]
    fn refuses_a_file_someone_else_could_change_saying_why_but_never_where() {
        let dir = TempDir::new("files");
        let root = folder(&dir);
        let plan = root.join("notes/plan.md");
        let refused = |router: &Router| get(router, "/v1/files/notes/plan.md");
        let writable = |why: &str| {
            (
                403,
                format!(
                    r#"{{"error":"forbidden","message":"this file isn't served, as someone else could change it or a folder on its way: {why}"}}"#
                ),
            )
        };
        let mut found = Vec::new();
        for entry in [&root, &root.join("notes"), &plan] {
            let was = mode(entry);
            chmod(entry, was | 0o002);
            found.push(refused(&daemon(tree(&root, Writers::Owner))));
            chmod(entry, was);
        }
        let another = Tree::new(root.clone(), me() + 1, Writers::Owner);
        found.push(refused(&daemon(another)));
        assert_eq!(
            found,
            [
                writable("other users may write it"),
                writable("other users may write it"),
                writable("other users may write it"),
                writable(&format!("it belongs to uid {}", me())),
            ]
        );
        assert!(found.iter().all(|(_, body)| !body.contains("notes")));
    }

    #[test]
    fn trusts_a_group_write_by_the_user_s_private_group_alone() {
        let dir = TempDir::new("files");
        let root = folder(&dir);
        for entry in [&root, &root.join("notes"), &root.join("notes/plan.md")] {
            chmod(entry, mode(entry) | 0o020);
        }
        let group = std::fs::metadata(root.join("notes/plan.md")).unwrap().gid();
        assert_eq!(
            [
                Writers::Private(group),
                Writers::Private(group.wrapping_add(1)),
                Writers::Owner,
            ]
            .map(|writers| get(
                &daemon(tree(&root, writers)),
                "/v1/files/notes/plan.md"
            )
            .0),
            [200, 403, 403]
        );
    }

    #[test]
    fn changes_no_mode_of_the_folder_or_what_it_holds_when_it_refuses_them() {
        let dir = TempDir::new("files");
        let root = folder(&dir);
        let entries = [root.clone(), root.join("notes"), root.join("notes/plan.md")];
        for (entry, set) in entries.iter().zip([0o775, 0o777, 0o666]) {
            chmod(entry, set);
        }
        let before = entries.each_ref().map(|entry| mode(entry));
        let router = daemon(tree(&root, Writers::Owner));
        let status = get(&router, "/v1/files/notes/plan.md").0;
        assert_eq!(
            (status, entries.each_ref().map(|entry| mode(entry))),
            (403, before)
        );
    }

    #[test]
    fn names_once_a_cause_of_the_system_s_for_a_file_refused_but_none_for_the_file_s_own() {
        use rustix::io::Errno;
        let causes = [
            Errno::NOSYS,
            Errno::PERM,
            Errno::XDEV,
            Errno::NOENT,
            Errno::LOOP,
        ]
        .map(|errno| system_cause(&std::io::Error::from(errno)));
        let unsupported = system_cause(&std::io::ErrorKind::Unsupported.into());
        // A list of the test's own, so what the daemon's serving said can't count.
        let said = std::sync::Mutex::new(Vec::new());
        assert_eq!(
            (
                causes.map(|cause| cause.is_some()),
                unsupported.is_some(),
                causes[2].map(|cause| first_in(&said, cause)),
                causes[2].map(|cause| first_in(&said, cause)),
            ),
            (
                [true, true, true, false, false],
                true,
                Some(true),
                Some(false)
            )
        );
    }

    #[test]
    fn decodes_a_segment_once_and_refuses_an_escape_cut_short_or_bytes_that_arent_text() {
        assert_eq!(
            [
                "a%20b",
                "%2541",
                "%2e%2E",
                "%e2%9c%93",
                "%",
                "%4",
                "%g1",
                "%ff"
            ]
            .map(decoded),
            [
                Some("a b".to_owned()),
                Some("%41".to_owned()),
                Some("..".to_owned()),
                Some("✓".to_owned()),
                None,
                None,
                None,
                None,
            ]
        );
    }
}
