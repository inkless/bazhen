//! The harnesses this daemon serves, built over what it takes from the world: the hook client they
//! run, the daemon's own environment and the one captured for agents, and the files they read.

use std::ffi::OsStr;
use std::sync::Arc;

use bazhen_harness::{HarnessDeps, Harnesses, Listed, ServerId, production, through};

use crate::agents::transcript::TranscriptReader;
use crate::config::NamedLaunchers;
use crate::env::Env;
use bazhen_secret::random_bytes;

/// One shell word, whatever the string holds.
pub(crate) fn word(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The hook client as a shell command, which a harness runs through a shell with the event
/// appended, so its path stays whole whatever it holds. The client replaces that shell, so the
/// harness is its parent.
pub(crate) fn hook_command(client: &str) -> String {
    format!("exec {}", word(client))
}

/// A random UUID, as `randomUUID` gives one: version 4, its variant set.
fn new_session_id() -> String {
    let mut bytes = random_bytes::<16>().unwrap_or_else(|err| {
        tracing::warn!(
            "bazhen: no random bytes for a session id, so it is made from the time: {err}"
        );
        unique_bytes()
    });
    let [.., version, _, variant, _, _, _, _, _, _, _] = &mut bytes;
    *version = (*version & 0x0f) | 0x40;
    *variant = (*variant & 0x3f) | 0x80;
    let hex: String = bytes
        .iter()
        .flat_map(|b| [b >> 4, b & 0x0f])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect();
    let part = |range: std::ops::Range<usize>| hex.get(range).unwrap_or_default().to_owned();
    format!(
        "{}-{}-{}-{}-{}",
        part(0..8),
        part(8..12),
        part(12..16),
        part(16..20),
        part(20..32)
    )
}

/// Bytes no other call in this daemon gives, for a session id when the kernel gives none: the
/// SHA-256 of the time, this process and a count of the calls. A launch has minted its agent's
/// ids from the kernel's bytes just before, so this is all but never taken.
fn unique_bytes() -> [u8; 16] {
    use sha2::{Digest as _, Sha256};
    use std::sync::atomic::{AtomicU64, Ordering};
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seed = format!(
        "{now}.{}.{}",
        std::process::id(),
        CALLS.fetch_add(1, Ordering::Relaxed)
    );
    let digest = Sha256::digest(seed.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(digest.get(..16).unwrap_or(&[0; 16]));
    bytes
}

/// What the served harnesses are built over.
#[derive(Clone)]
pub(crate) struct World {
    /// What hooks are given to run: the stable link to the installed client.
    pub(crate) hook: String,
    /// The environment captured for agents.
    pub(crate) user_env: Env,
    pub(crate) home: String,
    pub(crate) socket: String,
    /// The `bazhen` built beside the daemon, which Codex threads run as their tool server.
    pub(crate) agent_cli: Option<String>,
}

/// Its captured environment by name alone: a value may be a secret of the user's.
impl std::fmt::Debug for World {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("World")
            .field("hook", &self.hook)
            .field("user_env", &self.user_env.keys().collect::<Vec<_>>())
            .field("home", &self.home)
            .field("socket", &self.socket)
            .field("agent_cli", &self.agent_cli)
            .finish()
    }
}

/// The regular files directly in `dir`, not following links, with when each was last written.
fn listed(dir: &str) -> Vec<Listed> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let modified = entry.metadata().ok()?.modified().ok()?;
            let ms = modified
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
            Some(Listed {
                name: entry.file_name().into_string().ok()?,
                modified_ms: ms,
            })
        })
        .collect()
}

/// The harnesses this daemon serves, as `production` builds them, over `world`, and one more for
/// each of `launchers` whose command starts a server.
pub(crate) fn served(world: World, launchers: &NamedLaunchers) -> Harnesses {
    let World {
        hook,
        user_env,
        home,
        socket,
        agent_cli,
    } = world;
    let transcripts = Arc::new(TranscriptReader::new(Box::new(|message| {
        tracing::warn!("bazhen: {message}");
    })));
    let deps = HarnessDeps {
        new_session_id: Box::new(new_session_id),
        hook_command: hook_command(&hook),
        daemon_env: Box::new(|name| std::env::var(name).ok()),
        user_env: Box::new(move |name| {
            user_env
                .get(OsStr::new(name))
                .and_then(|value| value.to_str())
                .map(str::to_owned)
        }),
        home,
        read_file: Box::new(|path| {
            std::fs::read(path)
                .ok()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        }),
        scan_transcript: Box::new({
            let transcripts = Arc::clone(&transcripts);
            move |path, line| transcripts.scan(path, line)
        }),
        scan_transcript_back: Box::new(move |path, line| transcripts.scan_back(path, line)),
        list_dir: Box::new(listed),
        now_ms: Box::new(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        }),
        daemon_socket: socket,
        real_path: Arc::new(|path| {
            std::fs::canonicalize(path)
                .ok()
                .map(|real| real.to_string_lossy().into_owned())
        }),
        agent_cli,
    };
    let launched: Vec<_> = launchers
        .named
        .iter()
        .filter_map(|(name, entry)| Some((name, entry.as_ref().ok()?)))
        .filter_map(|(name, launcher)| {
            let command = launcher.command.clone();
            let harness = through(&deps, launcher.tool, name.clone(), command)?;
            Some((ServerId::of(launcher.tool, Some(name.clone())), harness))
        })
        .collect();
    launched
        .into_iter()
        .fold(production(deps), |served, (server, harness)| {
            served.and(server, harness)
        })
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use std::collections::BTreeMap;

    use bazhen_harness::{HarnessId, LauncherName};

    use super::*;
    use crate::config::NamedLauncher;

    #[test]
    fn a_world_shows_its_captured_environment_by_name_alone() {
        let world = World {
            hook: "/opt/bazhen/bazhen-hook".to_owned(),
            user_env: Env::from([("API_KEY".into(), "s3cret".into())]),
            home: "/home/u".to_owned(),
            socket: "/run/b.sock".to_owned(),
            agent_cli: None,
        };
        for shown in [format!("{world:?}"), format!("{world:#?}")] {
            assert!(!shown.contains("s3cret"), "{shown}");
            assert!(shown.contains(r#""API_KEY""#), "{shown}");
            assert!(shown.contains("/run/b.sock"), "{shown}");
        }
    }

    fn world() -> World {
        World {
            hook: "/opt/bazhen/bazhen-hook".to_owned(),
            user_env: Env::new(),
            home: "/home/u".to_owned(),
            socket: "/run/b.sock".to_owned(),
            agent_cli: None,
        }
    }

    #[test]
    fn serves_a_server_of_its_own_for_each_launcher_of_codex() {
        let named = |name: &str, tool| {
            let launcher = NamedLauncher {
                tool,
                command: vec!["/w/wrap".to_owned(), name.to_owned()],
                models: Vec::new(),
                model: None,
                effort: None,
                remote: false,
                connect: None,
            };
            (LauncherName::parse(name).unwrap(), Ok(launcher))
        };
        let unread = (LauncherName::parse("odd").unwrap(), Err("no".to_owned()));
        let launchers = NamedLaunchers {
            named: BTreeMap::from([
                named("one", HarnessId::Codex),
                named("two", HarnessId::Codex),
                named("wrapped", HarnessId::ClaudeCode),
                unread,
            ]),
            problem: None,
        };
        let served = served(world(), &launchers);
        let started = |(server, harness): (&ServerId, &dyn bazhen_harness::Harness)| {
            let endpoint = harness.session()?.endpoint();
            Some((server.to_string(), endpoint.start[..2].to_vec()))
        };
        let starts =
            |server: &str, start: [&str; 2]| (server.to_owned(), start.map(str::to_owned).to_vec());
        assert_eq!(
            served.iter().filter_map(started).collect::<Vec<_>>(),
            [
                starts("codex", ["codex", "app-server"]),
                starts("codex through one", ["/w/wrap", "one"]),
                starts("codex through two", ["/w/wrap", "two"]),
            ]
        );
    }

    #[test]
    fn serves_every_harness_there_is() {
        let served = served(world(), &NamedLaunchers::default());
        let ids = bazhen_protocol::agents::HarnessId::ALL.map(|id| served.get(id).is_some());
        assert_eq!(ids, [true, true, true]);
    }

    #[test]
    fn quotes_the_hook_client_as_one_shell_word_whatever_it_holds() {
        assert_eq!(
            [
                hook_command("/opt/bazhen/bazhen-hook"),
                hook_command("/home/o'neil/my hook"),
            ],
            [
                "exec '/opt/bazhen/bazhen-hook'",
                "exec '/home/o'\\''neil/my hook'",
            ]
        );
    }

    #[test]
    fn makes_each_session_id_a_new_version_4_uuid() {
        let [first, second] = [new_session_id(), new_session_id()];
        let shape = |id: &str| {
            let parts: Vec<usize> = id.split('-').map(str::len).collect();
            let version = id.chars().nth(14);
            let variant = id.chars().nth(19);
            (
                parts,
                version,
                variant.is_some_and(|c| "89ab".contains(c)),
                id.chars().all(|c| c == '-' || c.is_ascii_hexdigit()),
            )
        };
        let expected = (vec![8, 4, 4, 4, 12], Some('4'), true, true);
        assert_eq!(
            [shape(&first), shape(&second)],
            [expected.clone(), expected]
        );
        assert_ne!(first, second);
    }

    #[test]
    fn resumes_a_session_once_its_transcript_on_disk_holds_a_message_or_a_commands_output() {
        let dir = crate::testing::TempDir::new("served-transcript");
        let served = served(
            World {
                hook: "/hook".to_owned(),
                user_env: Env::default(),
                home: dir.path().display().to_string(),
                socket: "/socket".to_owned(),
                agent_cli: None,
            },
            &NamedLaunchers::default(),
        );
        let harness = served
            .get(bazhen_protocol::agents::HarnessId::ClaudeCode)
            .unwrap();
        let metadata = concat!(
            r#"{"type":"mode","mode":"normal"}"#,
            "\n",
            r#"{"type":"file-history-snapshot","messageId":"m","snapshot":{}}"#,
            "\n",
        );
        let command = r#"{"type":"system","subtype":"local_command","content":"/model"}"#;
        let user = r#"{"type":"user","message":{"role":"user","content":"hello"}}"#;
        let resumes = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            harness.can_resume(&bazhen_harness::Evidence {
                transcript: path.to_str(),
            })
        };
        assert_eq!(
            [
                resumes("metadata.jsonl", metadata),
                resumes("command.jsonl", &format!("{metadata}{command}\n")),
                resumes("user.jsonl", &format!("{metadata}{user}\n")),
            ],
            [false, true, true]
        );
    }
}
