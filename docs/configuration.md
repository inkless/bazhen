# Configuration

Bazhen runs without a config file. To change something, write `~/.config/bazhen/config.toml`
(`$BAZHEN_HOME/config/config.toml` if you set that) with only the lines you need:

```toml
[memory]
shorten_at = "400k"
```

Then have the running Bazhen take it:

```sh
bazhen config check  # names each mistake in the file, with its line; changes nothing
bazhen config apply  # takes the file, and says what counts now and what after a restart
```

**Reload** in Settings, or **Reload config.toml** in Go to, does the same as `apply`. With a mistake anywhere in the
file, neither changes anything, and a restart stops with a message that names it. So check the file
before you restart. (Only a mistake under `[plugins]`, `[launchers]` or `[keys]` doesn't stop a start: Settings,
the log or the shortcut list shows it, and for a launcher **Start with**, where you start an agent. Nor does a
`[programs]` from before plugins, which does nothing now, but Reload refuses the file until you delete it.)
`bazhen doctor` says what Bazhen runs with.

`[daemon]`, `[notebook]`, `[agents]`, `[web]`, `[shells]` and `[terminals]` count after a restart. So does a
change to a Codex launcher's `command` or `tool`; its `model`, `effort` and `models` count at once.

## The port

Bazhen's page is at `http://127.0.0.1:6226`, or on the port that `daemon.port` or `BAZHEN_PORT` names. If
something else uses that port, Bazhen doesn't start, and says so.

A first start with no port named is the exception: if 6226 is in use, Bazhen takes a free port from 6229 to
6240 and keeps it, also once 6226 is free again, as your browsers are paired at that address.
`bazhen start` and `bazhen status` say the address. The port is in `~/.local/state/bazhen/port`
(`$BAZHEN_HOME/state/port`). If something else uses it later, Bazhen doesn't start, and names the port and
the file: stop the other program, or name another port and pair your browsers there.

## Start with the computer

On Linux, `bazhen service install` has Bazhen start with the computer: see [the service](service.md).
`bazhen service status` says how it stands, and `bazhen service remove` takes it away again.

## Every setting

The values here are the defaults, unless the comment says "example".

`memory.remind_at` has no single default: unless set, it comes at 80% of the size the memory is
shortened at (a share of what `shorten_at` says), and earlier under 300k so that 60,000 tokens
remain, but never before half full. To set it:

```toml
[memory]
remind_at = "70%" # example: a share of what shorten_at says, or tokens as "260k"
```

```toml
[daemon]
port = 6226 # or BAZHEN_PORT; without either, see "The port"

[notebook]
path = "/abs/path" # example, or BAZHEN_NOTEBOOK; see data.md

[agents]
shell = "direct" # or "login"; see "The environment agents get"
start_deadline_seconds = 60 # after this long, Needs you says that an agent is still starting

[agents.env]
deny = ["MY_SESSION_*"] # example: never give agents these: names, or prefixes ending in *
passthrough = ["ITERM_PROFILE"] # example: give agents these, though Bazhen would leave them out

[web] # a domain of your own; an SSH port forward is safer, and needs none: see other-devices.md
external_origins = [
  "https://bazhen.example.com",
] # example, or BAZHEN_EXTERNAL_ORIGINS, comma-separated

[notifications]
desktop = true # on Linux, show what needs you on the desktop while no Bazhen page is in sight

[shells]
retype_last_command = false # keep each shell's last line to type back; see shell-integration.md

[memory] # see presets.md
shorten_at = "400k" # example: when an agent's memory is shortened; the harness's own unless set

[[keep]] # example: keep old versions of a file in the notebook; see notebook.md
files = "**/handoff.md"
to = "handoffs/{date}.md"
when = "changed" # or "daily"

[attach]
detach_keys = "ctrl-],ctrl-]" # what leaves `bazhen terminals attach`, as ctrl-p,ctrl-q

[permissions]
deny_after_minutes = 30 # example, 1 to 1260: without it, an agent waits for your answer as long as it takes

[approver] # see approver.md
harness = "claude-code" # or "codex"
model = "sonnet" # or "gpt-6-luna" for codex
launcher = "gateway" # example: one of your [launchers], for that harness

[plugins.status] # example: only for a plugin kept elsewhere, or one that makes pages; see plugins.md
folder = "~/work/status" # absolute, or under your home as ~/; left out, it is in plugins/ beside this file
pages = ["website/status.html"] # the files it makes, each a project and a path in it

[harnesses.claude-code] # example: see "The model new agents start on"
model = "claude-opus-5-6[1m]" # what new sessions start on; left out, the harness picks
effort = "high" # how hard that model thinks, in the harness's own word
models = ["opus"] # models the app offers for it, beside the harness's own

[harnesses.codex] # example, with the same settings
effort = "high"

[harnesses.opencode] # example, with the same settings
model = "provider/model" # named with its provider

[launchers.gateway] # example: see "Launchers"
tool = "claude-code" # or "codex"
command = ["my-wrapper", "claude"] # the program and its first arguments
models = ["opus"] # models the app offers for it
model = "a-whole-model-id" # what new sessions through it start on; left out, the harness picks
effort = "high" # how hard that model thinks, in the harness's own word

[terminals]
max_open = 100 # agents' and shells' terminals open at once
history_lines = 10000 # lines each new terminal keeps, up to 100000; see terminals.md
memory_max = "50%" # each terminal's memory, where it can be contained; see holder.md
total_memory_max = "80%" # every terminal's together: at least 64M, 1-100%, or "infinity"
swap_max = "0" # each terminal's swap: bytes, "0" for none, or "infinity"

[worktrees]
branch = "{task}" # what a task's branch is called, as "me/{task}-{slug}"; see tasks.md
```

`[keys]` has a page of its own: [Keys](keys.md).

One setting is an environment variable only: `BAZHEN_CLAUDE_PERMISSION_MODE` starts every Claude Code
agent in that permission mode, unless its launch names one.

## The model new agents start on

An agent whose start names no model runs on whatever its harness's own settings say, which a company may
manage and a `/model` in another window may change. With `[harnesses.claude-code]` above, Bazhen names one
for every new session of that harness, whoever starts it: you, a task or another agent. The command's
answer names both:

```
launched agent_… on claude-opus-5-6[1m] at high effort
```

- `--model` and `--effort` come before it. With `--model` for another model, `effort` is left out too, as
  it was chosen for this one.
- An agent keeps the model and effort it was started on for every later start, whatever the file says by
  then.
- A launch that goes on with a session (`--session`) takes neither: the session has its own.
- A start through a launcher takes only what that launcher names, never these.
- opencode names a model with its provider, as `provider/model`, and takes an `effort` only with a `model`.
- Write the model's whole id, with its window where it has one to choose, as `[1m]` above. An alias such
  as `opus` stands for another model once a newer one is out.

**An effort the model doesn't take** stops the start, and the answer says that it is from `config.toml`. To
know, Bazhen asks the harness for its models before each such start. If the harness doesn't answer in time,
the agent starts all the same, and the answer says that the effort wasn't checked.

[The approver](approver.md) has a model of its own.

## Launchers

A launcher starts a harness through a command of yours, such as a wrapper that signs in first. With
`[launchers.gateway]` above:

```sh
bazhen agents launch gateway
bazhen tasks create --launch gateway --title "Fix the login test" --brief "It fails one time in five."
```

**The command must** pass on the arguments Bazhen adds after its own, and end by replacing itself with
Claude Code (`exec` in a shell script). Otherwise Bazhen can't tell that the agent is up. Put no secret
in `command`: `bazhen doctor` and other programs on this computer can show it.

**You start a new or changed launcher first.** Bazhen shows you its command, and refuses the start if the
file has changed since. Until then no agent can use it. Bazhen checks the entry, not the program it
names: whoever can change that program changes what runs.

**`model` and `effort`** are what a new session starts on when its launch names none. `--model` and
`--effort` come before them. With `--model` for another model, `effort` is left out too, as it was chosen
for this one. The command's answer names both:

```
launched agent_… on a-whole-model-id at high effort
```

- An agent keeps the model and effort it was started on for every later start, whatever the file says by
  then.
- A launch that goes on with a session (`--session`) takes neither: the session has its own. The answer
  says that too.
- Write the model's whole id. An alias such as `opus` stands for another model once a newer one is out.

**An agent keeps its launcher** for every later start, and doesn't start while the launcher is gone from
the file. An agent it starts gets the plain harness, unless that start names the launcher too.

**To have a Claude Code agent through a launcher follow light and dark**, choose Auto once with `/theme` in
Claude Code, then restart the agent. Without it, its terminal stays dark. Bazhen can't see a theme that the
launcher sets itself: that one counts over yours, and may be hard to read in the other light.

A Claude Code agent started through a launcher doesn't report its cost. How full its memory is
[Bazhen reads from its conversation](presets.md#when-an-agents-memory-runs-out).

With `tool = "opencode"`, a launcher leads to an opencode server on another computer instead, and has
settings of its own: see [opencode on another computer](opencode-elsewhere.md).

### For Codex

With `tool = "codex"`, your command starts only Codex's server, which holds the sign-in and talks to the
model. Bazhen starts Codex's screen itself, with the `codex` on your `PATH`. It runs `command` followed by
`app-server daemon start`, with no terminal. The command must:

- set `CODEX_HOME` to a folder other than your own Codex home (one inside it is fine), so that its
  server and account are apart from your other Codex agents'
- pass those words on to Codex, and its exit code back
- print nothing of its own on stdout (stderr is fine)
- end once the server is up: within a minute, or three the first time

Run it once in a terminal before you launch through it: Bazhen can't show it asking you to sign in, and
Codex may install its server first. Name it by its full path if only your login shell finds it.

Bazhen runs the command when an agent is launched or respawned through it and the server isn't up, and
once by itself if the server goes away while agents are on it. If it goes away again soon, the agents'
activity says so: respawn one to start it again. Messages wait while the server is down, or while the
launcher leads to a server without the agent's conversation, as after you change `command`. A failed
command is reported without its text, so run it in a terminal to see why. A past session can't be picked
up through such a launcher.

## The environment agents get

Agents and shells get the environment a new terminal of yours would have, whoever ran `bazhen start` and
from where. At each start Bazhen asks your login shell (`$SHELL -l -i`) for it. A shell in Bazhen gets
what a terminal app starts with, and runs your login and rc files itself. Variables of Bazhen, tmux and
the harnesses' own sessions are left out.

**A variable you only typed before `bazhen start` isn't in it,** as it isn't in a new tab. Either:

- set it in your shell's rc file, then run `bazhen env refresh`. Agents and shells started from then on
  have it. Codex's own server and the lists of models keep what Bazhen started with until you restart it
- or name it in `passthrough`: Bazhen then takes it from wherever `bazhen start` or `bazhen env refresh`
  runs. That also gives back one Bazhen leaves out, such as `SSH_CONNECTION`, `SSH_TTY` or a forwarded
  `SSH_AUTH_SOCK`, which name one SSH login and end with it. It wins over your desktop session's own

**Your rc files get 10 seconds,** no terminal and no input. `BAZHEN_ENV_CAPTURE` is set meanwhile, so you
can skip a line then, such as one that starts tmux: `[ -z "$BAZHEN_ENV_CAPTURE" ] && exec tmux` (fish:
`set -q BAZHEN_ENV_CAPTURE`). A program they leave in the background runs on. If your login shell gives no answer, Bazhen starts on
the environment `bazhen start` ran in, and `bazhen start` and `bazhen doctor` say so.

**On a Mac** your ssh-agent comes from launchd. If you start Bazhen there over SSH and agents have none,
run `bazhen env refresh` in a terminal app on that Mac.

**Started by an agent,** or in a shell in Bazhen, it takes nothing else of that one's settings, such as
`LANG` or `TZ`: your session and your login files set them. The daemon run by itself, as `bazhen-daemon`,
asks nothing and keeps the environment it was given.

### `shell = "login"`

With `agents.shell = "login"`, each agent starts through your login shell, so your rc files run again at
every launch. `$SHELL` must be an absolute path. Then:

- your rc can export variables Bazhen leaves out, and they reach the agent
- an rc that prompts, or that starts tmux, stops the agent from launching. Guard such a line:
  `[ -z "$TMUX$BAZHEN_AGENT_ID$BAZHEN_ENV_CAPTURE" ] && exec tmux` (fish:
  `set -q BAZHEN_AGENT_ID; or set -q BAZHEN_ENV_CAPTURE`)

### Started by the desktop app

The app has no terminal's environment, so it runs `bazhen start --login-env`. That leaves out what the
app itself added, and asks your login shell where Bazhen's home is: `BAZHEN_HOME`, the `XDG_*_HOME`
folders, `XDG_RUNTIME_DIR`, on a Mac `TMPDIR`, and your other `BAZHEN_*` settings. So the app and your
terminals use one Bazhen. It takes no `--home` and no `--port`.

Asked so, bash reads `.bash_profile` and not `.bashrc`, which a new terminal window may read alone. Set
`BAZHEN_HOME` where both see it: in `.bashrc`, with a `.bash_profile` that sources that. The same goes for
your `PATH`, by which the app [finds a `bazhen`](desktop-app.md#setting-bazhen-up-and-starting-it) it didn't
set up itself.

If your login shell gives no answer, Bazhen starts all the same and names the folder it keeps its data
in. Where your shell's files set `BAZHEN_HOME`, an XDG folder or, on a Mac, `TMPDIR`, that isn't the
Bazhen your terminals use. To go back to yours, mend the file so that it answers within 10 seconds,
end this one with the command the warning gives, `BAZHEN_SOCKET=… bazhen stop`, and press Start Bazhen
in the app's window.

## Desktop notifications

On Linux Bazhen shows them itself, through `notify-send`, and `notifications.desktop` turns them off.

On a Mac [the desktop app](desktop-app.md#notifications) shows them, and `notifications.desktop` does
nothing there: a `config.toml` you share between the two needs no change.

## Updates

Once a day an installed Bazhen asks GitHub for
[one small file](upgrades.md#the-file-a-release-is-found-by), which names the newest version and what is
new in it. GitHub sees your internet address and the time. It gets nothing else of yours, not even which
version you have. Nothing is downloaded or installed.

- **To turn it off,** use the switch in Settings, on Bazhen's page: neither `config.toml` nor a command has
  it. From then on it asks nothing.
- **It asks with `curl`,** which has to be there for this alone. Behind a proxy, set `https_proxy` where your
  login shell sets its environment; Bazhen doesn't read `~/.curlrc`.
- **A newer version** gets a line at the head of Bazhen's page, with what is new in it. Closed, it stays
  so on all your devices until there is one newer still; Settings names it all the same.
- **The desktop app** is updated apart from Bazhen. Once a newer Bazhen runs than the app is, its page says
  so in the app, with a button to where that version's files are.
- **`bazhen doctor`** says when it last looked, what came of it, and how to update.
- A Bazhen you built from a checkout never asks.
