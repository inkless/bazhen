# Bazhen

Homepage: <https://bazhen.guangda.me/>

Local-first environment for operating a fleet of 20+ concurrent development agents, with native
lead, worker, and reviewer presets and fully interactive terminals.

Early foundation: a local daemon that owns durable terminals, each held by a process of its own
([docs/holder.md](docs/holder.md)), and a web client. Agents, tasks, and orchestration come later.

## Requirements

- Node.js 26 or newer (development uses the version `.nvmrc` pins)
- pnpm 12 (pinned through `packageManager`)
- GNU Make 3.81 or newer, the repository's task runner: macOS ships 3.81
- Rust through rustup, which installs the toolchain `rust-toolchain.toml` pins on first use, and
  once per machine the cargo tools `make check` and `make test-falsify` run:
  `cargo install --locked cargo-nextest@0.9.152 cargo-deny@0.20.2 cargo-mutants@27.1.0`; for
  `make coverage-rust` also `cargo install --locked cargo-llvm-cov@0.9.4` and
  `rustup component add llvm-tools`
- macOS or Linux
- For the tests that need a sandbox, Docker, or Podman with its `docker` shim (`make test-real`)

## Setup

In the checkout:

```sh
pnpm install --frozen-lockfile  # the dependencies, and the git hooks
make check-pr                   # the checks CI would run for this branch's change
make check                      # every check CI runs on a workstation
```

Every command is a make target: `make help` lists them, and `make <target> ARGS='<args>'` passes
arguments on to the target's command, which reads them as its shell would.

## Commands

| Command                            | Does                                                                                                                                                |
| ---------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `pnpm install --frozen-lockfile`   | Install exactly what the lockfile records, and the git hooks (husky)                                                                                |
| `make dev`                         | Start the daemon (`http://127.0.0.1:7900`) and the web dev server (`http://127.0.0.1:7901`); no vite keyboard shortcuts                             |
| `make bazhen ARGS='<noun> <verb>'` | The CLI: `start`, `stop`, `status`, `doctor`, `env refresh`, `config <check \| apply>`, `devices [list \| pair \| revoke <id>]`, and the rest below |
| `make check-pr`                    | The branch's `Control:` and `Guard:` lines, then the gates its change can affect, by CI's selection: before a PR                                    |
| `make check`                       | Standards check, lint, format check, type-check, small and medium tests, clippy, cargo-deny, nextest                                                |
| `make test`                        | Small tests                                                                                                                                         |
| `make test-real ARGS='[suite…]'`   | The tests that need a sandbox, in a throwaway Linux container: api, e2e, holder, rust                                                               |
| `make test-falsify`                | Run the branch's new tests against the base's source, Rust ones against mutants of the change, in a sandbox only; CI runs it on PRs                 |
| `make build`                       | Install the dependencies, build the packages, the web bundle the daemon serves at `http://127.0.0.1:7900`, and the holder                           |
| `make format`                      | Rewrite files with oxfmt and rustfmt                                                                                                                |

Contributing, for people and agents: [AGENTS.md](AGENTS.md) and [docs/standards/](docs/standards/).

## Layout

- `crates/bazhen-daemon` — the service: configuration and paths, HTTP API, SQLite store (Rust)
- `crates/bazhen-daemon-bin` — `bazhen-daemon`, the daemon's binary, and the black-box tests
  that start it (Rust)
- `crates/bazhen` — `bazhen`, the command agents and people run, a client of the daemon's Unix
  socket (Rust); `make build` builds it at `target/release/bazhen`. `bazhen start` finds the
  checkout from the binary's resolved path, three levels up, so link to the binary rather than
  copy it, and keep it under the checkout: a `CARGO_TARGET_DIR` elsewhere breaks `start`.
  Agents run `bazhen` from their PATH, so link it into a directory on the PATH they start with,
  for example `ln -s "$PWD/target/release/bazhen" ~/.local/bin/bazhen`; `bazhen doctor` warns when
  agents find none, or one that isn't this checkout's build
- `crates/bazhen-hook` — `bazhen-hook`, the hook client harnesses run (Rust)
- `crates/bazhen-holder-proto` — `holder/1`, what the daemon and a PTY holder say (Rust)
- `crates/bazhen-json` — JSON read into a `Value` with every object key only a key, as a
  JavaScript peer reads it (Rust)
- `crates/bazhen-holder` — `bazhen-holder`, the process that holds one terminal's PTY and child (Rust)
- `crates/bazhen-holder-engine` — a terminal's screen and compact history, for the PTY holder (Rust)
- `crates/bazhen-pid` — a process's session, group and socket peer as the kernel answers them,
  never taking the 0 it gives for one outside this PID namespace for a pid (Rust)
- `apps/web` — the web client the daemon serves, React + Vite, drawn with the design system's widgets
- `packages/protocol` — shared types, schemas, and the protocol id clients compare with the daemon's
- `packages/web-ui` — the design system: tokens, stylesheets, and the widgets that wrap React Aria
  Components (`docs/standards/ui.md`)
- `tests/e2e` — Playwright browser tests
- `crates/bazhen/tests/cli` — the `bazhen` CLI as a process, against a fake daemon (Rust)

## Configuration

`~/.config/bazhen/config.toml` (or `<BAZHEN_HOME>/config/config.toml`). An unknown key or a wrong
value stops the daemon with a message naming the file and the key, except in `[programs]`, whose
mistakes Settings shows; `bazhen doctor` shows what it runs with. `bazhen config check` names the
mistakes in the file, each with its line or its setting, whether or not the daemon runs: run it
after an edit, before a restart, until it finds none. It doesn't look at whether the port is free or
a folder can be made. `bazhen config apply` then has the running daemon take the file: `[memory]`,
`[computer]`, `[notifications]`, `[[keep]]`, `[permissions]`, `[programs]`, `[approver]` and the
launchers for Claude Code count at once, and it names what else changed, which counts after a restart. With a
mistake in the file nothing changes, and it names each as `config check` does, in words that can
quote a wrong size or address. A script you confirmed goes on running as it was until you confirm
the change or press Stop in Settings, and a launcher for Claude Code that changed starts nothing
until you start it yourself. Reload in Settings, on a paired browser, does the same: Settings then
says on which line each mistake is, or what waits for a restart.

```toml
[daemon]
port = 7900 # or BAZHEN_PORT

[computer]
name = "Mac" # what you call this computer, for its page's title and notifications; none unless you say

[notebook]
path = "/abs/path" # or BAZHEN_NOTEBOOK

[agents]
shell = "direct" # or "login" (BAZHEN_AGENTS_SHELL)

[agents.env]
deny = ["MY_SESSION_*"] # never give agents these: names, or prefixes ending in *
passthrough = ["ITERM_PROFILE"] # give agents these, though Bazhen would strip them

[web]
external_origins = [
  "https://bazhen.example.com", # the first is where an alert's link opens: the one your phone uses
] # or BAZHEN_EXTERNAL_ORIGINS, comma-separated; see below
pairing = "auto" # or "always" (BAZHEN_PAIRING); see below
listen = "loopback" # the only value it takes: the daemon refuses "lan" (docs/lan.md)

[notifications]
desktop = true # show what needs you on this machine's desktop while no dashboard is in sight

[shells]
retype_last_command = false # keep each shell's last line to type back; see docs/shell-integration.md

[memory]
remind_at = "70%" # when an agent's memory is nearly full: a share, or tokens as "260k"; see below
shorten_at = "400k" # when an agent's memory is shortened, in tokens; the harness's own unless set

[[keep]] # keep old versions of a file in the notebook, none unless you say; see below
files = "**/handoff.md"
to = "handoffs/{date}.md" # beside the file
when = "changed" # or "daily"

[runtime]
default = "holder" # the only runtime: "tmux" is refused when the config is read

[attach]
detach_keys = "ctrl-],ctrl-]" # what detaches `bazhen terminals attach`, as ctrl-p,ctrl-q; or --detach-keys

[permissions] # leave it out, and an agent waits for your answer for as long as it takes
deny_after_minutes = 30 # after how long the answer becomes no, 1 to 1260 (21 hours)

[approver] # who answers permission requests while you have it switched on; see "The approver"
harness = "claude-code" # this or "codex"; this one unless you say
model = "sonnet" # the model it is asked for; this one, or "gpt-6-luna" for codex, unless you say
launcher = "gateway" # one of your [launchers], for that harness; none unless you say

[programs.notify] # a script Bazhen may run once you confirm it; see "Programs you confirm"
file = "~/bin/notify" # absolute, or under your home as ~/
time_limit_seconds = 10 # 1 to 120; 10 unless you say

[launchers.gateway] # a name of yours to start a harness by; see below
tool = "claude-code" # the harness it starts: this or "codex"
command = ["my-wrapper", "claude"] # the program and its first arguments
models = ["opus"] # optional: models the app offers for it

[terminals]
max_open = 100 # agents' and shells' terminals open at once
history_lines = 10000 # lines of history each new terminal keeps, up to 100000; see below
memory_max = "50%" # each holder terminal's memory, where it can be contained; see docs/holder.md
total_memory_max = "80%" # every holder terminal's together: at least 64M, a whole 1-100%, or "infinity"
swap_max = "0" # each holder terminal's swap: bytes, "0" for none, or "infinity"
```

A launcher starts Claude Code through a command of your own, such as a wrapper that signs in first:
`bazhen agents launch gateway`. Bazhen adds Claude Code's own arguments after `command`'s, so the
command must pass them on, and must end by replacing itself with Claude Code (`exec` in a shell
script), or Bazhen can't tell the agent is up. Put no secret in `command`: it is shown in
`bazhen doctor` and to other programs on this machine. After a change, press Reload in Settings; a
launcher for Codex counts once the daemon is restarted. An agent keeps its launcher for every later
start, and one whose launcher is gone from the file doesn't start until it is back. Every start runs
the entry as it is now. One of yours shows you its command first if you haven't started it as it is,
and is refused if the entry isn't as you were shown it. An agent's start is held to neither. An
agent running through a launcher that starts others with a plain `--launch claude-code` gets Claude
Code by itself: it names the launcher with `--launcher` to use it. A Claude Code agent started
through a launcher doesn't report its cost or how full its memory is, and isn't given Bazhen's light
or dark theme. Bazhen checks the entry, not the program it names: whoever can change that file
changes what runs.

With `tool = "codex"`, the command starts only Codex's server, which holds the sign-in and talks to
the model; Bazhen starts Codex's screen itself, with the `codex` on your `PATH`, joined to that
server. Bazhen runs `command` followed by `app-server daemon start`, with no terminal and nothing to
type into it. The command must:

- set `CODEX_HOME` to a folder other than your own Codex home (one inside it is fine), so that its
  agents' server and account are apart from your other Codex agents'
- pass those words on to Codex, and its exit code back
- print nothing of its own on stdout (stderr is fine)
- end once the server is up: within a minute, or three the first time

Bazhen can't show it asking you to sign in, and Codex may install its server first, so run the
command once in a terminal before you first launch through it. Name it by its full path if only your
login shell finds it.

Bazhen runs the command when you or an agent launches or respawns an agent through it
and the server isn't up, and once by itself if the server goes away while agents are on it. If the
server goes away again soon, its agents' activity says so: respawn one, or launch another through
the launcher, to start it again. A restart of the daemon joins the server that is running. Mail to an agent waits while its server is
down, and while the launcher leads to a server that doesn't have the agent's conversation, as after
you change `command`. If the command fails, the launch says so without quoting it, so run it in a
terminal to see why. A past session can't be picked up through such a launcher.

`bazhen terminals attach` uses the local terminal grid. The first view to open a terminal sizes it;
after that it takes the size of the view last typed in or, in the web app, last focused or clicked,
and closing one leaves it. When another view drives at a different size, lines in a passive CLI view
can wrap and scroll differently. Web views use the holder's grid.

A program that takes the mouse, as Claude Code's and Codex's full screens do, gets a drag in the web
app too. What it copies goes to the clipboard of the device you are at, right after a key or a press
in its terminal, one copy for each. Where the browser doesn't allow that, as it doesn't some seconds
after the press, the terminal says so and offers Copy, except on a page served over plain HTTP from
another machine, which has no clipboard. A program can't read the clipboard, and a text over 1 MB
isn't copied. On a phone, Copy text in the key bar has what is on the screen.

To select its text in the page instead, hold Shift as you drag, or Option on a Mac, where a
Shift-drag is the program's as well. Then copy with Cmd+C on a Mac and Ctrl+Insert elsewhere, as
Ctrl+C goes to the program. Select once the program has stopped printing: the selection stays where
it is on the screen while the text moves under it.

Ctrl+V in Claude Code or Codex pastes the picture in the clipboard of the computer the agent runs on,
on a Mac too (Ctrl, not Cmd). If the agent finds none though you copied one there, run
`bazhen env refresh` in a terminal on that desktop, then stop the agent and respawn it. On Linux,
Claude Code needs `wl-clipboard` installed, or `xclip` on X11.

Codex starts full screen, as it does outside Bazhen. It then keeps its place when the page reloads,
and the prompt it is answering stays in view. In exchange:

- its conversation isn't in the terminal's history, so `bazhen terminals screen --history` doesn't
  print it, and it is gone from the terminal once Codex exits
- a link you click opens on the machine Codex runs on as well
- a wheel notch scrolls one line; `mouse_scroll_speed = 3` under `[tui]` makes it three, and a swipe
  on a phone three times as far

To have Codex draw inline instead, with its conversation in the terminal's history, set this in
`~/.codex/config.toml`. Codex may have put a `[tui]` table there already: add the line to it, as
Codex starts no agent on a file with two. Agents started, resumed or respawned after that follow it:

```toml
[tui]
alternate_screen = "never"
```

opencode agents run the `opencode` on your `PATH`, version 2.6 or a later 2, on your own settings
and sign-in. Start one from the app or with `bazhen agents launch opencode`. Bazhen starts them
again on their conversation, says what they are doing, and sends them messages and tasks, which one
at work reads before its turn ends. It can't start one on a past conversation or through a launcher
yet. What it asks is on its own screen and in Needs you, where you or the approver can answer its
permission requests, and you a single question, in your own words. Several questions at once, or one
with several answers, are answered on its screen only.

A yes in Needs you is for that one request: Bazhen never has opencode always allow anything. An
answer of "always" on its screen is saved by opencode for the whole project: every opencode of yours
in it, agent or not, does that unasked from then on. With no `--permission-mode` your opencode
settings decide what an agent does unasked; with one, what you chose to always allow still holds.
Bazhen's own commands don't ask, except one with a `>` in it, as when its output goes to a file.

Each session on the agent's screen has the agent's mode and instructions: an older one of yours that
you go on with there gets them with its next turn, and keeps them. An agent in `auto` starts an
opencode agent with no mode too, since opencode has no `auto`: your own opencode settings stand,
which may allow more than Claude Code's `auto` does. Name a model with `--model`, or set one in
opencode's settings, before the first message you type: until opencode has read its settings it can
pick one of its own.

Don't work on an agent's conversation from a second opencode while the agent runs: each runs turns
without knowing of the other's, and Bazhen sees only the agent's. Each agent has an opencode server
and screen of its own, which take about 500 MB of memory. None of this has been tried on macOS.

Terminals run on holders only, and need no tmux. A terminal an earlier Bazhen left on tmux is
marked lost the first time the daemon starts, and its tmux server is left alone: stop it yourself.
A lost shell restarts on a holder, in the same directory.

Each line of history costs memory in every view of a terminal: at 100,000 lines of 200 columns, a
full history is roughly 240 MB per view.

Desktop notifications go through `notify-send` on Linux, and on macOS through Bazhen's own
notifier app, which `make build-notify` builds with Xcode's command-line tools (restart the
daemon after). The first notification asks for permission for "Bazhen"; clicking one opens the
inbox. `bazhen doctor` says when the app isn't built, and whether macOS allows its notifications:
where it doesn't, they are off until you turn on Allow notifications in System Settings →
Notifications → Bazhen.

Agents and shells get the environment a new terminal of yours would have, whoever ran
`bazhen start` and from where: you in a terminal, you over SSH, or an agent. At each start Bazhen asks
your login shell (`$SHELL -l -i`) for it, so what your login and rc files set is what agents get. A
shell in Bazhen gets what a terminal app starts with, and runs those files itself. Bazhen's, tmux's,
harnesses' session and terminal-presentation variables are left out.

A variable you only typed in the terminal before `bazhen start` isn't in it, as it isn't in a new tab:

- Set it in your shell's rc file, then run `bazhen env refresh`, which asks your login shell again.
  Agents and shells started from then on have it.
- Or name it in `passthrough` under `[agents.env]`: then Bazhen takes it from wherever `bazhen start`
  or `bazhen env refresh` runs. That also gives back a variable Bazhen leaves out, such as
  `SSH_CONNECTION`, `SSH_TTY` or a forwarded `SSH_AUTH_SOCK`, which name one SSH login and end with it.
  What you name there wins over your desktop session's own.

Started by an agent or in a shell in Bazhen, it takes nothing else of that one's settings, such as
`LANG` or `TZ`: your session and your login files set them. On a Mac your ssh-agent comes from
launchd; if you start Bazhen there over SSH and agents have none, run `bazhen env refresh` in a
terminal app on that Mac.

Your rc files get 10 seconds, no terminal and no input, and a program they leave in the background
runs on. `BAZHEN_ENV_CAPTURE` is set while they are asked, so you can skip a line then, such as one
that starts tmux (`[ -z "$BAZHEN_ENV_CAPTURE" ] && exec tmux`; fish: `set -q BAZHEN_ENV_CAPTURE`). If
your login shell gives no answer, Bazhen starts all the same, on the environment `bazhen start` ran
in, and both `bazhen start` and `bazhen doctor` say so. The daemon run by itself, as `bazhen-daemon`,
asks nothing and keeps the environment it was given.

Codex's screen also gets `HC_TERMINAL_ID=bazhen`. While it is set to anything, Codex sends what you
copy to its terminal as well as to the clipboard of the machine it runs on. When the pinned Codex
moves, check that `tui/src/terminal_capabilities.rs` in its source still reads it. To see it, drag
over text in Codex on a machine with a display: with the variable set Codex's output has the copy as
`ESC ]52;c;`, and without it, and without the three above, it has none.

With `agents.shell = "login"`, each agent starts through your login shell (`$SHELL -l -i`, which
must be an absolute path), so your rc files run again at every launch, like a new tab. Be aware:

- Your rc can export variables Bazhen strips, and they reach the agent.
- An rc that prompts, or that starts tmux when `$TMUX` is empty (`[ -z "$TMUX" ] && exec tmux`),
  stops the agent from launching. Every agent has `BAZHEN_AGENT_ID` set before your rc runs, so
  guard such lines on it, and on the variable set while Bazhen asks your login shell, for example
  `[ -z "$TMUX$BAZHEN_AGENT_ID$BAZHEN_ENV_CAPTURE" ] && exec tmux` (fish:
  `set -q BAZHEN_AGENT_ID; or set -q BAZHEN_ENV_CAPTURE`).

### On every device

Key bindings in `[keys]` in `config.toml` reach every device once you press Reload in Settings or run
`bazhen config apply`, in terminals already open too. A device's own `bazhen.keyMap` (below) goes
over `[keys.terminal]`, chord by chord.

```toml
[keys.terminal] # what a chord sends to the terminal's program, or false to unbind
"shift+enter" = "\u001b\r"
"meta+." = false

[keys.app] # the key an action has in place of its default, a list of up to 4, or false for none
goto = "mod+j"
"details.toggle" = ["mod+alt+d", "mod+alt+b"]
"fleet.toggle" = false
```

A chord is modifiers (`ctrl`, `alt`, `shift`, `meta`) then a key, one character or a key's name
such as `enter`, `escape`, `space` or `f5`, joined by `+`.

A `[keys.app]` chord may also write `mod`, which is ⌘ on Apple's platforms and Ctrl+Shift elsewhere.
So `mod` takes no `ctrl`, `shift` or `meta` beside it: off Apple, `mod+shift+p` names the same
modifiers and key as `mod+p`, so write `meta+shift+p` instead. Two actions whose chords are
one press on any platform are both skipped, however each is written: off Apple, `ctrl+shift+?` is
`mod+/`.

`[keys.app]` binds the web app's actions: `goto`, `needs-you`, `fleet.toggle`, `details.toggle`,
`agent.previous`, `agent.next`, `shortcuts`, `notebook`, which opens the Notebook with the cursor in
its search field, `"project.1"` to `"project.9"`, which switch to the project at that place in your
order, `settings`, `shell.new`, which opens a shell beside the agent shown or, on any other page, a
standalone one, `shell.standalone`, which opens a standalone one from any page, `shell.previous` and
`shell.next`, and two that have no key until you give them one:
`agent.pin`, which pins or unpins the agent shown, and `changes.toggle`, which shows or hides what
it changed in the code. An action it doesn't name keeps its default keys, but
for one you gave to another action. The app's shortcut list shows the keys as they are now, and
names each entry it couldn't apply and why. It lists `[keys.terminal]`'s chords too, without the
text they send, and says where the app or the browser takes one first. At most 200 actions and 200
terminal chords are served.

A terminal's text is at most 256 bytes. An entry Bazhen can't use never stops a start: it is skipped,
and the app's shortcut list says what was and why. A Reload or an apply takes nothing of a file with
a mistake anywhere in it, so the keys stay as they were, and `bazhen config check` names each.

Bindings used to be in a file of their own, `keys.toml`, which isn't read any more. Move its tables to
`config.toml`: `[app]` is now `[keys.app]`, and `[terminal]` is `[keys.terminal]`.

Only the human reads the bindings through the daemon: an agent is refused `GET /v1/keys` and the
`keys` view.

### On each device

The theme is one for everything: System, Light or Dark in Settings, and whose colors, Bazhen's or
Gruvbox's, for the page on every device, the
shells and the agents. Every page and terminal changes at once, though a running Codex keeps some of
its colors until it is started again. With System each device's page follows
that device, and terminals look as the page you last used does.

The web app's other settings stay in the browser that sets them, in its local storage, and nothing
syncs them. Only the projects' order, set there too, is the daemon's and the same on every device. Open Settings from the gear in the top bar, from a phone's Fleet tab or from Go to. A
change there applies at once, in the browser's other tabs too, and each setting can go back to its
default. A terminal already open takes a new font, text size, key map or Option key as it is.

Each is stored under a key of its own:

- `bazhen.fontFamily`: a CSS family list, such as `"Iosevka Term"`, to draw terminals in a font
  installed on that device. Quote a name that isn't only letters, digits, `-` and `_`.
  Terminals are drawn in JetBrainsMono Nerd Font Mono, which the page bundles, so Nerd Font icons
  work with nothing installed, and it still draws whatever glyph and icon the family you name
  lacks, or the whole terminal if the device doesn't have that family. Leave out a generic family
  such as `monospace`: it draws the text itself, so the bundled font never does.
- `bazhen.fontSize`: the size of a terminal's text in px, a whole number from 10 to 20. Without it a
  terminal is drawn at 14, or at 12 on a touch device.
- `bazhen.keyMap`: keys over the app's built-in ones and `[keys.terminal]`'s, as JSON, such as
  `{"shift+enter": "\u001b\r"}`; `null` unbinds a key. Settings names the line that isn't JSON, or
  the key that can't be used. What a key sends is stored and shown as you typed it, but curly double
  quotes are made straight where the JSON can't be read with them.
- `bazhen.optionIsMeta`: `true` for a Mac's Option key to send Alt+letter rather than type the
  characters it puts on keys.

The page goes on without a font, text size or key map it can't use, and says which
and why in a notice that stays until you close it or none is left. A value it can't use stays stored
until you replace it or go back to the default. A browser that keeps no site data keeps no settings
either: Settings says so, and a change lasts until the page reloads.

### Reaching Bazhen from another device

The daemon listens on `127.0.0.1` only and never terminates TLS. It doesn't serve the LAN itself,
and refuses `web.listen = "lan"` ([docs/lan.md](docs/lan.md)). To open it from another machine,
forward a port to it over SSH, through Tailscale or another VPN when the machines aren't on one
network: [docs/remote.md](docs/remote.md) needs no proxy or external origin. Another machine's
Bazhen opens in a browser only: the desktop window shows the one on its own computer.

To open it from a phone, bring your own route to that port that runs on this machine, such as a
local reverse proxy: a proxy on another host can't reach a loopback port.
[docs/caddy.md](docs/caddy.md) sets up Caddy, with your own domain or without one. Build the web app
(`make build`), point the route at the daemon, `http://127.0.0.1:7900`, which serves the built app
as well as the API, and list the address it presents, exactly as the browser shows it (scheme, host
and any port), in `BAZHEN_EXTERNAL_ORIGINS` or `web.external_origins`:
`BAZHEN_EXTERNAL_ORIGINS=https://bazhen.example.com make bazhen ARGS=start`. The daemon then accepts
that address, and refuses every other non-loopback one; it logs it at start, and `bazhen doctor`
lists it. Build again after you pull: the daemon serves whatever was built last, from the next page
load on. Never point a route at the web dev server (`make dev`, port 7901): it serves the
repository's source. It refuses a request with another Host, another page's Origin, or a proxy's
forwarding header, but a forwarder that presents a loopback Host and adds no header (`socat`,
`ssh -R`, a proxy set to rewrite Host) gets through, and with it the source. An external origin that
is plain `http://` to another host is refused: anyone on the network could read the traffic, and a
browser makes no key for such a page, so it couldn't pair.

Once any external origin is set, every browser must pair before it can reach anything, on
loopback too. A proxy in front can make any request look like loopback's, so loopback alone
proves nothing. Run `bazhen devices pair` and enter the code it prints on the page. The code works once,
for 5 minutes. The browser then makes a key of its own, which never leaves it, and proves with it
that it is the one you paired; it stays paired until it goes 30 days unused. A browser that has lost
its key, as when you clear its data, pairs again. `bazhen devices` lists paired browsers, and
`bazhen devices revoke <id>` ends one, closing the views it has open. A paired browser lists and
removes them too, itself included, under Devices in Settings. This machine's desktop tells
you each time a device pairs.
Pairing guards the route, but a paired phone can do anything you can: never put the route on the
public internet. Limit who can reach it with the route's own filter, such as Caddy's `remote_ip`
matcher, which also keeps strangers away from the pairing form.

With no external origin (`web.pairing = "auto"`, the default), Bazhen serves loopback only and
asks no browser on this machine to pair: any process or user on this machine that can reach the
daemon's port can drive your agents, as `bazhen doctor` says. The daemon tells your agents' own
processes from you there as it does on its socket, as far as
[What Bazhen knows about who is calling](#what-bazhen-knows-about-who-is-calling) says. A browser
that reaches it through `ssh -L` must pair once, whatever the setting, and so must one whose request
a proxy sent on (it carries `X-Forwarded-For`, `Forwarded` or another forwarding header).
A forwarder that adds no such header, such as `ssh -R` or `socat` onto the daemon's or the dev
server's port, isn't noticed: with one, set `web.pairing = "always"`. On a machine other people log in to, set
`web.pairing = "always"` (or `BAZHEN_PAIRING=always`) to require pairing on loopback too.

## The desktop window

`make desktop-app` builds a small app for the Linux or Mac computer you run it on, and installs it
for you alone, with no `sudo`. On Linux it goes in `~/.local/share` with an entry in your app
launcher, on a Mac in `~/Applications`. It is a window onto the Bazhen that runs on the same
computer, which it finds by itself; it starts none, and another computer's Bazhen opens in a browser
only. It never asks you for a pairing code: Bazhen lets it in over the local socket, as it does
`bazhen devices pair`, so it isn't among your paired devices either. One desktop app at a time is let in so.
Run the command again after an update; `make desktop-app-remove` takes the app away.

A web page of the notebook that Bazhen can't show opens in your usual browser. If yours must pair and
hasn't, it says so instead of showing the page: open Bazhen in it at the same address, pair it once,
and open the page again.

What a tab can't have:

|                             | Linux                    | Mac                |
| --------------------------- | ------------------------ | ------------------ |
| Start an agent              | Ctrl+Shift+N             | ⌘N                 |
| New shell                   | Ctrl+Shift+T             | ⌘T                 |
| Close the shell you're in   | Ctrl+Shift+W             | ⌘W                 |
| Zoom in, out, back to plain | Ctrl with +, - or 0      | ⌘ with +, - or 0   |
| Closing the window          | Quits; what runs goes on | Hides it; ⌘Q quits |

On Linux, Alt+K also opens Go to, beside Ctrl+Shift+K, and Alt+1 to 9 switch to the project at that
place, beside Ctrl+Shift+1 to 9, so a terminal's program no longer gets them. In a vi mode, where
Alt+K is Esc then k, press the two one after the other, or give `goto` another key in `[keys.app]`.

The window opens at the size it had last, maximized or full screen if it was, and where it was, but
for its place on Wayland, which the desktop chooses.

New shell opens one beside the agent shown, and on any other page a standalone one. A tab has it on
Ctrl+Shift+\ or ⌘\. Ctrl+Alt+Shift+T or ⌘⌥T opens a standalone one from any page, an agent's too, in
the window and in a tab.

Closing a shell asks first while a program runs in it, and never closes an agent. Ctrl+N, Ctrl+T and
Ctrl+W reach the terminal. `[keys.app]` in `config.toml` rebinds the first three, as `agent.start`,
`shell.new` and `shell.close`.

The Mac app is signed by no one, which macOS accepts from an app built on the same Mac. It has
run on a Mac in a test only, and no one has used it on one yet.

Bazhen has to be as new as the window: after an update run `make build`, `bazhen stop` and
`bazhen start` too. One from before the window could find it makes the window say it is too old; one a
little newer opens, without the three keys, or asks for a code where every browser must pair.

On Linux the app never runs without Chromium's sandbox. Stock Ubuntu 24.04 refuses the sandbox to a
program that has no AppArmor profile, so there the app stops before its window opens. It is so only
where `/proc/sys/kernel/apparmor_restrict_unprivileged_userns` is there and holds 1. To allow it, put
this in `/etc/apparmor.d/bazhen-desktop`, with your own home folder in the path, and run
`sudo apparmor_parser --replace /etc/apparmor.d/bazhen-desktop`:

```
abi <abi/4.0>,
include <tunables/global>
profile bazhen-desktop /home/you/.local/share/bazhen-desktop/bazhen-desktop flags=(unconfined) {
  userns,
}
```

## Installing Bazhen as an app on Linux and Windows

In a browser tab on a Linux, Windows or ChromeOS desktop, Ctrl+W, Ctrl+T, Ctrl+N, Ctrl+Shift+W and
Ctrl+Tab belong to the browser: they never reach the terminal, and Ctrl+W closes the tab. An
installed app's window passes Ctrl+W, Ctrl+T, Ctrl+N, Ctrl+Tab and Ctrl+Shift+Tab on to the
terminal. Ctrl+Shift+W still closes the window, and Ctrl+Shift+N still opens a browser window. Open
Bazhen in Chrome or Chromium, at `http://127.0.0.1:7900` or your HTTPS route, click the install
icon in the address bar, and open Bazhen from your app launcher from then on. The app runs in the
same browser profile, so at the same address it keeps the browser's pairing and needs no second
`bazhen devices pair`.

While Ctrl is down in a terminal, closing a tab, or the app's window, asks first: Ctrl+W in a tab,
and Ctrl+Shift+W in the app. Firefox can't install Bazhen as an app, so there the question is all
there is. A Mac doesn't lose Ctrl+W, and a phone or a tablet is touch-first, so Bazhen offers them
no app and doesn't ask.

## The inbox

Everything an agent needs you for collects in the inbox, and each item offers only what can be
done about it now:

- **Approvals** (a tool call asking to run): Allow or Deny. The agent waits for as long as it takes.
  With `deny_after_minutes` under `[permissions]`, the answer becomes no after that time: the agent
  is told that nobody answered, and the item says when that will be. The time stops while the
  machine sleeps, and a change of it counts for the requests that come after. Answering in the
  terminal instead closes the item. If the daemon restarts meanwhile, the item closes and a new one
  opens, with the full time. After that, a Claude Code request you answer in the terminal may stay
  in the inbox, or show again, until the agent's turn ends, its next prompt, or its time is over.
  Pressing either button changes nothing for a tool that already ran. An idle agent gets no messages
  while such an item is open: once it is closed, send it another message or type in its terminal,
  and it gets them all. A Claude Code request can be answered from the inbox for 20 days, or 21 at
  most where the daemon restarts meanwhile; after that, only in the terminal. An agent that has run
  since before those 20 days came in keeps the 24 hours it had until you respawn it, and on a
  platform Bazhen has no `bazhen-hook` for, mail held back by such an item for more than 23 hours
  waits for the agent's next turn. A request from a Codex thread that belongs to no Bazhen agent
  shows only in the terminal. **Deny with a reason** tells the agent why, in up to 2,000 characters.
  Claude Code gets it as the refusal's own message. Codex has no place for one, so it goes into the
  agent's turn just before the refusal, and shows in its terminal as if typed there. If the agent
  may not have got it, the request is denied all the same, and the item says so and keeps your
  words. That nobody answered reaches Codex the same way, but the item doesn't say if the agent may
  not have got it.
- **Questions**: a Claude Code `AskUserQuestion` is answered in the terminal; the inbox links to it.
  A Codex question (`request_user_input`) can be answered from the inbox when it is a single
  question and not a secret. So can a single opencode question that takes any text. Codex 0.166 lets
  an agent ask one only in **Plan mode** (switched in its TUI), or with `[features]
  default_mode_request_user_input = true` in your Codex config, an under-development setting;
  otherwise Codex refuses the question before it reaches Bazhen. MCP servers' elicitations and
  permission requests are answered in the terminal.
- **Failed turns**, **mail that couldn't be delivered**, and what an agent raises: Reply (sent to
  the agent as a message, which says that you answered and what), Send the message again, or
  Dismiss. What you replied is also listed under Agent messages in the agent's Details.

## Programs you confirm

Bazhen can run a script of yours by name, as you, but only one whose text you have read and
confirmed on a paired device. Try, in Settings, starts any of them. Bazhen itself runs two: `notify`
when something needs you, as "An alert on your phone" says; and `links` every few minutes, as
"What a task's links show" says.

1. Name it in `config.toml`, as `[programs.notify]` above does, and press Reload in Settings.
   The script is a UTF-8 text file of at most 64 KiB that starts
   with `#!` and holds no character that doesn't show.
2. Open Settings in a paired browser, and press **Read and confirm** under Programs. Confirm can be
   pressed once the end of the text has been on screen.
3. **Try** runs it once, and shows how it ended and what it printed. It gives `notify` a sample
   alert that says it is a test, and any other program no input.

What you confirm is the script's text, its path and its time limit. Bazhen keeps a copy and runs
that, so:

- An edit to the file changes nothing by itself. Settings shows what changed, and what you confirmed
  before still runs until you confirm the new text.
- **Removing the entry from `config.toml` doesn't stop a confirmed program.** Only **Stop**, in
  Settings, takes a confirmation back. Then the program doesn't start again until you confirm it
  again; a run under way ends within its time limit.
- What runs the script, such as `python3`, isn't part of what you confirm, nor are its startup files
  and modules, or the commands the script finds through `PATH`. They can change without Bazhen asking
  you again.
- The copy lies alone in a folder of Bazhen's, so the script won't find files kept beside the
  original. Name them by their full path; they aren't part of what you confirm either. It starts in
  `/`, and anything written beside the copy is removed when the program is next run or confirmed.
- It is given only `PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`, `LANG`, `TZ`, `TMPDIR`, and what starts
  with `LC_` or `XDG_`. A script behind a proxy must set the proxy itself.

At a run's time limit, or when the daemon stops, Bazhen ends the script and the processes in its
process group. One that has left the group, as `setsid` makes it do, goes on. If the daemon crashes,
nothing ends a run at its limit any more.

Each confirmation and each stop shows in the inbox with the device it came from, and Settings lists
the latest; open a line there for when its device paired and the device's id. If you didn't make
one, stop the program, then remove the device under Devices in Settings, or run
`bazhen devices revoke <id>`.

### An alert on your phone

Confirm a program named `notify`, and Bazhen runs it when a request needs you and no dashboard is in
sight. Bazhen sends nothing itself: the script hands the alert to whatever service you use. Without a
confirmed `notify` there are no alerts.

It is given three lines on its stdin: the project (or `Bazhen`), what is needed, and a link that opens
the request:

```
web
A tool call needs your approval
https://bazhen.example.com/needs-you#attn_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d
```

A script that posts them to an address of yours, to save as `~/bin/notify`:

```sh
#!/bin/sh
read -r project
read -r what
read -r link
curl --fail --silent --show-error --max-time 8 \
  --form-string "title=$project" --form-string "message=$what" --form-string "url=$link" \
  https://push.example.com/send
```

Name the fields as your service does. A script that must log in should read its key from a file only
you can read: what you confirm is shown in Settings.

- **The link** starts with the first address in `web.external_origins`, so put the one your phone
  opens first. With none set, the third line is empty. The link holds no key: a browser that isn't
  paired gets the pairing form, and nothing else.
- **What it says** is only the project's name and the kind of request, never an agent's words, since
  it passes through a service and shows on a locked phone.
- **When it runs**: at once if no dashboard is in sight, else as soon as none is, or after the request
  has waited 5 minutes. Runs start at least a minute apart. What comes meanwhile goes in one alert, which
  gives the number of requests and links to the list. A request answered before then isn't in it.
- **If it fails**, by an exit code other than 0 or by its time limit, the request goes with the next
  run. After three failed runs Bazhen gives that request up, and a notice in the inbox says how the
  last one ended.
- **After a restart** the daemon alerts again for what opened in the last 10 minutes and is still open,
  so one request may alert you twice.

### What a task's links show

A task can link to a pull request, a ticket or any other address. Each link has an address and, if you
like, a name and up to 5 labels: a few words each, in a tone. You and any agent set them
with `bazhen tasks link`, and a program of yours named `links` can keep them up to date. Bazhen only
shows them: it reads nothing at an address, gives no label a meaning, and tells no agent of one. An
agent that wants to follow a pull request does so itself.

```toml
[programs.links]
file = "~/bin/links"
time_limit_seconds = 60 # it asks about many links in one run
```

Every 5 minutes, and within a minute of a link being added, the program is given on its stdin the links
as they stand, one a line as JSON and at most 100 a run:

```text
{"id":"link_…","address":"https://…/pull/431","name":"#431","labels":[{"text":"p1","tone":"neutral"}]}
```

For each it knows, it prints a line with the link's `id` and what changes, `name`, `labels` or both:

```text
{"id":"link_…","labels":[{"text":"CI failing","tone":"danger"},{"text":"p1"}]}
```

That is all of it: the links come on stdin and the answers go to stdout, so the program sends Bazhen no
request and needs no token. A JSON Schema describes a line it is given,
[`Link.json`](packages/protocol/schema/Link.json), and a line it prints,
[`LinksScriptAnswer.json`](packages/protocol/schema/LinksScriptAnswer.json).

`labels` are all the link's labels from then on, so print again those you want kept. A name and a label
are 1 to 40 characters. A tone is `neutral`, `accent`, `positive`, `caution`, `attention` or `danger`,
and `neutral` if not given. A task's row shows the first label of each of its first 3 links; its page
shows them all.

`bazhen tasks links example > ~/bin/links` writes one for GitHub pull requests, which goes through `gh`
and `jq` ([`docs/examples/links-github.sh`](docs/examples/links-github.sh)). It keeps a link's name and
the labels it didn't set. Change what it says to your liking.

- **One script can call another**, so yours can answer for your tickets and leave pull requests to the
  example. Name each by its full path, and make it executable. What it calls isn't part of what you
  confirm:

  ```sh
  #!/bin/sh
  links=$(cat)
  printf '%s\n' "$links" | "$HOME/bin/links-github.sh"
  printf '%s\n' "$links" | "$HOME/bin/links-tickets"
  ```

- **To test it**, make it executable (`chmod +x ~/bin/links`), run it in a terminal with a link on its
  stdin, and check what it prints:

  ```sh
  echo '{"id":"link_01900000000070008000000000000000","address":"https://…"}' |
    ~/bin/links | bazhen tasks links check
  ```

  `check` names each line that can't be used, and why, and exits 1 if there is one. It needs no running
  daemon, and looks only at an id's form, not at whether a link has it. **Try**, in Settings, gives the
  program no links.

- **The last to say something wins.** What you or an agent say about a link lasts until the program
  next answers for it. A link it doesn't answer for stays as it was.
- **If it stops answering** for a link it answered for before, the link keeps its labels, and after
  15 minutes the task's page says when it was last read.
- **A line it can't use**, such as one with a longer label, is skipped. The daemon's log gives its number,
  `bazhen tasks links check` says why, and the log says how a run that failed ended; the lines of such
  a run still count.
- Links of a finished task are read for 24 hours more.

## The approver

Switch it on in Settings, and each permission request goes to the approver before it goes to you. When
it says yes or no, that is the answer, and you aren't asked. Whatever else it does, the request comes
to you as if there were no approver. It is off until you switch it on.

The approver is Claude Code, or Codex if you choose it, asked once for each request, by rules Bazhen
ships ([the text](crates/bazhen-daemon/config/prompts/approver.md)) or by rules of your own.

**What it says counts as your answer.** It is a model's judgement, and it can be wrong. It is also
asked about what a safety check of your own, such as a hook that makes the agent ask first, wanted you
to see. Leave the switch off where only you should decide.

- **The switch** is in Settings. Only a paired device can turn it on, and each time a notice in the
  inbox names the device. Any browser can turn it off, and so can `bazhen approver off` from any
  terminal, which an agent may run too.
- **Each request is a real call**, on the account Claude Code, or Codex, is signed in to on this
  machine. **Try**, in Settings, is one too, about a sample request. Codex's sign-in has to be in its
  `auth.json`, where it is unless you set `cli_auth_credentials_store`. With one in the system's
  keyring, every request comes to you.
- **It can do nothing but answer**: Claude Code is given no tools, and none of your hooks, settings or
  `CLAUDE.md` files. Codex has its tools switched off and is given none of your settings, and if it
  uses a tool all the same, its answer doesn't count. It does read the `AGENTS.md` in its home folder,
  and may start an MCP server that your organization's cloud config gives it. Your organization's own
  settings still apply.
- **A no** tells the agent that the automatic approver refused, and why. **Each answer** is in the
  inbox under what was closed, with its reason.
- **A request it can't be shown whole** comes to you, as one with a very long command does. Only the
  text of a file to be written may be cut.
- **If it fails** or takes over a minute, the request comes to you, and a notice says how it failed.
  While that notice is open, no other is added.
- **While it runs** nothing shows in the inbox, and your time to answer starts only when the request
  comes to you. You can answer in the agent's terminal meanwhile, and the approver's answer is dropped.
  It is dropped too when, before it came, the switch was turned off or the rules changed.
- It is asked only about permission requests that Bazhen can hold and show in full detail, never
  about an agent's question.

Under `[approver]` in `config.toml`, `harness` says which of the two it is, `model` is the model it is
asked for, and `launcher` starts it through one of your `[launchers]` for that harness, once you have
started an agent through that one yourself. After a change, press Reload in Settings: it counts from
the next request on.

### Rules of your own

Write them to `~/.config/bazhen/prompts/approver.md`, as plain text of at most 64 KiB. They replace
Bazhen's whole, so start from [Bazhen's own](crates/bazhen-daemon/config/prompts/approver.md), and keep
how they end: an answer is two lines, `yes`, `no` or `pass`, then why.

**They count from the next request on, and nothing asks you to confirm them.** Any program that runs as
you can write that file, an agent too. While the file is there but can't be used, as when it is empty,
every request comes to you, and Settings says why. Delete it to go back to Bazhen's rules.

## Where Bazhen keeps data

macOS and Linux both follow XDG (`~/.config/bazhen`, `~/.local/share/bazhen`, …). The socket
lives in `$XDG_RUNTIME_DIR/bazhen` on Linux and `$TMPDIR/bazhen` on macOS, mode 0700.
`BAZHEN_HOME` relocates everything under one directory and gives it its own holders;
`BAZHEN_NOTEBOOK` relocates only the notebook, the folder tasks' written work goes in
(`~/.local/share/bazhen/notebook`); an agent may read and write in its project's folder there,
`projects/<name>/`. Each task has a folder of its own, made when an agent is first given it, for its
plan and notes: `projects/<name>/tasks/<ID>/`, as `tasks/LK-214/`, or `tasks/<ID>/` in the notebook
for a task in no project, whose folder moves to a project's once an agent of that project takes the
task. `bazhen tasks show <task>` prints its path.
Folders that tools fill, `node_modules`, `__pycache__`, `venv` and `target`, are left out wherever the
notebook's files are listed or searched, as are names that start with a dot. A link to a file in one
of the four still opens it.
The Notebook's first page shows what was written last, or its folders, which open one at a time; the
four are named there and don't open. `GET /v1/notebook-level?at=<folder>`, for you and no agent, answers
what is directly in one folder, 200 rows at a time.
Over what was written last, and over the folders while the cursor is in the empty search field, stand the
five pages you opened last, on any of your devices. The daemon keeps the last 200 in its own database, not in
the notebook: `GET /v1/notebook-opened` answers them, for you and no agent, and what an agent reads is
never counted. Clear forgets them all.
`GET /v1/search?find=<words>`, for you and no agent, finds the tasks and folders that have every word in
their name or in one of their files. It looks inside notes (`.md`), web pages and `.txt` files, and knows
every other file by its name alone. It keeps no index: each search reads the files, for 3 seconds at
most, and one that ran out of time answers what it found by then with `outOfTime` true and in `leftOut`
how many files it didn't look in.
`BAZHEN_PORT` overrides the daemon's port.
`BAZHEN_WEB_PORT` names the web dev server's port, whose pages may act: the daemon admits their
loopback origins (`http://127.0.0.1:<port>`, `http://localhost:<port>`) only when it is set, and
never as a Host. `make dev` and `make daemon-dev` set it to 7901, where `make web-app-dev` serves
`apps/web`. The daemon refuses to start when it is its own port.
`BAZHEN_CLAUDE_PERMISSION_MODE` starts every Claude Code agent in that permission mode instead of
the one your settings pick, unless its launch names one (`--permission-mode`, or More… in the web
form).

A daemon that finds the folder under its former name, `~/.local/share/bazhen/bank`, settles it
once on start. Empty, it is removed. Holding something, it is moved to the notebook's default
place. A notebook set to that folder itself leaves it where it is. Otherwise the daemon refuses
to start, naming both folders and changing neither, when:

- the old folder is a link (never followed), or isn't a folder;
- it can't be read, or it is empty and can't be removed;
- the notebook is set to another folder, or is already there;
- the move fails, as it does across filesystems.

It also refuses `BAZHEN_BANK` and a `[bank]` table in the config file, naming their new names.

**Backing up** is yours to do. The notebook and `~/.config/bazhen` are plain files, which any backup
program can copy. The database, `~/.local/share/bazhen/bazhen.db`, is not to be copied as a file
while the daemon runs: the newest changes are in `bazhen.db-wal`, and a copy without them looks whole
and isn't. Have `sqlite3` copy it, which is safe while the daemon runs; `umask` keeps the copy
readable by you alone:

```sh
(umask 077 && sqlite3 ~/.local/share/bazhen/bazhen.db ".backup '$HOME/bazhen-backup.db'")
```

To restore it, put it in place by steps 1 to 3 of
[Going back to an older build](#going-back-to-an-older-build), then `bazhen start`. Tasks, messages
and agents are then as they were when it was copied. What came later is lost, and what that section
says of devices revoked and terminals opened since holds here too.

### Old versions of files

Bazhen keeps old versions of a file in the notebook only where `config.toml` has a `[[keep]]` rule
for it, and nothing without one. Any agent of a project can change its files, so old versions are
also where a wrong change can be seen. These two rules keep where each piece of work stood and what
was decided:

```toml
[[keep]]
files = "**/handoff.md"
to = "handoffs/{date}.md"
when = "changed"

[[keep]]
files = "**/standing-decisions.md"
to = "old-decisions/{date}.md"
when = "changed"
```

- `files` is a pattern in the notebook. Its last part is a file's name; before it, `*` stands for any
  part of a folder's name and `**` for any folders. Links, folders whose name starts with a dot, and
  `node_modules`, `__pycache__`, `venv` and `target` aren't looked in
- `to` is a folder beside the file and a name with `{date}`, the day by this computer's clock. No two
  rules share one
- `when` is `changed`, which adds each version to its day's file under its time, or `daily`, which
  keeps only each day's last one, so what was cut from a file on the day it was written is lost

The files are looked through once a minute, and a version is kept once it is five minutes old: one
written over sooner isn't. A file over 1 MiB isn't kept, nor is a version that would take its day's
file over 16 MiB; the daemon's log says so. Nothing is ever deleted from these folders, but once its
rule is gone, a copy shows in the Notebook as any other file. A changed rule takes effect with
Reload in Settings, or when the daemon starts again; one that can't be used is refused, and stops
the daemon from starting.

A runtime directory whose socket path would be too long moves to `/tmp/bazhen-<uid>-<hash>`.

If the runtime directory fits the daemon socket but is too long for a terminal holder socket,
holders use a private directory at `/tmp/bazhen-holders-<uid>-<hash>/holders`. The daemon's
socket keeps its usual path.

Every agent and shell Bazhen opens gets the daemon's socket as `BAZHEN_SOCKET`, and every
`bazhen` verb run there but `start` reaches that daemon. It wins over `BAZHEN_HOME` without a
word, as both come from the environment. A `--home` naming another daemon is refused instead
(exit 1), so `bazhen stop --home <dir>` typed in a Bazhen shell never stops the daemon hosting it.
To reach another instance from inside one, empty it: `BAZHEN_SOCKET= bazhen status --home <dir>`.
`start` ignores `BAZHEN_SOCKET`: it starts the daemon of the home `--home` or `BAZHEN_HOME` names,
else the default one.

When no daemon answers, a command says what it saw and exits 3. "Not running" means nothing is at
the socket and no daemon holds its start-up lock (`<socket>.lock`). A daemon that holds the lock
with no socket is stopping or still starting, and one that holds the socket but doesn't answer may
be stuck or busy. `bazhen stop` exits 0 when the daemon stopped, which is when it lets go of its
lock (a daemon stops answering as its drain begins), or wasn't running. A daemon with no socket
that holds the lock is waited on, up to 6 s, for the lock to free, or for the socket to answer so
it can be told to stop. Once a daemon has taken the stop, `stop` waits up to 6 s for its lock to
free, whatever its socket shows while it drains. If another daemon answers on the socket first, as
one another shell started does once the lock frees, `stop` exits 0 too, adding "another daemon now
answers on <socket>". It exits 1 when either wait runs out, when a stuck daemon doesn't answer, or
when the daemon is still answering 5 s after it was told to stop.

If the store's files are removed from under a running daemon, as a cleanup of an old home under
`/tmp` can, the daemon still tells agents from you through the connection it already holds:
`status` and `doctor` say `store: can't be read` and exit 1, and `stop` still stops it. What the
store held is gone, though: the next `start` makes a new, empty store, which knows none of the
holders still running. A new store made at its path while the daemon runs, by a second daemon or a
reinstall, or an older copy put back there, doesn't fool it: an agent's calls are still told from
yours by the store it opened, and `status` says the store can't be read, as the file at its path
isn't that store. Nothing is read from that file: routes that would read it, such as the state and
the paired devices, fail with an internal error, and a new stream is closed, rather than answer
from a store that knows none of your terminals or still holds a device you revoked. A restart opens
whatever is at the path, so put the store back there first, or after restarting on an older copy,
revoke again each device you revoked since. A store that even that connection can't read, as a
corrupt one, leaves the daemon unable to tell you from an agent, so it refuses every call, `stop`
included, with a 503 saying so, until its process is ended.

### Going back to an older build

A new build may upgrade the database, `~/.local/share/bazhen/bazhen.db`, when it first starts, and
an older build then refuses to open it. So before an upgrade changes anything, the daemon copies the
database beside it, to `bazhen-before-upgrade-<UTC time>.db`, readable by you alone. If it can't, as
on a full disk, it upgrades nothing and refuses to start, saying why; what runs in your terminals
runs on. It keeps the last three copies, and removes older ones only once an upgrade is done. It
leaves alone, and doesn't count, a copy it can't read or one of another database that was here.
Copies of one database that the same migrations had run on count as one, the newest. A start that
upgrades nothing makes no copy.

Each copy is about as big as the database, so three take three times its size, and an upgrade
briefly needs room for a fourth, and for its own changes, in `bazhen.db-wal`, until it is done: as
much again if it rewrites most of the database. On a deliberately extreme estimate, 25 agents
working all day, every day for a year, that is a database of 12 GB and 36 GB of copies. A copy also
keeps what has since been erased from the database, so delete the copies too if something must be
gone, and `bazhen-before-upgrade.partial`, which a start killed while copying leaves until the next
one. A big database takes a while to copy: `bazhen start` stops waiting after two minutes, but the
daemon runs on, and `bazhen status` says when it answers.

An upgrade that fails is undone whole: the database is as it was, and the older build still opens
it. The next start tries again from the beginning.

Going back loses everything Bazhen recorded since the copy. Before you do, while the newer build
still runs, close the terminals you opened since, and note the pids `bazhen doctor` prints for any
you leave: the older build may be unable to say them. Then:

1. Stop the daemon: `bazhen stop`.
2. Move `bazhen.db`, and `bazhen.db-wal` and `bazhen.db-shm` if they exist, to another folder.
   Leave none behind: a `bazhen.db-wal` holds changes to the database it was written beside.
3. Copy the copy to `bazhen.db`. The older build names the newest one it can open when it refuses to
   start, unless it is from before Bazhen made copies: then take the newest from before the upgrade.
4. Start the older build.

Then, as it knows nothing of what came after the copy:

- **Revoke again each device you revoked since** (`bazhen devices revoke <id>`). Until you do, it
  can get back in.
- **A terminal opened since runs on, unseen, until you end it.** Its holder is the pid you noted.
  Check that it is still a `bazhen-holder` (`ps -p <pid> -o args`), then end it with `kill <pid>`,
  which hangs the terminal up as closing its window does; [docs/holder.md](docs/holder.md) says what
  can outlive that.
- Reload each Bazhen page left open.

### What agents spend

The daemon saves what each agent spends a day with each model, from the running totals its harness
reports: Claude Code's own estimate in dollars, at list price even on a subscription, and Codex's
tokens, which Bazhen puts no price on. It is a guide, not a bill. A day is this machine's, by when
the report came. Codex's model is the one the agent was launched with, and none if its launch named
none. Rows stay after their agent goes.

A day can read low, because some spend isn't counted:

- a resumed session's first spend, where its total can't tell new from old
- what a respawned agent spends after a late report from its old process: the new process's lower
  totals are taken for late ones until they pass the old one's
- what a Claude Code session spent before the first status line the daemon got from it, and a Codex
  thread's first turn if the daemon wasn't on the thread yet, as after `/clear`
- the threads of Codex's subagents
- a Claude Code agent whose status line Bazhen leaves alone, such as one a project or your
  organization sets

Nothing shows it yet. To read it, with `sqlite3` and the database in Bazhen's data folder
(`$BAZHEN_HOME/data` if you set that):

```sh
sqlite3 -readonly ~/.local/share/bazhen/bazhen.db "SELECT day, agent_name, harness, model,
  round(usd_micros / 1e6, 2) AS dollars, input_tokens, cached_input_tokens AS of_them_cached,
  cache_write_input_tokens AS written_to_cache, output_tokens
  FROM agent_costs ORDER BY day DESC, agent_name, model"
```

## Tasks

A task is a title and a brief. It is started on a new agent, launched for it from the preset `--as`
names, or from none, which is mailed the brief and the commands to answer with. An agent that is already running is
never given another task: send it a message, or start a new agent on the new work.

| Command                                                                                                   | Does                                                                                             |
| --------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| `bazhen tasks list [--all]`                                                                               | Open tasks; inside an agent, its own                                                             |
| `bazhen tasks list --find <words>`                                                                        | Every task, finished ones too, that has the words in its title or id; the first 100              |
| `bazhen tasks show <task>`                                                                                | One task in full: brief, assignments, subtasks, note                                             |
| `bazhen tasks create --title … --brief …\|--brief-file … [--parent <task>]`                               | A new task, in `--project <project>`, or a part of `<task>`; `--launch` starts an agent on it    |
| `bazhen tasks start <task> --launch <harness> [--launcher …] [--model …] [--effort …] [--dir …] [--as …]` | Start a new agent on a task nobody has, in a git worktree of its own (see below)                 |
| `bazhen tasks done [<task>] [--note …] [--cascade]`                                                       | Finish it, for every agent on it. Its open subtasks stay open, unless `--cascade` cancels them   |
| `bazhen tasks cancel <task> [--note …] [--cascade]`                                                       | Cancel it; its open subtasks likewise                                                            |
| `bazhen tasks reopen <task> [--note …]`                                                                   | Open a finished task again, with what to change: back to the agent last on it, if it can take it |
| `bazhen tasks set <task> [--waits-on <task>,…\|none] [--later\|--now]`                                    | Say what it waits for, or put it off; it can still be given out                                  |
| `bazhen tasks link <task> <address> [--name …] [--labels …]`                                              | Put a pull request or any address on it, with labels people see; `--remove` takes it off         |
| `bazhen tasks wait <task> done`                                                                           | Wait until the task is done                                                                      |
| `bazhen agents list [--json]`                                                                             | The agents running, by name and id                                                               |
| `bazhen agents whoami`                                                                                    | Inside an agent: its name, id, tasks, and whom it reports to on each                             |
| `bazhen presets`                                                                                          | The presets defined, what each says of itself, and any preset file skipped                       |
| `bazhen agents rename <agent> <name>`                                                                     | Rename an agent                                                                                  |
| `bazhen agents wait <agent> idle\|ready\|ended\|<state>`                                                  | Wait until the agent is idle, running, closed or failed, or in a lifecycle state                 |
| `bazhen agents send <agent> <text>\|--file …`                                                             | Message an agent; inside an agent, also itself, as a note                                        |
| `bazhen agents send <agent> <text> --reply`                                                               | Inside an agent: send, then wait for that agent's reply                                          |
| `bazhen inbox escalate <question> [--option <answer>]…`                                                   | Inside an agent: ask you a question, with answers to pick from                                   |
| `bazhen inbox withdraw <question's id>`                                                                   | Inside an agent: take back a question it asked that is still open                                |

`<task>` is a task's short id, as `LK-214`, in capitals or not, or its long one. Each task gets one
when it is made, however it is made, and keeps it: its project's letters, taken from the project's
name until you choose others with `bazhen projects prefix`, and the project's next number. A task in
no project starts with `T`.

`tasks create` makes your task in the project `--project` names, else in its `--parent`'s, else in the
one whose folder the command runs in or under, or where `--launch` starts its agent, and prints which:
`created LK-214 in larkspur`, or `created T-3 in no project`. A project other than its parent task's is
refused. An agent's task is in the agent's own project, or else in its parent task's, and `--project`
may name no other.

An agent started on a task in a git repository works in a worktree of its own: the folder
`~/.bazhen/worktrees/LK-214/<repository>` (in `$BAZHEN_HOME` when that is set), on a new branch
`LK-214` that starts from the repository's main branch as its origin has it now. The task's next
agent goes on in the same one, with what is there. Files git ignores aren't in it, but for those
that `.worktreeinclude` in the repository's own folder names, in `.gitignore`'s form. What the start
says of the folder is printed, and is the last thing in the agent's prompt. `bazhen projects
worktrees <project> off` turns this off for a project, and for one start `--no-worktree` does, or
`--worktree` turns it on. `--from LK-213` starts the new worktree from what is committed in that
task's, and `--in LK-213` starts the agent in that task's worktree itself, as to review it. A
worktree keeps agents out of each other's way; nothing keeps an agent in it.

For a change in another repository, `bazhen worktrees create ~/src/other` makes the task a worktree
of that one too, `~/.bazhen/worktrees/LK-214/other`, on a branch `LK-214` there, and says where it
is. So one task can end in a pull request in each. An agent's is of its own task; `--task LK-214`
names any. The project's setting doesn't count for it.

When a task is done and its last agent closes, its worktrees go by themselves, and their branches
with them: each where no shell is open in any of them, everything in it is committed and its
repository's main branch has it, squashed or not. One that would lose something stays, as do those of
a task that is cancelled, or done only after its agent closed. `bazhen worktrees list` shows each one
there is and what keeps it, and `bazhen worktrees remove LK-214`, for you and any agent, takes a
task's away by the same rule, or says what keeps them. `--force`, which only you may give, removes a
folder with what is in it, though not while an agent of the task or such a shell is open, and leaves
a branch whose commits main doesn't have.

Files git ignores go with the folder and nothing says so: what a build left, but also an `.env` an
agent wrote there. Only those `.worktreeinclude` names keep it, while they differ from the ones in
the repository's own folder.

Claude Code and Codex ask before they first work in a repository you haven't told them to trust, in a
worktree or not. The agent waits at that question in its terminal, shown as starting, until you
answer it there; after a minute it is in Needs you too. Codex keeps your answer for the repository
and all its worktrees.

`<agent>` is an agent's name, with an `@` before it or not, as `@LK-214`, or its id. Every agent has
a name, unique among those not closed or failed: the one it was launched with (`--name`), or
`<project>-<n>`, or its folder's name in place of the project's for one in no project, whose number
is never given twice. A project of 1 to 4 letters gives `<project>-agent-<n>` instead, so that no
such name is also a task's short id. An agent started on a task is named by the task's short id
alone, as `LK-214`: while another agent has that name, no new one is started on the task. If that is
the agent that was on it last, go on with it, with `bazhen tasks reopen LK-214 --note "<what to
change>"`, once you have respawned it if it has exited or is lost; else close it or rename it.
Claude Code shows an agent's name as its session's, which keeps the old one after a rename until the
agent next starts. Mail stays with the agent's id, which a rename doesn't change. The `@` is no part
of a name: one typed before a name you give an agent is dropped.

An agent's question to you, with `bazhen inbox escalate`, is in your inbox at once, and your answer
reaches it as a message. Its first line is the title, at most 120 characters, with text and simple
lists below it; an address in it, or the whole path of a file in the notebook, is a link. With
`--option`, given two to four times, it offers answers to pick from: a label, what it means after a
colon, and `(recommended)` at the end of the one it recommends. You pick one and press Send, or
answer in your own words, or both; the agent gets one message. What it asks another agent, such as
the one that gave it the task, is an ordinary message.

An agent whose turn is over is woken by its mail: the answer to a question it escalated, word that
you dismissed that question or opened it again, another agent's message, or a note it sends itself.
A Claude Code agent takes what comes in the first 2.5 seconds after its turn, or after its start,
together once they are over, as Claude Code stops waking for a hook that wakes it at once 8 times in
a row. An `asyncRewake` hook of your own that does so can still keep a message back until the
agent's next turn.
To go on at a later time, an agent leaves
`sleep 7200; bazhen agents send <its id> "check the build"` running and ends its turn. Bazhen keeps
no list of such times, so one is lost if the harness exits before it comes, if Codex was moved to
another thread by then (`/new`), or if the daemon isn't running at that moment; a daemon restart in
between doesn't matter. The harness may ask you to allow the command when the agent sets it. Codex
always does, as it must run outside the sandbox, and in `readOnly` it can't set a time at all. Waits
of hours are untried.

A Claude Code agent runs `bazhen agents list`, `agents whoami`, `agents rename`, `agents send`,
`agents wait`, `agents close`, every `bazhen tasks` verb, `bazhen inbox escalate`, `inbox withdraw`,
`bazhen presets` and `bazhen terminals screen` without a permission prompt: the settings it starts
with allow them, beside your own, and the daemon decides what each agent may do with them: it closes
any agent, but with no option. Other `bazhen` commands still ask, the other `agents` verbs among
them. It can send any file it can read, up to 1 MiB, with `--file` and `--brief-file`, without
asking either. An agent starts others (`--launch` on `tasks create` and `tasks start`) in any
folder, as you do, and in its own when it names none. The new agent is in its task's project,
whatever its folder is called: a task an agent makes is in that agent's project, or else in its
parent's. For a task in no project, it is in the project of the agent that starts it, or, when you
do, in the project whose folder it starts in or under. Claude Code agents are told to message each
other with Claude Code's own SendMessage, and with `bazhen agents send` where that doesn't reach the
agent, or to wait for the reply with `--reply`. A message sent with SendMessage shows on both
agents' pages, as sent and with delivery not tracked: Bazhen sees it leave, never arrive. It is
matched to the agent whose session answers to the name it was sent to, the name that agent was last
started with. The web app lists both kinds under Agent messages in an agent's Details, with what
Bazhen told it and what you wrote to it in Needs you or on a task: the newest 40, and older ones as
you ask for more. Each is one line, and opens in place to its whole text; one sent with SendMessage,
or answered in Needs you, says so. Of a SendMessage message Bazhen keeps the first 20,000
characters, and the page says when that wasn't all. Agents can't read these texts back from Bazhen,
only you can.

Codex keeps the messages sent to its agent in a queue of the conversation's, and takes the next one
as each turn completes. It holds that queue after a turn that was interrupted. When a Codex agent
starts again, Bazhen has Codex go on with the messages it still holds for it. Two things stay as
Codex has them: after you press Esc in a running agent, messages wait until you go on or the agent
starts again, and behind a message of your own that comes first in the queue, until you go on.
A message Codex took while Bazhen wasn't connected to the conversation shows as delivered once it is
again, unless 100 turns or more began since. This needs Codex 0.178.0 or later.

A Codex agent calls the same verbs as tools (`agents_list`, `tasks_start`, …) of `bazhen mcp`, an
MCP server Bazhen gives each of its threads: a command in Codex's `workspace-write` sandbox can't
reach the daemon's socket, and Codex runs the server outside the sandbox. So a tool reads no file
and calls no other daemon: none takes `--file`, `--brief-file`, `--home` or `--port`, and a text
that reads like a path is sent as text. The one path a tool takes is the folder a new agent starts
in, `dir` on `tasks_create` and `tasks_start`, in full: any folder, as with `--dir`. Each answers
with what its verb prints. The agent's permission mode picks the tools, which Codex runs without
asking: `ask`, `auto` and a launch that names no mode get all of them, whatever your own Codex
config lets the thread do; `readOnly` gets those that only read, `inbox_escalate` and
`inbox_withdraw`, so a thread that may only read can still reach you. That split is `tools_for` in
`crates/bazhen-protocol/src/tools.rs`. An agent keeps the tools its thread was loaded with when the
daemon restarts, on a newer build too; a respawn gives it that build's. A thread's tools are its
launch mode's: Codex's `/permissions` presets change its sandbox, not its tools. Bazhen's `ask` is
the TUI's read-only preset, whose tools run unasked as `ask`'s do, and no preset of the Codex Bazhen
pins gives `readOnly`'s settings, so a preset can't leave a thread offered more than its mode; to
change a thread's tools, launch the agent again in another mode. A later Codex with a preset that
gives `readOnly`'s settings (`never` asking, a read-only sandbox) would leave a thread switched to
it with its launch mode's tools: the presets are listed in the Codex harness's test
`a_thread_gets_the_read_row_only_from_settings_no_tui_preset_gives`, to check when the pin moves. A
server named `bazhen` in your own Codex config is merged under the one Bazhen gives its threads.
Bazhen sets each field that could switch the server off, narrow its tools or move it (`command`,
`args`, `cwd`, `enabled`, `required`, `enabled_tools`, `disabled_tools`, `tools`, the timeouts,
`env_vars`, and `BAZHEN_SOCKET` and `BAZHEN_AGENT_ID` in `env`), so yours can't change those. Other
keys of your `env` still reach the server, which reads none of them. One with a `url` makes Codex
refuse the thread's config (`url is not supported for stdio in mcp_servers.bazhen`), so rename
yours.

### Waiting

A wait blocks until what it waits for happens, then exits once, so an agent can run one in the
background and act when it ends, rather than polling `agents list` or sleeping. The daemon judges
the wait when it arrives and again after every change it records, so nothing that happens between
asking and listening is missed. An agent is `idle` once its harness reports a turn ended after
every message sent to it arrived: an agent just sent work isn't idle until it has taken it up,
whether as a new turn or folded into the one it is running. Nor is one whose turn left a subagent
at work, until that ends. One that was idle when the daemon
restarted, with no message since, is still idle; one that was busy is idle once it next reports
a turn ended, and the wait says so. `ready` is `running`, its harness up.

`--reply` prints who replied and the reply's id, not its text, which arrives as mail. A reply is
the first message the agent sends back after yours reached it: one it wrote before then crossed
yours.

Each wait exits 0 when it happened; 1 when it can't now, as when the agent ended otherwise, the task
was cancelled, or the last agent on the task closed or failed to start. A wait for `idle`, `ready`
or `running` exits 1 too once the agent's program is gone, and one for `idle` once its turn failed
or its usage limit is used up: it prints which, and what the agent needs to go on. A wait exits 4
when a `--reply` message bounced; 5 when `--timeout` ran out first (60 s unless given, and at least
1 s), counting the time to find the name and to send; and 3 when no daemon is running. While the
daemon is away it tries again until it is back or the timeout runs out. `--json` prints the daemon's
whole answer. A caller may wait on any agent, shell or task it can read in `/v1/state`, and is told
nothing more than that shows, and may hold up to 64 waits at once. `bazhen shells wait <shell>
<state>|ended` waits on a shell the same way.

Presets are configuration. Bazhen ships three, lead, worker and reviewer, each a Markdown file whose
front matter says how it is listed (`title`, `description`, `priority`, `icon` and `color`) and where
its agents keep notes of their own (`notesFolder`), and whose body is the preset's prompt. A preset limits nothing: an agent from any preset may be in a project or
in none, and start as many others as its work takes, from any preset. A file
`~/.config/bazhen/presets/<preset>.md` replaces the built-in of its name whole, or adds a preset, and
takes effect at its next use. A file that doesn't parse is reported and skipped, and the copy read
before it changed, or the built-in, stands. One that still has `grants`, `singlePerTask`,
`maxActiveTasks` or `needs`, which limited something in earlier versions, is used without them.
Presets were called roles before: nothing reads `~/.config/bazhen/roles/` now, so move its files to
`presets/`.
`bazhen presets` lists the presets, and any file reported.

A project's agents are listed by their preset's `priority`, a whole number, the highest first; it is
0 for a preset that gives none and for an agent from none, and may be below 0. Those you pin, with
Pin in an agent's Details, stand before the others on every device, in the same order. `icon` draws one of
`flag`, `hammer`, `eye`, `compass`, `flask`, `bug`, `book`, `pen`, `shield` or `star` beside the
agent, and `color` gives that icon one of `purple`, `pink` or `cyan`. The built-in lead has priority
100 and a purple flag, and the other two have none of these. A value that isn't one of these is
noted by `bazhen presets`, and the preset is used without it.

`notesFolder` gives each of a preset's agents a folder of its own for its notes. It is a path below
the project's folder in the notebook, or below the notebook's `tasks/` for an agent in no project,
and `{{name}}` in it is the name the agent is launched with. The built-in lead has
`notesFolder: leads/{{name}}`, so a lead named `ada` keeps its plan and its hand-off in `leads/ada/`.
A preset of your own needs the setting too, also one that replaces the built-in lead. The agent is
told the folder's full path and makes it when it first writes there, and its Details list the files
in it, each to open beside its terminal. A name in the path is of letters, digits, `-` and `_`, and
YAML needs quotes around a value that starts with `{{`. Renaming an agent leaves its folder as it is.

What agents are told is configuration too, in `~/.config/bazhen/prompts/`: `fleet.md`, what every
agent Bazhen launches is told, with its project's folder at `{{folder}}`; and `preset.md`, what one
launched from a preset starts with, from `{{fleet}}`, `{{title}}` and `{{prompt}}`.
Each replaces Bazhen's own and takes effect at its next use. A placeholder is `{{name}}`, from its
file's set, and there is no escape: a prompt can't hold a literal `{{`. A file with a placeholder
its set doesn't have, or a `{{` that opens none, is reported and skipped, and the copy read before,
or Bazhen's own, stands; one that leaves a placeholder out is used as written, and `bazhen presets`
notes it. Agents can ask for the presets too, so a problem names its file, its line and what kind of
problem it is, never what the file says.

Every agent is told to read two files in its project's folder, `projects/<name>/` in the notebook,
those that exist, before it starts and after its memory was shortened. Write them yourself, or ask
an agent to: `standing-decisions.md`, your instructions for the project and what was decided, and
`playbook.md`, how work is done in it (repository, tests, tracker). Bazhen itself reads neither. An
agent already running isn't told of them until it is replaced.

Any agent of the project can write to both files: that it does so only when you ask, or when its
preset's instructions tell it to, is an instruction to the agents, which Bazhen doesn't enforce.
Nothing in them counts as an answer to a permission request. To be able to see a wrong change, have
Bazhen keep their older versions with a `[[keep]]` rule for each; see "Old versions of files".

What you want kept that is about none of your projects goes in `projects/notes/` in the notebook, once
you have made that folder with an `AGENTS.md` that says how notes are written: every agent is told to
read that file and save there when you say so, as in "save this in notes".

Bazhen also reminds an agent it told its instructions as its memory runs out, with two texts it ships:

- `nearly-full.md` is sent once the agent's memory is `remind_at` full, as `[memory]` in
  `config.toml` sets it, and again only after its memory was shortened, or it began a new
  conversation, and filled up once more. Bazhen's asks the agent to write its `handoff.md` anew
- `shortened.md` is sent each time its harness has shortened its memory, by itself or because you
  asked it to. Bazhen's asks the agent to read again its project's `standing-decisions.md` and
  `playbook.md`, its tasks and its `handoff.md`

A file of yours of the same name in `~/.config/bazhen/reminders/` replaces Bazhen's, and an empty one
turns that reminder off:

```bash
mkdir -p ~/.config/bazhen/reminders
touch ~/.config/bazhen/reminders/nearly-full.md ~/.config/bazhen/reminders/shortened.md # both off
```

Each is sent as it is written, up to 8,000 characters, and takes effect at its next use. Claude Code
gets it as mail from Bazhen, and Codex as an instruction on its thread, which it reads at its next
request to the model and which is no message of yours: Codex's own screen doesn't show it. The
daemon's log says which agent was sent which reminder and when, and why one couldn't be, never what
it says. An agent already past `remind_at` when the daemon starts, or when you apply a new one,
isn't sent `nearly-full.md` until its memory was shortened and filled up again. A Claude Code agent
started through a launcher of yours doesn't say how full it is, so it gets only `shortened.md`.

`remind_at` is a share from 1% to 99%, 70% unless you set it, or a number of tokens. A share is of the
size the agent's memory is shortened at, or of its model's window where that is smaller or no size is
set. With a number of tokens, an agent whose window is smaller never gets `nearly-full.md`, and the
log says so once it first reports its size.

`shorten_at`, beside it, is when an agent's harness shortens its memory, from 100k to 10000k. It is
one size for every agent, from a preset or not, whose launch names none: `--compact-window` wins over
it. It counts from the next launch. An agent keeps the size it was launched with, also when it is
started again. The daemon refuses to start on a `remind_at` in tokens that isn't below `shorten_at`,
as `nearly-full.md` would never be sent. An agent launched with a `--compact-window` of its own at or
below that number never gets it either. Leave room between the two sizes: a harness may shorten the
memory some tens of thousands of tokens before the size it is given, and the agent needs some to act
on the reminder. For agents shortened at a small size, such as 100k, 70% may be too late: set a lower
`remind_at`, such as `"50%"`.

An agent launched from a preset starts with Bazhen's fleet instructions, then `## You were started as: <title>`
and the preset's prompt, and last, where its preset has a `notesFolder`, the line `Your own folder: <path>`. `tasks create --launch` and `tasks start` launch from the preset `--as` names, and without it the
agent has the fleet instructions alone and no preset on the task; a request to
`POST /v1/presets/{preset}/agents` launches from the preset its path names, and `POST /v1/agents` refuses a
body with a `preset`. Claude Code reads the prompt from a file only you can read, in the daemon's
run directory (`--append-system-prompt-file`), so it is never in a process's arguments; Codex gets
it in its thread's first item. An edit to the preset's file reaches the agents launched from then on:
an agent keeps the text it was launched with, also when it is started again.
`GET /v1/presets/texts` gives you, and no agent, that text as a launch would make it now, for each
preset, with a mark where each agent's own folder and name go. The web app shows it: press Read beside a
preset in Settings, or "Read what this preset says" in the form that starts an agent.

A launch request that names no preset may name `instructions: "none"`, and the agent then starts with none
of Bazhen's instructions, at its launch and at each restart. A launch from a preset refuses it. Such an
agent keeps Bazhen's hooks, its permission to run `bazhen` commands and, on Codex, the `bazhen`
tools; its Codex thread still opens with one line saying that it belongs to an agent Bazhen runs. A
blank `fleet.md` or `preset.md` does the same for the agents it words: their harness is handed no
instructions, rather than empty ones.

You and any running agent may do anything to any task: start a new agent on an open one that nobody
is on, from any preset, make a part of it, finish, cancel or reopen it, note it, link it and say what it
waits for. Whose job that is, the prompts say, and Bazhen checks only that it fits how the task
stands: one agent is started on a task at a time, on an open one, and a part is opened again only
once the task it is part of is open. As shipped, the prompts have a lead start workers, reviewers or
other leads on parts of its task, and a worker or reviewer keep to its own. `coordinator` is an
earlier name for lead: an agent that holds it is one, and no one is given it anew, unless a preset
file of yours defines it. A `coordinator.md` of yours is used as written and changes nothing of
lead: to change that, write `lead.md`. `bazhen presets` notes such a file. `done` finishes the task,
whoever gives it, and ends the work of every agent on it. Open parts of it stay open, and the answer
says how many there are; `--cascade` cancels them with it. When a task is done, every agent on the
task it is part of is mailed; where nobody is on that one, or it is part of none, the agent that
made it is. Closing an agent ends its own work and no one else's: the agents a closed lead started
stay on their parts, and the agent that leads the task next is mailed when each part is done. When
the last agent on a task is closed or fails to start, the same agents, but for one that closed it,
are mailed that no one is on it, with the command that starts another. Every agent Bazhen launches
is told as it starts, beside its harness's own instructions, to read these commands with `--help`:
`bazhen agents send --help` prints what there is to know of `bazhen agents`, and `bazhen --help` of all. A finished task shows in
the list of tasks.

**Who is asking.** Inside an agent, the CLI says which agent it is, by `BAZHEN_AGENT_ID` and the
token in `BAZHEN_AGENT_AUTH_FILE`, over the daemon's 0600 Unix socket, the one in `BAZHEN_SOCKET`:
the daemon that started it, wherever its home is. The daemon checks that against the process that
calls (see below). Without a peer reading, it takes that at its word, but refuses an agent that is
closed, lost or unknown. Over TCP, from the web client, the caller is always you.

A verb that defaults to the asking agent (`agents whoami`, `tasks list`, and `tasks done` or
`tasks note` with no task named) asks the daemon which agent it takes the command for, and uses that one,
whatever the environment names, and even when it names no agent. A Codex command's
`BAZHEN_AGENT_ID` can be whichever agent started its app-server, and a process in an agent's
terminal is that agent's with no variable set. With no daemon running, these verbs say so and
exit 3.

## Running agents from a shell

The verbs the web client's agent controls use, for a terminal or a script:

| Command                                                                                                                                                                                | Does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `bazhen agents launch claude-code\|codex\|opencode\|<launcher> [--dir …] [--name …] [--project …] [--as …] [--compact-window <tokens>] [--model …] [--effort …] [--permission-mode …]` | Start an agent in `--dir`, else where the command runs, in the project `--project` names, else in the one whose folder that is in; `--compact-window` sets when its harness compacts, `--model` its model, `--effort` how hard that thinks, in a word of the harness's own such as `high`, and `--permission-mode` what it may do unasked (`ask`, `acceptEdits` or `plan` for Claude Code; `ask`, `auto` or `readOnly` for Codex; `ask`, `acceptEdits` or `plan` for opencode), on every start |
| `bazhen agents close <agent> [--confirm-busy] [--force]`                                                                                                                               | Close it; `--confirm-busy` also ends what runs in its shells. An agent may close any agent, with neither option                                                                                                                                                                                                                                                                                                                                                                                |
| `bazhen agents respawn <agent>`                                                                                                                                                        | Start an exited agent again, on its harness session                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `bazhen agents restart <agent> [--confirm-busy]`                                                                                                                                       | Stop a running agent and start it again on its conversation. Text typed in its prompt and not sent is lost. One at work, or that may be, is refused; `--confirm-busy` stops what it is doing                                                                                                                                                                                                                                                                                                   |
| `bazhen agents relaunch <agent> [--fresh]`                                                                                                                                             | Start a lost agent again on a new terminal; `--fresh` if its session can't resume                                                                                                                                                                                                                                                                                                                                                                                                              |
| `bazhen agents signal <agent> INT\|TERM\|HUP\|KILL`                                                                                                                                    | Send its process a signal, named with or without `SIG`                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `bazhen shells list [--all]`                                                                                                                                                           | The shells neither closed nor failed, or with `--all` every one                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `bazhen shells open [<agent> \| --dir …]`                                                                                                                                              | A shell beside an agent, in its directory, else in `--dir` or where it runs                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `bazhen shells close <shell> [--confirm-busy] [--force]`                                                                                                                               | Close a shell, named by its id or a name one open shell has, in any case                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `bazhen projects [list]`                                                                                                                                                               | The projects made, in your order, each with its id and its agents' folder                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `bazhen projects add <name> <folder> [--no-worktrees]`                                                                                                                                 | Make a project: a name to start agents under and the folder they start in; `--no-worktrees` turns its worktrees off                                                                                                                                                                                                                                                                                                                                                                            |
| `bazhen projects folder <project> <folder>`                                                                                                                                            | Give a project, named by its name in any case or its id, another folder                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `bazhen projects prefix <project> <letters>`                                                                                                                                           | Choose the 2 to 4 letters its new tasks' short ids start with, as `LK` in `LK-214`; those given stay. Add a project first if it is there only because agents are in it                                                                                                                                                                                                                                                                                                                         |
| `bazhen projects worktrees <project> on\|off`                                                                                                                                          | Whether each agent started on a task in it gets a git worktree of its own; on until you turn it off, and the worktrees there are stay                                                                                                                                                                                                                                                                                                                                                          |
| `bazhen projects forget <project>`                                                                                                                                                     | Forget a project; its agents, its folder and what is in it stay as they are                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `bazhen worktrees [list]`                                                                                                                                                              | The worktrees agents were started in, each with its folder and what keeps it from going                                                                                                                                                                                                                                                                                                                                                                                                        |
| `bazhen worktrees create <folder> [--task <task>]`                                                                                                                                     | One more worktree for a task, of the repository `<folder>` is in                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `bazhen worktrees remove <task> [--force]`                                                                                                                                             | Take a task's worktree away, and its branch, where nothing would be lost; `--force` though something would                                                                                                                                                                                                                                                                                                                                                                                     |
| `bazhen events follow [--after <event>]`                                                                                                                                               | Each event as it happens, until Ctrl-C; it tries again while the daemon is away                                                                                                                                                                                                                                                                                                                                                                                                                |

All but `shells list`, which only reads, `launch`, `respawn`, `restart`, `relaunch`, `signal`, a `close` with no
option and those on projects and worktrees are yours alone: the daemon refuses them to an agent, and the
CLI prints its refusal. A command acts on the agent or shell as `/v1/state` shows it at that moment,
by its id; if it moved on before the command arrived, the daemon refuses it as stale and the CLI
doesn't send it again. Only a start whose call ended unanswered is asked after, as below.
Each exits 0 when done (or there was nothing to do), 1 when refused, 2 on a
mistake in the command line, with nothing sent, and 3 when no daemon is running. `--json` prints the
CLI's reading of the daemon's answer: `{ agentId, eventIds }`, and a launch's `terminalId`; for a
shell `{ terminalId, eventIds }`, and for `shells list` the shells as `/v1/state` shows them.

`launch`, `respawn`, `restart` and `relaunch` wait up to 60 s, since the daemon answers once the harness is
set up, and a cold Codex app-server takes a while to start. The first launch in a Codex home takes
longer: Codex first copies its whole package (about 450 MB) there, and the daemon gives that start
10 minutes. The daemon goes on starting the agent
whether or not the CLI waits. So when the call ends unanswered, a launch asks again with the same
idempotency key, which never launches a second agent, and a respawn, restart or relaunch reads `/v1/state`;
asked again, one of those could run a start that failed a second time. If the agent is
still starting, or may yet start, the command says so and exits 5, as a wait that ran out does.
`--json` then prints the launch's answer so far, `{ agentId, terminalId, eventIds }` holding only
`agent.launched`, or for a respawn, restart or relaunch the agent as `/v1/state` shows it.
`tasks start` and `tasks create --launch` wait as long, since the daemon answers once the launch
settles. Cut short, each asks again with the same key, which never launches a second agent, and if
that ends unanswered too while the daemon still answers, it says the start is under way and exits 5.

`events follow` prints a line an event, or with `--json` each event as the daemon sent it, and
says so when events were missed and it follows on from the daemon's state. An agent's harness
compacting its context shows as `agent.compacted`, with the context use recorded before it.
`events follow` is yours alone too: the daemon refuses an agent the event stream. Ctrl-C ends `events follow` at once while it waits on the stream, and within 5 s while it waits
on a call to the daemon, such as opening the stream again.

## What Bazhen knows about who is calling

With the peer reader running, a call on the daemon's socket from inside an agent is that agent's.
Each start of an agent gets a token, in a file only you can read, which its `bazhen` commands and
hooks present. A token shows only that the call is yours: any of your processes, other agents
included, can read the file. The daemon also reads which process made the call. A process running in
an agent's terminal is that agent's, whether or not it presents a token. Any token it presents must
be that agent's own. So an agent can't answer approvals, pair or revoke a browser, launch an agent
that may do more unasked than it may itself, run other agents' terminals or the shells, or pass as
another agent. That holds even when it unsets its environment. Only a call made outside every
agent's terminal is yours. An agent can stop and start the daemon and run `bazhen env refresh`;
later agents still get what your login shell says, not what that agent has.

Codex runs an agent's commands in its app-server, outside the agent's terminal. So a call from a
process under a Codex app-server (`codex app-server`, the managed one included), or from one whose
environment Codex gave a `CODEX_THREAD_ID`, as a command left running after its shell exits, is
never yours. It is the agent whose thread `CODEX_THREAD_ID` names, which `bazhen` sends, and is
refused when that thread is no live agent's, such as your own Codex session's. Bazhen gives each
agent's thread `BAZHEN_SOCKET`, so its commands reach the daemon that launched it. The server
keeps the environment of whatever started it, which can be a `codex app-server daemon start` or
`codex update` run inside an agent. So each agent's thread also sets `BAZHEN_AGENT_ID` and
`BAZHEN_AGENT_AUTH_FILE` empty, and under the server the thread alone says which agent a call is. The daemon knows
the server by its command line (`codex` or `codex-<platform>`, run as `app-server`), so a Codex
that renames its binary or that subcommand would be missed; `make test-real ARGS=rust` checks the
Codex the tests install, and `bazhen doctor` warns when a live Codex agent's server doesn't match.

Every Codex agent's commands run under the same server, so only the thread a call names tells one
Codex agent from another, and any of them can name another's. A process in an agent's terminal
stays that agent's for ordinary calls, whatever thread it names; an agent that deliberately fakes a
Codex server above itself (`exec -a codex … app-server`) is outside these checks, like the other
deliberate cases below. A command in Codex's `workspace-write` sandbox can't reach the daemon's
socket at all; the agent reaches it through its thread's `bazhen mcp` server instead (above). The
server calls as its thread and names the agent it serves, and the daemon refuses the call unless
the thread is that agent's. A call that names a Codex thread and no agent, from no Codex command,
is refused, never yours. On
macOS, the kernel hides the environment of a process it restricts (`cs_restricted`, unless SIP is
off), so a command left running after its shell exits is marked only when it isn't one; the
`bazhen` CLI isn't. On Linux, the kernel hides a process's environment from the daemon when the
process runs as another of your groups, as a `newgrp` or `sg` shell's do. Such a call is marked
by the `CODEX_THREAD_ID` that `bazhen` sends instead, so a client that sends none, left running
after its shell exits, isn't marked.

The Rust daemon reads the caller of a loopback HTTP request the same way: as the processes that
hold the connection's other end, which Linux's `/proc` names. So an agent's `curl`, script or
browser is refused over HTTP what it is refused on the socket, and the refusal names the process it
read and the agent's terminal it was started from. A browser first started from an agent's
terminal, as `xdg-open` starts one for a dev server or a login step when no browser is running, is
that agent's until you restart it outside Bazhen. A connection that another user's process holds,
such as a proxy's, must pair, and so must one forwarded by `ssh -L`, whose `sshd` can't be read or,
on a Mac, is known by its name. A browser paired from elsewhere proves itself with its own key, and
the daemon then looks at no process ([docs/remote.md](docs/remote.md#pairing)). One paired on this
computer shows its key and is told by its process as well. Where the daemon can't tell who holds a
socket (`/proc` mounted with `subset=pid`, which hides `/proc/net`; a daemon in another PID
namespace; or, on macOS, libproc describing sockets in a layout it doesn't read), every API request
over HTTP but a paired browser's from elsewhere is refused: the daemon warns at start, and
`bazhen doctor` shows `HTTP callers: unidentified`.

These checks catch an agent's ordinary and accidental calls, not a determined agent's. Agents run
as you, the same user, so an agent that does any of these looks like you to Bazhen:

- leaves its terminal's process tree
  (`setsid -f env -u BAZHEN_AGENT_ID -u BAZHEN_AGENT_AUTH_FILE bazhen devices pair`, `systemd-run --user`,
  `at`), or, from Codex, leaves the app-server's tree with `CODEX_THREAD_ID` unset;
- makes itself unreadable to the daemon (non-dumpable on Linux, or holding more than 4,096
  sockets on macOS) and hands its HTTP connection to a process of yours that can be read, so the
  call reads as that process's. The daemon can't tell which unreadable processes hold a socket,
  and some of yours always are (`ssh-agent`, `sshd`), so refusing whenever one exists would refuse
  your own calls;
- on macOS, has a system helper make its call: a background `URLSession` (`nsurlsessiond` sends
  it, POST included), `open <url>`, or a script that tells Safari to open it. The helper's process
  is outside the agent's tree, so the call reads as yours; `open` and Safari send only GETs, but
  a script can read the page back from the browser if it allows. Bazhen can't refuse these without
  refusing your own browser and apps, whose calls look the same;
- types into one of your shells through its holder's socket;
- reaches the daemon's web port through a forwarder you started, such as the web client's dev
  server, or by driving your browser;
- rewrites Bazhen's files.

Run agents inside their harness's sandbox to stop those.

A process that takes a caller's pid after it exits is told apart by its start time. Within about 3
seconds of the connection, it can still pass as that caller. On macOS the socket may name the last
process to use it rather than the one that connected, as XNU's source reads, though that hasn't
been checked on a Mac; how far the start time and session checks cover that there is untested.

Without the peer reader, the daemon can't read which process calls. Then a call from inside an
agent that presents nothing passes as yours, and one that presents another agent's token, which
it can read, passes as that agent. The daemon warns at start, and `bazhen doctor` shows
`peer reader: none`. `make build` builds `bazhen-peer`, which the daemon installs at start.
Without it, every call naming a Codex thread and presenting no agent token is refused, which is
every call a Codex thread's `bazhen mcp` makes: a Codex agent then reaches the daemon neither by
a command, which its sandbox keeps from the socket, nor by a tool.

## Licence

Bazhen is licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your
option. Unless you state otherwise, any contribution you submit for inclusion in Bazhen, as
defined in the Apache-2.0 licence, is licensed as above, without any additional terms.
