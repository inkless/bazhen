//! A stand-in for another computer's opencode, and for what brings a person there: the real server on
//! a home of its own, and a port here that adds the server's login to each request, closes the
//! connection after its answer, and can be cut, led elsewhere or fall silent.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use bazhen_host_guard::{Leads, SpawnedGroup};
use bazhen_opencode::{address_in, answer};
use serde_json::{Value, json};

use crate::fake_chat::FakeChat;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Longer than a server takes to answer while it starts on a new home.
const UP: Duration = Duration::from_secs(90);

/// The login of every server here, `opencode:far`, which only the way to it knows.
const LOGIN: &str = "Authorization: Basic b3BlbmNvZGU6ZmFy";

/// An opencode server that others use too, on a home of its own.
#[derive(Debug)]
pub struct Far {
    /// Its home, whose `project` it works in.
    pub dir: PathBuf,
    /// The model its settings name.
    pub model: FakeChat,
    at: SocketAddr,
    /// Held open: the server ends when it closes.
    _input: ChildStdin,
    _server: SpawnedGroup,
}

impl Far {
    /// Starts `program`'s server on the home `dir`, whose settings name `model`.
    ///
    /// # Errors
    ///
    /// When it can't be started, or ends before it says where it is.
    pub fn start(program: &str, dir: PathBuf, model: FakeChat) -> Res<Self> {
        let mut command = Command::new(program);
        let (out, out_in) = std::io::pipe()?;
        let (input_out, input) = std::io::pipe()?;
        command
            .args(["serve", "--stdio", "--port", "0"])
            .current_dir(dir.join("project"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").ok_or("no PATH")?)
            .env("HOME", &dir)
            .env("LANG", "C.UTF-8")
            .env("SHELL", "/bin/sh")
            .env("OPENCODE_PASSWORD", "far")
            .env("OPENCODE_SERVER_PASSWORD", "far")
            .stdin(input_out)
            .stdout(out_in)
            .stderr(Stdio::null());
        let server = SpawnedGroup::spawn(&mut command, Leads::Session)?;
        drop(command);
        let mut lines = BufReader::new(out).lines();
        let at = loop {
            let line = lines.next().ok_or("the server never said where it is")??;
            if let Some((_, at)) = address_in(&line) {
                break at;
            }
        };
        thread::spawn(move || lines.for_each(drop));
        Ok(Self {
            dir,
            model,
            at,
            _input: ChildStdin::from(std::os::fd::OwnedFd::from(input)),
            _server: server,
        })
    }

    /// What the server answers a request.
    ///
    /// # Errors
    ///
    /// When the server can't be asked, or refuses.
    pub fn call(&self, method: &str, path: &str, body: &Value) -> Res<Value> {
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let mut to = TcpStream::connect(self.at)?;
        to.set_read_timeout(Some(UP))?;
        let length = body.len();
        write!(
            to,
            "{method} {path} HTTP/1.1\r\nHost: far\r\n{LOGIN}\r\nContent-Type: application/json\r\n\
             Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        )?;
        let mut response = Vec::new();
        to.read_to_end(&mut response)?;
        Ok(answer(path, &response)?)
    }

    /// What the server answers a `GET`.
    ///
    /// # Errors
    ///
    /// When the server can't be asked, or refuses.
    pub fn get(&self, path: &str) -> Res<Value> {
        self.call("GET", path, &Value::Null)
    }

    /// Makes a session in this server's project, as a person there does.
    ///
    /// # Errors
    ///
    /// When the server can't be asked, or refuses.
    pub fn makes(&self, id: &str) -> Res<()> {
        let session = json!({
            "id": id,
            "title": format!("title of {id}"),
            "location": { "directory": self.dir.join("project") },
        });
        self.call("POST", "/api/session", &session).map(drop)
    }

    /// The ids of its sessions, in order.
    ///
    /// # Errors
    ///
    /// When the server can't be asked, or refuses.
    pub fn sessions(&self) -> Res<Vec<String>> {
        let all = self.get("/api/session")?;
        let all = all.get("data").and_then(Value::as_array).cloned();
        let ids = all.unwrap_or_default().into_iter();
        let mut ids: Vec<String> = ids
            .filter_map(|one| Some(one.get("id")?.as_str()?.to_owned()))
            .collect();
        ids.sort_unstable();
        Ok(ids)
    }
}

/// Longer than the 5 seconds opencode's screen gives its server to say what it is.
const SLOW: Duration = Duration::from_secs(7);

#[derive(Debug, Default)]
struct Leading {
    to: Option<SocketAddr>,
    silent: bool,
    /// Whether what the server is waits, once its events are asked for.
    slow: bool,
    begun: bool,
    /// Whether the folder that a request names is dropped.
    drops_folders: bool,
    links: Vec<TcpStream>,
}

/// The way to a server: a port here that adds the login to each request, and takes one request on
/// each connection, which ends with its answer.
#[derive(Debug, Clone)]
pub struct Way {
    pub at: SocketAddr,
    leads: Arc<Mutex<Leading>>,
}

impl Way {
    /// A way that leads to `server`.
    ///
    /// # Errors
    ///
    /// When no loopback port can be bound.
    pub fn to(server: &Far) -> Res<Self> {
        let door = TcpListener::bind("127.0.0.1:0")?;
        let way = Self {
            at: door.local_addr()?,
            leads: Arc::default(),
        };
        way.lead(server);
        let serving = way.clone();
        thread::spawn(move || {
            for caller in door.incoming().flatten() {
                let serving = serving.clone();
                thread::spawn(move || {
                    let _ = serving.pass(&caller);
                    let _ = caller.shutdown(Shutdown::Both);
                });
            }
        });
        Ok(way)
    }

    fn leads(&self) -> MutexGuard<'_, Leading> {
        self.leads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Leads to `server` from now on.
    pub fn lead(&self, server: &Far) {
        self.leads().to = Some(server.at);
    }

    /// Ends every connection, and leads nowhere until it is led somewhere again.
    pub fn cut(&self) {
        let mut leads = self.leads();
        leads.to = None;
        for link in leads.links.drain(..) {
            let _ = link.shutdown(Shutdown::Both);
        }
    }

    /// Has the server take longer to say what it is than opencode's screen waits, from the time its
    /// screen is started.
    pub fn slow(&self) {
        self.leads().slow = true;
    }

    /// Drops the folder that a request names, so the server takes its own.
    pub fn drop_folders(&self) {
        self.leads().drops_folders = true;
    }

    /// Whether nothing is said any more, on connections that stay open.
    pub fn silent(&self, silent: bool) {
        self.leads().silent = silent;
    }

    fn pass(&self, caller: &TcpStream) -> Res<()> {
        let to = self.leads().to.ok_or("it leads nowhere")?;
        let far = TcpStream::connect(to)?;
        self.leads()
            .links
            .extend([caller.try_clone()?, far.try_clone()?]);
        thread::scope(|both| {
            both.spawn(|| {
                let _ = self.back(&far, caller);
                let _ = far.shutdown(Shutdown::Both);
                let _ = caller.shutdown(Shutdown::Both);
            });
            let _ = self.forth(caller, &far);
            let _ = far.shutdown(Shutdown::Write);
        });
        Ok(())
    }

    fn is_slow(&self) -> bool {
        let leads = self.leads();
        leads.slow && leads.begun
    }

    /// Waits while nothing may be said.
    fn hold(&self) {
        while self.leads().silent {
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn back(&self, mut far: &TcpStream, mut caller: &TcpStream) -> Res<()> {
        let mut some = [0; 4096];
        loop {
            let count = far.read(&mut some)?;
            if count == 0 {
                return Ok(());
            }
            self.hold();
            caller.write_all(some.get(..count).unwrap_or_default())?;
        }
    }

    /// Passes one request on with the login in its head, and nothing after it, but for one that
    /// becomes a socket.
    fn forth(&self, caller: &TcpStream, mut far: &TcpStream) -> Res<()> {
        let mut from = BufReader::new(caller);
        let (mut head, mut length) = (String::new(), 0);
        let (mut connection, mut socket) = (String::new(), false);
        loop {
            let mut line = String::new();
            if from.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if line == "\r\n" {
                break;
            }
            let lower = line.trim_end().to_ascii_lowercase();
            if let Some(value) = lower.strip_prefix("content-length:") {
                length = value.trim().parse()?;
            }
            if lower.starts_with("connection:") {
                connection = line;
                continue;
            }
            socket |= lower.starts_with("upgrade:");
            head.push_str(&line);
        }
        if !socket {
            "Connection: close\r\n".clone_into(&mut connection);
        }
        self.hold();
        if head.starts_with("GET /api/event") {
            self.leads().begun = true;
        }
        if head.starts_with("GET /api/info ") && self.is_slow() {
            thread::sleep(SLOW);
        }
        let mut body = vec![0; length];
        from.read_exact(&mut body)?;
        if self.leads().drops_folders {
            (head, body) = without_folder(&head, body)?;
        }
        far.write_all(format!("{head}{connection}{LOGIN}\r\n\r\n").as_bytes())?;
        far.write_all(&body)?;
        if socket {
            std::io::copy(&mut from, &mut far)?;
        } else {
            // Until the answer has ended the connection, which the caller may do sooner.
            std::io::copy(&mut from, &mut std::io::sink())?;
        }
        Ok(())
    }
}

/// A request without the folder it names, from its `head`, whose every line has its end, and `body`.
fn without_folder(head: &str, body: Vec<u8>) -> Res<(String, Vec<u8>)> {
    let (first, rest) = head.split_once("\r\n").ok_or("no first line")?;
    let first = match first.split_once('?') {
        Some((path, asked)) => {
            let asked = asked.strip_suffix(" HTTP/1.1").ok_or("no version")?;
            let others = asked.split('&').filter(|one| !one.starts_with("location"));
            let others = others.collect::<Vec<_>>().join("&");
            format!("{path}?{others} HTTP/1.1")
        }
        None => first.to_owned(),
    };
    let mut asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    let named = asked.as_object_mut().and_then(|it| it.remove("location"));
    if named.is_none() {
        return Ok((format!("{first}\r\n{rest}"), body));
    }
    let body = asked.to_string().into_bytes();
    let is_length = |line: &&str| line.to_ascii_lowercase().starts_with("content-length:");
    let others = rest.split_inclusive("\r\n").filter(|line| !is_length(line));
    let others: String = others.collect();
    let length = body.len();
    Ok((
        format!("{first}\r\n{others}Content-Length: {length}\r\n"),
        body,
    ))
}

impl Drop for Far {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
