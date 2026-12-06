//! Codex beside Claude Code: its throwaway home on a model provider, its managed app-server, and
//! the thread its TUI titles its terminal with.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_testkit::fake_responses::FakeResponses;

use super::daemon::Daemon;
use super::{Res, holder, wait_within};

/// What Codex's TUI shows once it is up.
pub(crate) const CODEX_BANNER: &str = "OpenAI Codex";

/// The Codex pinned beside these tests (`package.json`), which `pnpm install` puts here.
pub(super) const CODEX: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/api/node_modules/.bin/codex"
);

/// How long Codex's own stop of its app-server may take, as the TS harness allowed it.
const STOP_WITHIN: Duration = Duration::from_secs(90);

/// A dead port, for a model endpoint a test never means to reach.
const NOWHERE: &str = "http://127.0.0.1:9";

/// Where Codex reads the fake provider's dummy key from; never a `BAZHEN_` name, which the daemon
/// strips from its agents.
const KEY_VAR: &str = "FAKE_RESPONSES_KEY";

/// Writes a Codex home under `dir`, with `trusted` trusted and a model provider where nothing
/// listens, and gives the environment that points Codex at it. Credentials are file-backed, so
/// nothing reaches the keychain. Update checks are off, and with auto-update off the managed
/// app-server runs no update loop, so nothing fetches a release. Plugins are off, so nothing syncs
/// the curated plugins repo.
pub(super) fn codex_home(dir: &Path, trusted: &str) -> Res<Vec<(&'static str, String)>> {
    fs::create_dir_all(dir.join("app-server-daemon"))?;
    write_config(dir, trusted, NOWHERE)?;
    // The managed app-server updates itself unless this says not to.
    fs::write(
        dir.join("app-server-daemon/settings.json"),
        serde_json::json!({ "updater": { "autoUpdateEnabled": false } }).to_string(),
    )?;
    Ok(vec![
        ("CODEX_HOME", dir.display().to_string()),
        (KEY_VAR, "dummy".to_owned()),
    ])
}

/// Writes the Codex home's `config.toml`, on the model provider at `provider`.
fn write_config(dir: &Path, trusted: &str, provider: &str) -> Res<()> {
    let config = format!(
        r#"model = "fake-model"
model_provider = "fake"
approval_policy = "on-request"
sandbox_mode = "read-only"
check_for_update_on_startup = false
cli_auth_credentials_store = "file"
mcp_oauth_credentials_store = "file"

[model_providers.fake]
name = "fake"
base_url = "{provider}/v1"
wire_api = "responses"
env_key = "{KEY_VAR}"
requires_openai_auth = false

[projects."{trusted}"]
trust_level = "trusted"

# Codex refuses request_user_input outside Plan mode unless this is on; the tests ask their
# questions in the default mode.
[features]
default_mode_request_user_input = true
# With plugins on, Codex's startup syncs its curated plugins repo from GitHub in a `git` of its
# own that can outlive the test.
plugins = false
"#
    );
    Ok(fs::write(dir.join("config.toml"), config)?)
}

impl Daemon {
    /// As `configured`, with the Codex home's model provider on `model`, so its Codex agents take
    /// turns from it.
    pub(crate) fn codex_on(model: &FakeResponses, toml: &str) -> Res<Self> {
        let mut daemon = Self::prepared(&[])?;
        // Codex, as a user's PATH would have it, for the daemon to run. Only here: doctor runs
        // the `codex` it finds, which would slow every other daemon's doctor.
        std::os::unix::fs::symlink(CODEX, daemon.home.join("cli/codex"))?;
        write_config(&daemon.codex_dir(), &daemon.work(), model.url())?;
        daemon.write_config(toml)?;
        daemon.restart()?;
        Ok(daemon)
    }

    /// Launches Codex in the work directory, keyed by `key`, in `role` if one is given, and waits
    /// for its TUI.
    pub(crate) fn launch_codex(&self, key: &str, role: Option<&str>) -> Res<LaunchAgentResponse> {
        let mut fields = serde_json::json!({ "idempotencyKey": key, "harness": "codex" });
        if let (Some(fields), Some(role)) = (fields.as_object_mut(), role) {
            fields.insert("role".to_owned(), role.into());
        }
        let launched = self.launch_agent_with(fields)?;
        self.agent_shows(&launched, CODEX_BANNER)?;
        Ok(launched)
    }

    /// The title `terminal`'s program set last, as its holder says.
    pub(crate) fn title(&self, terminal: &str) -> Res<String> {
        Ok(holder::hello(&self.holder_at(terminal))?.title)
    }

    /// Where the daemon's Codex home is.
    pub(super) fn codex_dir(&self) -> PathBuf {
        self.home.join("codex")
    }

    /// Stops the managed app-server a Codex agent started on this home, if one did: it outlives
    /// its clients, and only its own stop ends it. A stop that hangs is left running past
    /// `STOP_WITHIN`, never signalled, and the drop goes on. Its stderr goes to a file, which a
    /// process it leaves behind can't hold the drop up on as it could a pipe.
    pub(super) fn stop_codex(&self) -> Res<()> {
        let dir = self.codex_dir();
        if !dir.join("app-server-daemon/daemon.pid").exists() {
            return Ok(());
        }
        let said = dir.join("stop.stderr");
        let mut stop = Command::new(CODEX)
            .args(["app-server", "daemon", "stop"])
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(&said)?)
            .spawn()?;
        let mut status = None;
        wait_within("Codex's app-server stopped", STOP_WITHIN, || {
            status = stop.try_wait()?;
            Ok(status.is_some())
        })?;
        if status.is_some_and(|s| s.success()) {
            Ok(())
        } else {
            Err(format!(
                "stopping Codex's app-server: {}",
                fs::read_to_string(&said).unwrap_or_default()
            )
            .into())
        }
    }
}

/// Whether `title` names the thread `thread`. Codex cuts a long title short with an ellipsis, so
/// the title is a long enough start of it: thread ids are version 7 UUIDs, and a thread started later
/// differs well within 20 characters.
pub(crate) fn shows_thread(title: &str, thread: &str) -> bool {
    let shown = title
        .strip_suffix("...")
        .or_else(|| title.strip_suffix('…'))
        .unwrap_or(title);
    shown.len() >= 20 && thread.starts_with(shown)
}
