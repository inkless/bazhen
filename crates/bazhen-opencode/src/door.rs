//! The address opencode's screen gets in place of its server's, when that is elsewhere: a port of
//! this machine's loopback that leads to the server found last, and only while it is the right one.
//!
//! opencode's screen connects again by itself. Where another server answers by then, it would drop
//! the session without a word, and begin a new one there with what is typed next. So the session is
//! asked for before each request is passed on, and the gate lets neither go to another program than
//! the one that was seen to lead to the right server.
//!
//! The screen takes the folder it was started in, here, for one of the server's, and won't start in
//! one that isn't here. It asks for that folder's files once, and begins its new sessions where the
//! answer is from, so the door has it answered for the session's folder. That goes for each listing
//! of a folder of that path, one of another session's there too.
//!
//! Terminals aren't for a session elsewhere, so none is made there.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::api::{ApiError, basic, encoded, has_session};
use crate::gate::Gate;

/// The most of a request's head that is read.
const HEAD_MAX: usize = 64 << 10;

/// How long a caller may take over its request's head.
const HEAD: Duration = Duration::from_secs(10);

const REFUSED: &[u8] =
    b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

const NO_TERMINAL: &str = r#"{"_tag":"ForbiddenError","message":"There are no terminals in a session on another computer."}"#;

/// Where the screen's folder leads.
#[derive(Clone, Copy, Debug)]
pub struct Folders<'a> {
    /// The one the screen was started in, here.
    pub here: &'a str,
    /// The session's, there.
    pub there: &'a str,
}

/// What the door knows of its session.
struct Known {
    session: String,
    login: String,
    folders: Option<(String, String)>,
}

/// Opens the door to `session` behind `gate`, for callers that give `password`, until this program
/// ends. `folder` is where the session is, if that can be named. Gives back the door's address.
pub(crate) fn open(
    gate: Arc<Gate>,
    session: &str,
    folder: Option<&str>,
    password: &str,
) -> io::Result<String> {
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = format!("http://{}", door.local_addr()?);
    let here = std::env::current_dir().ok();
    let here = here.as_deref().and_then(Path::to_str);
    let known = Arc::new(Known {
        session: session.to_owned(),
        login: basic(password),
        folders: here
            .zip(folder)
            .map(|(here, there)| (here.to_owned(), there.to_owned())),
    });
    thread::spawn(move || {
        for caller in door.incoming() {
            let Ok(caller) = caller else {
                // Out of files, say: it isn't asked for the next at once.
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            let (gate, known) = (Arc::clone(&gate), Arc::clone(&known));
            thread::spawn(move || {
                // A caller cut off asks again.
                let _ = lead(&caller, &gate, &known);
                let _ = caller.shutdown(Shutdown::Both);
            });
        }
    });
    Ok(address)
}

/// Leads one connection of a `caller` that is let in to the server, once that has `session`.
fn lead(caller: &TcpStream, gate: &Arc<Gate>, known: &Known) -> io::Result<()> {
    let folders = known.folders.as_ref();
    let folders = folders.map(|(here, there)| Folders { here, there });
    let on = |asked: &[u8], at| passed_on(asked, &known.login, at, folders);
    let asked = head(caller)?;
    // What the server is asked is decided before anything is opened to it.
    if on(&asked, SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).is_none() {
        return (&*caller).write_all(REFUSED);
    }
    if makes_terminal(&asked) {
        return say(caller, "403 Forbidden", NO_TERMINAL);
    }
    // It asks for its events once it is there, and outlives its server from then on.
    if asked.starts_with(b"GET /api/event") {
        gate.shown();
    }
    // opencode's screen ends when its first question, what its server is, waits for 5 seconds.
    if asked.starts_with(b"GET /api/info HTTP/1.1\r\n")
        && let Some(info) = gate.info()
    {
        return say(caller, "200 OK", &info);
    }
    let asking = gate.link()?;
    match has_session(&asking, &known.session) {
        Ok(true) => {}
        // It is there, and can't say now. Only this request isn't passed on.
        Err(ApiError::Status { .. }) => return Ok(()),
        Ok(false) | Err(_) => {
            asking.lost();
            return Ok(());
        }
    }
    drop(asking);
    let link = gate.link()?;
    let Some(asked) = on(&asked, link.at) else {
        return Ok(());
    };
    link.set_read_timeout(None)?;
    (&*link).write_all(&asked)?;
    thread::scope(|both| {
        both.spawn(|| {
            let ended = io::copy(&mut &*caller, &mut &*link);
            // One that ended well has said all it has to say, and may wait for the answer still.
            let how = if ended.is_ok() {
                Shutdown::Write
            } else {
                Shutdown::Both
            };
            let _ = link.shutdown(how);
        });
        let _ = io::copy(&mut &*link, &mut &*caller);
        let _ = link.shutdown(Shutdown::Both);
        let _ = caller.shutdown(Shutdown::Both);
    });
    Ok(())
}

/// Answers `caller` itself, with `body`, which is JSON.
fn say(mut caller: &TcpStream, status: &str, body: &str) -> io::Result<()> {
    let length = body.len();
    write!(
        caller,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
         Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
}

/// What `caller` sends until its request's head has ended, and what came with that.
fn head(mut caller: &TcpStream) -> io::Result<Vec<u8>> {
    let by = Instant::now() + HEAD;
    let mut asked = Vec::new();
    let mut some = [0; 4096];
    while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = by.saturating_duration_since(Instant::now());
        if left.is_zero() || asked.len() > HEAD_MAX {
            return Err(io::ErrorKind::InvalidData.into());
        }
        caller.set_read_timeout(Some(left))?;
        match caller.read(&mut some) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => asked.extend_from_slice(some.get(..n).unwrap_or_default()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    caller.set_read_timeout(None)?;
    Ok(asked)
}

/// A request as the server at `at` gets it, from `asked`, which holds its head and may hold more.
/// None unless it gives `login`, once.
///
/// The login is the door's alone, so it isn't passed on: the way to the server adds its own. Nor is
/// the door's address. The connection ends with the answer, as each is led to the server anew, but
/// for one that becomes a socket. The files of the screen's own folder are asked for in the one
/// there that `folders` has for it.
pub fn passed_on(
    asked: &[u8],
    login: &str,
    at: SocketAddr,
    folders: Option<Folders<'_>>,
) -> Option<Vec<u8>> {
    let end = asked.windows(4).position(|w| w == b"\r\n\r\n")?;
    let (head, rest) = asked.split_at_checked(end)?;
    let head = std::str::from_utf8(head).ok()?;
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let led = folders.and_then(|folders| led(first, folders));
    let mut on = led.unwrap_or_else(|| first.to_owned());
    let (mut logins, mut upgrades) = (0, false);
    let mut connection = String::new();
    for line in lines {
        let (name, value) = line.split_once(':')?;
        // A name with a space, a line that goes on from the one before or one that ends otherwise
        // could be read another way behind the door.
        let is_name = !name.is_empty() && name.bytes().all(|b| b.is_ascii_graphic());
        if !is_name || value.contains(['\r', '\n', '\0']) {
            return None;
        }
        match name.to_ascii_lowercase().as_str() {
            "authorization" => {
                if !is_same(value.trim(), login) {
                    return None;
                }
                logins += 1;
            }
            "host" => {}
            "connection" => {
                connection.push_str("\r\n");
                connection.push_str(line);
            }
            lower => {
                upgrades |= lower == "upgrade";
                on.push_str("\r\n");
                on.push_str(line);
            }
        }
    }
    if logins != 1 || on.contains(['\0']) || on.replace("\r\n", "").contains(['\r', '\n']) {
        return None;
    }
    if !upgrades {
        "\r\nConnection: close".clone_into(&mut connection);
    }
    let mut on = format!("{on}\r\nHost: {at}{connection}").into_bytes();
    on.extend_from_slice(rest);
    Some(on)
}

/// Whether `asked` would make a terminal on the server.
pub fn makes_terminal(asked: &[u8]) -> bool {
    let first = asked.split(|byte| *byte == b'\r').next();
    let first = first.and_then(|first| std::str::from_utf8(first).ok());
    let Some((method, target)) = first.and_then(|first| first.split_once(' ')) else {
        return false;
    };
    let path = target.split([' ', '?']).next().unwrap_or_default();
    let of_session = path
        .strip_prefix("/api/experimental/session/")
        .and_then(|rest| rest.split_once('/'));
    method == "POST"
        && (path == "/api/pty" || of_session.is_some_and(|(_, what)| what == "terminal"))
}

/// The first line of a request for the files of the screen's folder, asking for those of the
/// session's. None for any other.
fn led(first: &str, folders: Folders<'_>) -> Option<String> {
    let (before, query) = first.split_once('?')?;
    let (query, after) = query.split_once(' ')?;
    if before != "GET /api/fs/list" {
        return None;
    }
    let mut found = false;
    let query: Vec<String> = query
        .split('&')
        .map(|part| {
            let of_screen = part.split_once('=').filter(|(name, value)| {
                decoded(name) == b"location[directory]" && decoded(value) == folders.here.as_bytes()
            });
            found |= of_screen.is_some();
            of_screen.map_or_else(
                || part.to_owned(),
                |(name, _)| format!("{name}={}", encoded(folders.there)),
            )
        })
        .collect();
    found.then(|| format!("{before}?{} {after}", query.join("&")))
}

/// What a name or a value in a query stands for.
fn decoded(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&first, more)) = rest.split_first() {
        rest = more;
        let two = more.split_at_checked(2).filter(|_| first == b'%');
        let byte = two.and_then(|(hex, more)| {
            let hex = std::str::from_utf8(hex).ok()?;
            Some((u8::from_str_radix(hex, 16).ok()?, more))
        });
        out.push(match (first, byte) {
            (_, Some((byte, more))) => {
                rest = more;
                byte
            }
            (b'+', None) => b' ',
            (other, None) => other,
        });
    }
    out
}

/// Whether two texts are the same, in a time that says nothing of where they differ.
fn is_same(one: &str, other: &str) -> bool {
    let differs = one
        .bytes()
        .zip(other.bytes())
        .fold(0, |d, (a, b)| d | (a ^ b));
    one.len() == other.len() && differs == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: ([u8; 4], u16) = ([127, 0, 0, 1], 9);

    const FOLDERS: Folders<'_> = Folders {
        here: "/home/me/an app",
        there: "/work/über app",
    };

    fn on(asked: &str) -> Option<String> {
        let on = passed_on(asked.as_bytes(), &basic("secret"), AT.into(), Some(FOLDERS))?;
        Some(String::from_utf8(on).unwrap())
    }

    #[test]
    fn passes_a_request_on_without_the_doors_login_and_address() {
        let login = basic("secret");
        let asked = format!(
            "POST /api/x HTTP/1.1\r\nhost: 127.0.0.1:4\r\nauthorization: {login}\r\n\
             Connection: keep-alive\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        assert_eq!(
            on(&asked).unwrap(),
            "POST /api/x HTTP/1.1\r\nContent-Length: 2\r\nHost: 127.0.0.1:9\r\n\
             Connection: close\r\n\r\n{}"
        );
    }

    #[test]
    fn leaves_a_request_for_a_socket_its_upgrade() {
        let login = basic("secret");
        let asked = format!(
            "GET /s HTTP/1.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nAuthorization: {login}\r\n\r\n"
        );
        assert_eq!(
            on(&asked).unwrap(),
            "GET /s HTTP/1.1\r\nUpgrade: websocket\r\nHost: 127.0.0.1:9\r\nConnection: Upgrade\r\n\r\n"
        );
    }

    #[test]
    fn asks_for_the_files_of_the_sessions_folder_in_place_of_the_screens() {
        let first = |asked: &str| {
            let login = basic("secret");
            let on = on(&format!(
                "{asked} HTTP/1.1\r\nAuthorization: {login}\r\n\r\n"
            ))
            .unwrap();
            on.split(" HTTP/1.1\r\n").next().unwrap().to_owned()
        };
        let there = "/work/%C3%BCber%20app";
        for here in ["%2Fhome%2fme%2Fan%20app", "/home/me/an+app"] {
            assert_eq!(
                first(&format!(
                    "GET /api/fs/list?a=1&location%5Bdirectory%5D={here}&b=%2F"
                )),
                format!("GET /api/fs/list?a=1&location%5Bdirectory%5D={there}&b=%2F")
            );
        }
        // The rest is asked for as the screen asks it.
        for other in [
            "GET /api/fs/list?location[directory]=/home/me/an%20app/in",
            "GET /api/fs/list?path=/home/me/an%20app",
            "GET /api/fs/list?location[directory]=%",
            "GET /api/fs/list",
            "GET /api/model?location[directory]=/home/me/an%20app",
            "POST /api/fs/list?location[directory]=/home/me/an%20app",
        ] {
            assert_eq!(first(other), other);
        }
    }

    #[test]
    fn knows_the_requests_that_make_a_terminal() {
        let makes = |first: &str| makes_terminal(format!("{first} HTTP/1.1\r\n\r\n").as_bytes());
        for refused in [
            "POST /api/experimental/session/ses_one/terminal",
            "POST /api/experimental/session/ses_one/terminal?a=1",
            "POST /api/pty",
        ] {
            assert!(makes(refused), "{refused}");
        }
        for other in [
            "GET /api/experimental/session/ses_one/terminal",
            "POST /api/experimental/session/ses_one/terminal/read",
            "POST /api/session/ses_one/prompt",
            "POST /api/session/ses_one/shell",
            "GET /api/pty",
        ] {
            assert!(!makes(other), "{other}");
        }
    }

    #[test]
    fn lets_in_no_request_without_the_login_or_that_could_be_read_two_ways() {
        let login = basic("secret");
        for (n, headers) in [
            String::new(),
            format!("Authorization: {}\r\n", basic("other")),
            format!("Authorization: {login}x\r\n"),
            format!(
                "Authorization: {}\r\n",
                login.trim_end_matches('=').trim_end_matches('0')
            ),
            format!("X: Authorization: {login}\r\n"),
            format!("Authorization: {login}\r\nAuthorization: {login}\r\n"),
            format!("Authorization : {login}\r\n"),
            format!("Authorization: {login}\r\n more\r\n"),
            format!("Authorization: {login}\r\nX: a\nAuthorization: b\r\n"),
            format!("Authorization: {login}\r\nno header\r\n"),
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(on(&format!("GET / HTTP/1.1\r\n{headers}\r\n")), None, "{n}");
        }
        let split = format!("GET / HTTP/1.1\nX: a\r\nAuthorization: {login}\r\n\r\n");
        assert_eq!(on(&split), None);
    }
}
