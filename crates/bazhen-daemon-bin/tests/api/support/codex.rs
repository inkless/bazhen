//! Codex beside Claude Code: its throwaway home on a model provider, its managed app-server, and
//! the thread its TUI titles its terminal with.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_protocol::mail::Attention;
use bazhen_protocol::stream::HISTORY_LINES;
use bazhen_testkit::fake_responses::FakeResponses;
use bazhen_testkit::slots::{self, Slot};
use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

#[cfg(target_os = "linux")]
use super::daemon::Builds;
use super::daemon::Daemon;
use super::http::unanswered;
use super::{Res, SETTLE, UP, holder, terminal, wait_within};

/// What Codex's TUI shows once it is up.
pub(crate) const CODEX_BANNER: &str = "OpenAI Codex";

/// What Codex's footer shows once its session is set up, on the model the tests configure. Until
/// then the footer offers `? for shortcuts`, and a `?` typed into the empty-looking prompt opens
/// them rather than going in, though Codex may already be holding the keys typed before it.
pub(crate) const CODEX_READY: &str = "fake-model default";

/// The Codex pinned beside these tests (`package.json`), which `pnpm install` puts here.
pub(crate) const CODEX: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/api/node_modules/.bin/codex"
);

/// The Codex package that `CODEX` belongs to; its platform's own package is installed beside it.
const CODEX_PACKAGE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/api/node_modules/@openai/codex"
);

/// How long a run of the Codex CLI, such as its own stop of its app-server, may take.
const CLI_WITHIN: Duration = Duration::from_secs(90);

/// How many Codex app-servers the tests start at once, across every test of a run. Each test's home
/// has a server of its own, and a start slows with how many run at once, not with the CPUs. Measured
/// when every start copied Codex's package into its home, 16 at once took up to 24 s each, 2 at once
/// at most 3.5 s. Most tests' homes now skip that copy.
const STARTS_AT_ONCE: usize = 4;

/// How long a start waits for a slot: past a few rounds of starts each taking a launch's whole wait.
const SLOT_WITHIN: Duration = Duration::from_secs(300);

/// A dead port, for a model endpoint a test never means to reach.
const NOWHERE: &str = "http://127.0.0.1:9";

/// Where Codex reads the fake provider's dummy key from; never a `BAZHEN_` name, which the daemon
/// strips from its agents.
const KEY_VAR: &str = "FAKE_RESPONSES_KEY";

/// A slot to start a Codex app-server in, held until it is dropped. The slots are files under the
/// build's directory for integration tests, which every test process of a run shares.
pub(super) fn start_slot() -> Res<Slot> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("codex-app-server-starts");
    Ok(slots::take(&dir, STARTS_AT_ONCE, SLOT_WITHIN)?)
}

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

/// The package a Codex app-server runs from, as `pnpm install` unpacked it for this platform.
fn server_package() -> Res<PathBuf> {
    let codex = fs::canonicalize(CODEX_PACKAGE).map_err(|e| format!("{CODEX_PACKAGE}: {e}"))?;
    let beside = codex.parent().ok_or("Codex's package has no parent")?;
    let mut found = Vec::new();
    for platform in fs::read_dir(beside)? {
        let vendor = platform?.path().join("vendor");
        if !vendor.is_dir() {
            continue;
        }
        for target in fs::read_dir(vendor)? {
            let package = target?.path();
            if package.join("codex-package.json").is_file() {
                found.push(fs::canonicalize(package)?);
            }
        }
    }
    match found.as_slice() {
        [package] => Ok(package.clone()),
        _ => Err(format!(
            "expected one <platform>/vendor/<target>/codex-package.json under {}, found {found:?}",
            beside.display()
        )
        .into()),
    }
}

/// Selects the installed Codex package as the one the app-server of the Codex home `dir` runs
/// from. With none selected, a home's first start copies the whole package into it, over 400 MB:
/// several at once on a slow disk outlast the daemon's wait for the start.
fn select_server_package(dir: &Path) -> Res<()> {
    let packages = dir.join("packages/app-server-daemon");
    fs::create_dir_all(&packages)?;
    Ok(std::os::unix::fs::symlink(
        server_package()?,
        packages.join("current"),
    )?)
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
# Codex takes keys that come within 8 ms of each other for a paste, and an Enter up to 120 ms
# after them for a newline in it. The tests type a prompt in one write, then its Enter.
disable_paste_burst = true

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
        Self::codex_on_with(model, &[], toml)
    }

    /// As `codex_on`, with `env` over the daemon's environment, which the app-server it starts
    /// has too.
    pub(crate) fn codex_on_with(
        model: &FakeResponses,
        env: &[(&str, &str)],
        toml: &str,
    ) -> Res<Self> {
        let daemon = Self::prepared(env)?;
        select_server_package(&daemon.codex_dir())?;
        daemon.started_on(model, toml)
    }

    /// As `codex_on_with`, on the release builds.
    #[cfg(target_os = "linux")]
    pub(crate) fn released_codex_on_with(model: &FakeResponses, env: &[(&str, &str)]) -> Res<Self> {
        let daemon = Self::prepared_from(&Builds::released()?, env)?;
        select_server_package(&daemon.codex_dir())?;
        daemon.started_on(model, "")
    }

    /// As `installed`, not yet started, with Codex on its PATH and on `model`.
    #[cfg(target_os = "linux")]
    pub(crate) fn installed_codex_on(model: &FakeResponses) -> Res<Self> {
        let daemon = Self::installed(Some(r#"{"by":"archive"}"#))?;
        select_server_package(&daemon.codex_dir())?;
        std::os::unix::fs::symlink(CODEX, daemon.home.join("cli/codex"))?;
        write_config(&daemon.codex_dir(), &daemon.work(), model.url())?;
        Ok(daemon)
    }

    /// As `codex_on`, on a Codex home as a new user's is: its first launch has Codex install its
    /// app-server's package there.
    pub(crate) fn codex_on_new_home(model: &FakeResponses, toml: &str) -> Res<Self> {
        Self::prepared(&[])?.started_on(model, toml)
    }

    /// As `codex_on_new_home`, on a PATH whose `codex` is the program alone, copied out of its package,
    /// which its server can't be installed from.
    #[cfg(target_os = "linux")]
    pub(crate) fn codex_alone_on_new_home(model: &FakeResponses) -> Res<Self> {
        let daemon = Self::prepared(&[])?;
        let alone = daemon.home.join("codex-alone");
        fs::copy(server_package()?.join("bin/codex"), &alone)?;
        daemon.started_with(&alone, model, "")
    }

    /// Whether the package this home's app-server runs from is one Codex installed in the home:
    /// `current` names one of its `releases`, which an install cut short leaves without a `current`.
    #[cfg(target_os = "linux")]
    pub(crate) fn codex_installed_its_server(&self) -> bool {
        let packages = self.codex_dir().join("packages/app-server-daemon");
        let real = |name| fs::canonicalize(packages.join(name));
        matches!(
            (real("current"), real("releases")),
            (Ok(current), Ok(releases)) if current.is_dir() && current.parent() == Some(&releases)
        )
    }

    /// This daemon, not yet started, started with Codex on its PATH and on `model`.
    fn started_on(self, model: &FakeResponses, toml: &str) -> Res<Self> {
        self.started_with(Path::new(CODEX), model, toml)
    }

    /// The same, `program` the `codex` on its PATH.
    fn started_with(mut self, program: &Path, model: &FakeResponses, toml: &str) -> Res<Self> {
        // Codex, as a user's PATH would have it, for the daemon to run. Only here: doctor runs
        // the `codex` it finds, which would slow every other daemon's doctor.
        std::os::unix::fs::symlink(program, self.home.join("cli/codex"))?;
        // The CLI beside the daemon, as an install has it, for each thread's `bazhen mcp` to run.
        // Only here: every other daemon's doctor would then report it.
        self.link_cli_beside()?;
        write_config(&self.codex_dir(), &self.work(), model.url())?;
        self.write_config(toml)?;
        self.restart()?;
        Ok(self)
    }

    /// Launches Codex in the work directory, keyed by `key`, in `preset` if one is given, and waits
    /// for its TUI to be ready for a prompt.
    pub(crate) fn launch_codex(&self, key: &str, preset: Option<&str>) -> Res<LaunchAgentResponse> {
        let mut fields = serde_json::json!({ "idempotencyKey": key, "harness": "codex" });
        if let (Some(fields), Some(preset)) = (fields.as_object_mut(), preset) {
            fields.insert("preset".to_owned(), preset.into());
        }
        let launched = self.launch_agent_with(fields)?;
        self.agent_shows(&launched, CODEX_READY)?;
        Ok(launched)
    }

    /// Launches Codex in the work directory, keyed by `key`, in the permission mode `mode`, and
    /// waits for its TUI to be ready for a prompt.
    pub(crate) fn launch_codex_in(&self, key: &str, mode: &str) -> Res<LaunchAgentResponse> {
        let launched = self.launch_agent_with(serde_json::json!({
            "idempotencyKey": key,
            "harness": "codex",
            "permissionMode": mode,
        }))?;
        self.agent_shows(&launched, CODEX_READY)?;
        Ok(launched)
    }

    /// Starts Codex's managed app-server on this home with Codex's own command, in a start slot,
    /// with `extra` over its environment.
    pub(crate) fn start_codex_server(&self, extra: &[(&str, &str)]) -> Res<()> {
        let slot = start_slot()?;
        let started = self.codex(extra, &["app-server", "daemon", "start"]);
        drop(slot);
        started
    }

    /// The title `terminal`'s program set last, as its holder says.
    pub(crate) fn title(&self, terminal: &str) -> Res<String> {
        Ok(holder::hello(&self.holder_at(terminal))?.title)
    }

    /// Waits until the TUI on `terminal` is titled with a thread other than `before` and its
    /// composer takes a prompt: its title, read from the holder, so with or without a daemon.
    ///
    /// The title isn't enough after a `/new`: the TUI titles the new thread while a stand-in
    /// composer still has the keys, which echoes what is typed but drops its Enter, so a prompt
    /// typed then is never sent and the thread never saved. The status line, under the cursor's
    /// row, is the real composer's and is drawn only once it has the keys.
    pub(crate) fn on_another_thread(&self, terminal: &str, before: &str) -> Res<String> {
        let mut title = String::new();
        let mut screen = Vec::new();
        wait_within("the TUI on another thread, taking a prompt", UP, || {
            title = self.title(terminal)?;
            let shown = self.holder_shows(terminal)?;
            screen = shown.screen().to_vec();
            let status_line = screen
                .iter()
                .skip(usize::from(shown.cursor.1) + 1)
                .any(|row| row.contains(CODEX_READY));
            Ok(names_a_thread(&title) && !shows_thread(&title, before) && status_line)
        })
        .map_err(|e| format!("{e}, titled {title:?} and showing:\n{}", screen.join("\n")))?;
        Ok(title)
    }

    /// Waits until the agent's TUI has ended the turn it was prompted `asked` in. It hears a turn end
    /// on its own connection to the app-server, not through the daemon, so it can still be in the
    /// turn once the daemon has the agent idle, or the model has given its last reply.
    pub(crate) fn tui_ends_turn(&self, launched: &LaunchAgentResponse, asked: &str) -> Res<()> {
        let terminal = terminal(launched)?;
        let mut screen = String::new();
        wait_within(&format!("the TUI's turn over after {asked}"), UP, || {
            screen = self.screen_after(&terminal, HISTORY_LINES)?;
            Ok(turn_over_on_screen(&screen, asked))
        })
        .map_err(|e| format!("{e}, showing:\n{screen}").into())
    }

    /// Where the daemon's Codex home is.
    pub(crate) fn codex_dir(&self) -> PathBuf {
        self.home.join("codex")
    }

    /// A second Codex home beside the daemon's, on `model`, for a launcher's command to run Codex
    /// in. Its name is short, as its server's socket is in it.
    pub(crate) fn wrapped_codex_home(&self, model: &FakeResponses) -> Res<PathBuf> {
        let dir = self.wrapped_codex_dir();
        codex_home(&dir, &self.work())?;
        select_server_package(&dir)?;
        write_config(&dir, &self.work(), model.url())?;
        Ok(dir)
    }

    fn wrapped_codex_dir(&self) -> PathBuf {
        self.home.join("wcodex")
    }

    /// Stops the managed app-servers Codex agents started on this daemon's Codex homes, if any
    /// did: one outlives its clients, and only its own stop ends it.
    pub(super) fn stop_codex(&self) -> Res<()> {
        let stopped = self.stop_codex_in(&self.codex_dir());
        self.stop_codex_in(&self.wrapped_codex_dir())?;
        stopped
    }

    /// The same, for the Codex home `dir` alone.
    pub(crate) fn stop_codex_in(&self, dir: &Path) -> Res<()> {
        if dir.join("app-server-daemon/daemon.pid").exists() {
            let home = dir.display().to_string();
            self.codex(&[("CODEX_HOME", &home)], &["app-server", "daemon", "stop"])
        } else {
            Ok(())
        }
    }

    /// The Codex CLI with `args`, its stdin the file `input`, on this daemon's Codex home as its user
    /// would run it, in the work folder, not yet run.
    pub(crate) fn codex_command(&self, args: &[String], input: &Path) -> Command {
        let mut command = Command::new("/bin/sh");
        let env = self.env.iter().filter(|(k, _)| !k.starts_with("BAZHEN_"));
        command
            .args(["-c", r#"cli=$1; shift; exec "$cli" "$@" <"$0""#])
            .arg(input)
            .arg(CODEX)
            .args(args)
            .env_clear()
            .envs(env.map(|(k, v)| (k, v)))
            .current_dir(self.work());
        command
    }

    /// Runs the Codex CLI on this daemon's Codex home as its user would, with `extra` over its
    /// environment: without Bazhen's own variables, as the daemon runs it, since an app-server it
    /// starts hands its environment to every command it runs. One that takes past `CLI_WITHIN` is
    /// left running, never signalled. Its stderr goes to a file, which a server it starts can't
    /// hold the wait up on as it could a pipe.
    pub(crate) fn codex(&self, extra: &[(&str, &str)], args: &[&str]) -> Res<()> {
        let said = self.codex_dir().join("cli.stderr");
        let mut cli = Command::new(CODEX)
            .args(args)
            .env_clear()
            .envs(
                self.env
                    .iter()
                    .filter(|(k, _)| !k.starts_with("BAZHEN_"))
                    .map(|(k, v)| (k, v)),
            )
            .envs(extra.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(&said)?)
            .spawn()?;
        let what = format!("codex {}", args.join(" "));
        let mut status = None;
        wait_within(&what, CLI_WITHIN, || {
            status = cli.try_wait()?;
            Ok(status.is_some())
        })?;
        if status.is_some_and(|s| s.success()) {
            Ok(())
        } else {
            Err(format!("{what}: {}", fs::read_to_string(&said).unwrap_or_default()).into())
        }
    }

    /// Rewrites the Codex home's `config.toml` through `edit`, as its user would edit it: what it
    /// held.
    pub(crate) fn edit_codex_config(&self, edit: impl FnOnce(&str) -> String) -> Res<String> {
        let file = self.codex_dir().join("config.toml");
        let before = fs::read_to_string(&file)?;
        fs::write(&file, edit(&before))?;
        Ok(before)
    }

    /// Gives the work directory a project Codex config holding `config`, as its user would write
    /// one, or takes it away again with none.
    pub(crate) fn project_codex_config(&self, config: Option<&str>) -> Res<()> {
        let dir = Path::new(&self.work()).join(".codex");
        match config {
            Some(config) => {
                fs::create_dir_all(&dir)?;
                Ok(fs::write(dir.join("config.toml"), config)?)
            }
            None if dir.exists() => Ok(fs::remove_dir_all(dir)?),
            None => Ok(()),
        }
    }

    /// One request to Codex's managed app-server on this home, as a client of its own: it
    /// initializes, asks `method` with `params` and hangs up: the reply, which may be a refusal.
    pub(crate) fn codex_request(&self, method: &str, params: &Value) -> Res<Value> {
        self.codex_client()?.request(method, params)
    }

    /// A client of Codex's managed app-server on this home, initialized. Codex keeps a thread it
    /// resumed loaded for as long as it is connected.
    pub(crate) fn codex_client(&self) -> Res<CodexClient> {
        let conn = UnixStream::connect(
            self.codex_dir()
                .join("app-server-control/app-server-control.sock"),
        )?;
        conn.set_read_timeout(Some(SETTLE))?;
        let (ws, _) = tungstenite::client("ws://localhost/", conn)
            .map_err(|e| format!("opening Codex's app-server: {e}"))?;
        let mut client = CodexClient { ws, asked: 0 };
        let hello = json!({
            "clientInfo": { "name": "bazhen-test", "version": "0" },
            // What `thread/settings/update` is refused without.
            "capabilities": { "experimentalApi": true },
        });
        client.request("initialize", &hello)?;
        client.ws.send(Message::text(
            json!({ "method": "initialized" }).to_string(),
        ))?;
        Ok(client)
    }

    /// The environment Codex's managed app-server on this home runs with.
    #[cfg(target_os = "linux")]
    pub(crate) fn codex_server_env(&self) -> Res<std::collections::BTreeMap<String, String>> {
        let file = self.codex_dir().join("app-server-daemon/daemon.pid");
        let said: Value = serde_json::from_str(&fs::read_to_string(file)?)?;
        holder::env(said.get("pid").and_then(Value::as_u64).ok_or("no pid")?)
    }

    /// `terminal`'s screen with its colours and attributes as escape sequences: the snapshot a
    /// view of it is opened on.
    #[cfg(target_os = "linux")]
    pub(crate) fn styled_screen(&self, terminal: &str) -> Res<String> {
        let view = self.view(terminal, bazhen_protocol::stream::AttachmentMode::Observe)?;
        let seen = view.wait_for("the view's snapshot", |s| s.snapshot().is_some());
        view.close();
        Ok(String::from_utf8_lossy(seen?.snapshot().unwrap_or_default()).into_owned())
    }

    /// Whether `terminal` is on the alternate screen, which the snapshot a view opens on enters.
    #[cfg(target_os = "linux")]
    pub(crate) fn on_alternate_screen(&self, terminal: &str) -> Res<bool> {
        Ok(self.styled_screen(terminal)?.contains("\x1b[?1049h"))
    }

    /// Whether the work directory holds `name`.
    pub(crate) fn has_file(&self, name: &str) -> bool {
        Path::new(&self.work()).join(name).exists()
    }

    /// The open item whose summary names `text`, once there is one.
    pub(crate) fn open_item_for(&self, text: &str) -> Res<Attention> {
        let mut item = None;
        wait_within(&format!("an item for {text:?}"), UP, || {
            item = self.open_naming(text)?.into_iter().next();
            Ok(item.is_some())
        })?;
        item.ok_or_else(|| format!("no item for {text:?}").into())
    }

    /// Has `launched` run `command` outside the sandbox, allowed from the inbox, then
    /// `echo <tag>=$?`: the call's output, once the model is sent it. The prompt must fit one row
    /// of the TUI.
    pub(crate) fn ran_allowed(
        &self,
        model: &FakeResponses,
        launched: &LaunchAgentResponse,
        (command, tag): (&str, &str),
    ) -> Res<String> {
        self.prompt(launched, &shell_prompt(command, tag))?;
        let item = self.open_item_for(&format!("echo {tag}="))?;
        self.answer(&item, &format!("allow-{tag}"), "allow")?;
        let mut output = None;
        wait_within(&format!("the output of {command:?}"), UP, || {
            output = tool_outputs(model)
                .into_iter()
                .find(|o| o.contains(&format!("{tag}=")));
            Ok(output.is_some())
        })?;
        output.ok_or_else(|| format!("no output of {command:?}").into())
    }

    /// Has `launched` call its shell to run `command`, then `echo <tag>=$?`: `escalated`, asking
    /// to run outside its sandbox, else in it. It allows the call from the inbox if its mode asks
    /// first. The call's output, once the model is sent it: the command's, or Codex's refusal to
    /// run it; and whether its mode asked. The prompt must fit one row of the TUI.
    pub(crate) fn ran_as(
        &self,
        model: &FakeResponses,
        launched: &LaunchAgentResponse,
        (command, tag): (&str, &str),
        escalated: bool,
    ) -> Res<(String, bool)> {
        let before: BTreeSet<String> = tool_outputs(model).into_iter().collect();
        let prompt = if escalated {
            shell_prompt(command, tag)
        } else {
            format!("[[fake:sandboxed:{command}; echo {tag}=$?]]")
        };
        self.prompt(launched, &prompt)?;
        let mut output = None;
        let mut asked = false;
        wait_within(&format!("the output of {command:?}"), UP, || {
            output = tool_outputs(model).into_iter().find(|o| {
                !before.contains(o) && (o.contains(&format!("{tag}=")) || o.contains("reject"))
            });
            if output.is_none()
                && !asked
                && let Some(item) = self
                    .open_naming(&format!("echo {tag}="))?
                    .into_iter()
                    .next()
            {
                self.answer(&item, &format!("allow-{tag}"), "allow")?;
                asked = true;
            }
            Ok(output.is_some())
        })?;
        Ok((
            output.ok_or_else(|| format!("no output of {command:?}"))?,
            asked,
        ))
    }
}

impl Daemon {
    /// Has `launched` call the tool `tool` of Bazhen's MCP server, with no arguments. The call's
    /// output, once the model is sent it, and whether anything asked the human first: an approval
    /// in the inbox naming the tool, which is left unanswered. A turn whose tools leave `tool`
    /// out, or a call with no output in time, answers at once with text saying so, for the test's
    /// own assertion to show.
    pub(crate) fn called(
        &self,
        model: &FakeResponses,
        launched: &LaunchAgentResponse,
        tool: &str,
    ) -> Res<(String, bool)> {
        let marker = format!("[[fake:mcp:{tool}]]");
        self.calling(model, tool, &marker, || self.prompt(launched, &marker))
    }

    /// As `called`, with `arguments`, in a turn a message from the human starts: a prompt that
    /// holds them wouldn't fit on the row `prompt` reads it back from.
    pub(crate) fn called_with(
        &self,
        model: &FakeResponses,
        launched: &LaunchAgentResponse,
        tool: &str,
        arguments: &Value,
    ) -> Res<(String, bool)> {
        let marker = format!("[[fake:mcp:{tool} ");
        self.calling(model, tool, &marker, || {
            let key = format!("{tool}-{}", model.requests().len());
            self.mail(
                launched.agent_id.as_str(),
                &key,
                &format!("{marker}{arguments}]]"),
            )
            .map(drop)
        })
    }

    /// What came of the call of `tool` that `ask` has the model make in a turn carrying `marker`,
    /// as `called` says it.
    fn calling(
        &self,
        model: &FakeResponses,
        tool: &str,
        marker: &str,
        ask: impl FnOnce() -> Res<()>,
    ) -> Res<(String, bool)> {
        let before: BTreeSet<String> = tool_outputs(model).into_iter().collect();
        let sent = model.requests().len();
        ask()?;
        let mut output = None;
        let mut asked = false;
        let waited = wait_within(&format!("the output of {tool}"), UP, || {
            output = tool_outputs(model)
                .into_iter()
                .find(|o| !before.contains(o));
            if output.is_none()
                && let Some(offered) = turn_tools(model, sent, marker)
                && !offered.iter().any(|name| name.ends_with(tool))
            {
                output = Some(format!(
                    "no tool {tool} in the turn; it offered {}",
                    offered.join(" ")
                ));
            }
            asked = asked || !self.open_naming(tool)?.is_empty();
            Ok(output.is_some() || asked)
        });
        let output = match (output, waited) {
            (Some(output), _) => output,
            (None, Ok(())) => String::new(),
            (None, Err(why)) => format!("{why}; the model was last offered {}", offered(model)),
        };
        Ok((output, asked))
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

/// Whether `title` names a thread, as the TUI sets it: an id's first characters, perhaps cut
/// with an ellipsis.
fn names_a_thread(title: &str) -> bool {
    let id = title
        .strip_suffix("...")
        .or_else(|| title.strip_suffix('…'))
        .unwrap_or(title);
    let (head, rest) = id.split_at_checked(8).unwrap_or_default();
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    head.len() == 8
        && head.bytes().all(hex)
        && rest.starts_with('-')
        && (21..=28).contains(&rest.len())
        && rest.bytes().all(|b| b == b'-' || hex(b))
}

/// The prompt `ran_allowed` types for `command` and `tag`.
pub(crate) fn shell_prompt(command: &str, tag: &str) -> String {
    format!("[[fake:shell:{command}; echo {tag}=$?]]")
}

/// Whether the TUI on `screen` has ended the turn it was prompted `asked` in: a `Worked for` line,
/// which it draws only once it has ended a turn, below the line showing `asked` as sent. Anything
/// else the TUI draws during the turn proves nothing: its approval dialog, for one, hides every
/// line of the turn but the prompt. Only the sent prompt's own line counts, since the status line
/// under the composer can name the thread after its first prompt.
fn turn_over_on_screen(screen: &str, asked: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    let asked_at = lines
        .iter()
        .rposition(|line| line.trim().strip_prefix("› ") == Some(asked));
    let ended_at = lines.iter().rposition(|line| line.contains("Worked for"));
    asked_at.is_some() && ended_at > asked_at
}

/// A client of Codex's managed app-server, which hangs up once it is dropped.
pub(crate) struct CodexClient {
    ws: WebSocket<UnixStream>,
    /// How many requests it has made: the next one's id.
    asked: u64,
}

impl CodexClient {
    /// Asks for `method` with `params`: the reply, which may be a refusal, past the notifications
    /// the server sends meanwhile.
    pub(crate) fn request(&mut self, method: &str, params: &Value) -> Res<Value> {
        let id = self.asked;
        self.asked += 1;
        let request = json!({ "id": id, "method": method, "params": params });
        self.ws.send(Message::text(request.to_string()))?;
        let started = Instant::now();
        loop {
            // A server that only ever notifies would keep each read in time.
            if started.elapsed() > SETTLE {
                return Err(format!("{method}: no answer within {SETTLE:?}").into());
            }
            let message = self.ws.read().map_err(|e| match e {
                tungstenite::Error::Io(e) => format!("{method}: {}", unanswered(e, SETTLE)),
                e => format!("{method}: {e}"),
            })?;
            if let Message::Text(text) = message {
                let reply: Value = serde_json::from_str(text.as_str())?;
                if reply.get("id") == Some(&json!(id)) {
                    return Ok(reply);
                }
            }
        }
    }
}

impl Drop for CodexClient {
    fn drop(&mut self) {
        let _ = self.ws.close(None);
    }
}

/// Every tool call's output the model was sent, as JSON text.
pub(crate) fn tool_outputs(model: &FakeResponses) -> Vec<String> {
    input_items(model)
        .into_iter()
        .filter(|i| i.get("type").and_then(Value::as_str) == Some("function_call_output"))
        .map(|i| i.to_string())
        .collect()
}

/// The names of the tools the model's latest request offered, each inside its namespace.
fn offered(model: &FakeResponses) -> String {
    let latest = model
        .requests()
        .iter()
        .rev()
        .find_map(|r| serde_json::from_str::<Value>(r).ok()?.get("tools").cloned());
    latest.map_or_else(String::new, |tools| tool_names(&tools).join(" "))
}

/// The tools of the first turn the model was sent, from request `from` on, that carries `marker`;
/// none before one has. Codex's side requests carrying the prompt offer no tools, so they aren't
/// turns.
fn turn_tools(model: &FakeResponses, from: usize, marker: &str) -> Option<Vec<String>> {
    model
        .requests()
        .get(from..)?
        .iter()
        .filter(|r| r.contains(marker))
        .filter_map(|r| serde_json::from_str::<Value>(r).ok()?.get("tools").cloned())
        .map(|tools| tool_names(&tools))
        .find(|names| !names.is_empty())
}

/// Each tool's name in a request's `tools`, a namespace's after the namespace and a slash.
fn tool_names(tools: &Value) -> Vec<String> {
    fn names(tools: &Value, namespace: &str, seen: &mut Vec<String>) {
        for tool in tools.as_array().into_iter().flatten() {
            let name = tool.get("name").and_then(Value::as_str).unwrap_or("?");
            match tool.get("tools") {
                Some(inner) => names(inner, &format!("{name}/"), seen),
                None => seen.push(format!("{namespace}{name}")),
            }
        }
    }
    let mut seen = Vec::new();
    names(tools, "", &mut seen);
    seen
}

/// The requests the model got on `thread`, in the order they came. Codex asks for a title along with a
/// thread's first prompt, in a request that carries the prompt too, on a thread of its own and at no
/// effort: either of the two may come first.
pub(crate) fn requests_on(model: &FakeResponses, thread: &str) -> Vec<String> {
    let mut requests = model.requests();
    requests.retain(|request| {
        serde_json::from_str::<Value>(request)
            .is_ok_and(|request| request_thread(&request) == thread)
    });
    requests
}

/// The thread a request is on, which Codex keys its prompt cache by; empty where it names none.
fn request_thread(request: &Value) -> &str {
    let key = request.get("prompt_cache_key").and_then(Value::as_str);
    key.unwrap_or_default()
}

/// Every request the model got, a line each in the order they came, for a failure: the thread it is
/// on, the effort it asks for, how many tools it offers and the end of what it says last.
pub(crate) fn requests_told(model: &FakeResponses) -> String {
    let told = model.requests().into_iter().map(|request| {
        let request: Value = serde_json::from_str(&request).unwrap_or_default();
        let effort = request.pointer("/reasoning/effort").and_then(Value::as_str);
        let tools = request.get("tools").and_then(Value::as_array);
        let said = request.get("input").and_then(Value::as_array);
        let last = said.and_then(|items| items.last()).map(Value::to_string);
        let last: Vec<char> = last.unwrap_or_default().chars().collect();
        let end: String = last.iter().skip(last.len().saturating_sub(120)).collect();
        format!(
            "on {}, effort {effort:?}, {} tools: {end}",
            request_thread(&request),
            tools.map_or(0, Vec::len),
        )
    });
    told.collect::<Vec<_>>().join("\n")
}

/// Every input item of every request the model was sent.
pub(crate) fn input_items(model: &FakeResponses) -> Vec<Value> {
    model
        .requests()
        .iter()
        .filter_map(|r| serde_json::from_str::<Value>(r).ok())
        .filter_map(|r| r.get("input").and_then(Value::as_array).cloned())
        .flatten()
        .collect()
}
