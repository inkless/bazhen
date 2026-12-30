# Bazhen

Run many coding agents at once on your own computer, and see in one place which of them needs you.

- **Each agent keeps its own screen.** Claude Code, Codex and opencode run in real terminals, as they
  do without Bazhen. Read along, or type to them.
- **One list, Needs you,** holds every permission request, question and failed turn, from all agents.
- **Agents hand work to each other.** Give one a task, and it can split it, start others on the parts
  and hear when each is done. In a git repository, each task gets a worktree of its own.
- **The Notebook** keeps the plans, notes and pages your agents write, to read and search in one place,
  from any device.
- **They keep working** when you close the page, and when Bazhen itself restarts.

Homepage: <https://bazhen.dev/>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/agent-dark.webp">
  <img src="docs/media/agent-light.webp" alt="Bazhen on a computer: at the left the five agents of a project, three of them waiting for you; beside them a Claude Code agent's screen, which shows a change it made and asks to run a command.">
</picture>

## What you need

- macOS or Linux
- At least one of these, installed and signed in: Claude Code, Codex (0.178 or later, by npm, Homebrew
  or [its own installer](docs/harnesses.md#codex)), opencode (2.6 or a later 2)
- To build Bazhen: git, make, a C compiler, [Node.js](https://nodejs.org) 26 or newer, pnpm 12
  (`npm install -g pnpm@12`), and Rust through [rustup](https://rustup.rs)

## Install and start

See the [releases](https://github.com/inkless/bazhen/releases), or build Bazhen from its source:

```sh
git clone https://github.com/inkless/bazhen.git
cd bazhen
make build
mkdir -p ~/.local/bin
ln -s "$PWD/target/release/bazhen" ~/.local/bin/bazhen
bazhen start
```

The first build takes a few minutes. `~/.local/bin` has to be on your `PATH`. Link to the program,
as above, and don't copy it: it finds the rest of Bazhen from where it is.

Then open the address it prints, <http://127.0.0.1:6226> as a rule, and enter the code that `bazhen devices pair` prints: each browser
asks for one once. Or run `make desktop-app` for [a window of its own](docs/desktop-app.md), which
never asks. If something looks wrong, `bazhen doctor` says what.

**To update**, run this in the same folder. Your agents and shells run on meanwhile:

```sh
git pull
make build
bazhen restart
```

### On a computer without a screen

```sh
bazhen service install
```

Bazhen then starts with the computer, also when nobody logs in (Linux with systemd). It asks before it
changes a setting of your account. Open it from your own computer with the desktop app, or over ssh:
[Bazhen on another computer](docs/remote.md).

The service keeps the port, the folders and the other settings that `BAZHEN_…` variables give it at the
install. To change one, run the install again with the new value: it says what it changes, and checks
your settings before it restarts Bazhen.

After a restart of the computer, relaunch the agents that show as lost: each goes on in its
conversation.

## Your first agent

On the page, press **Start an agent**, choose a folder and Claude Code, Codex or opencode, and press
**Start**. Its terminal opens; type what you want done. (In a folder that is new to it, Claude Code
or Codex first asks there whether you trust it.) Make a **project** when you want to keep the agents
and tasks of one piece of work together.

The same from a shell, in the folder the agent should work in:

```sh
bazhen agents launch claude-code
```

Or give a new agent a task. It works in a git worktree of its own, on a new branch, so your own
files stay as they are:

```sh
bazhen tasks create --launch claude-code \
  --title "Fix the login test" \
  --brief "It fails about one time in five. Find out why, and mend it."
```

`bazhen --help` lists every command.

## Who can reach it

- Bazhen listens on your own computer only. To open it from a phone or another computer, see
  [Other devices](docs/other-devices.md). Never put it on the public internet: whoever gets in can do
  anything you can.
- Agents run as you, with your files and sign-ins. Bazhen keeps an agent from answering its own
  permission requests, but it isn't a sandbox: [what it checks, and what gets past
  it](docs/who-is-calling.md).
- An installed Bazhen asks GitHub once a day whether there is a newer one. GitHub sees your internet
  address and the time, and nothing else of yours. [Settings turns it off](docs/configuration.md#updates).

## Read more

| To…                                            | Read                                                                                     |
| ---------------------------------------------- | ---------------------------------------------------------------------------------------- |
| answer what agents ask                         | [Needs you](docs/needs-you.md)                                                           |
| read what agents write                         | [The Notebook](docs/notebook.md)                                                         |
| copy, paste and scroll in an agent's terminal  | [Terminals](docs/terminals.md)                                                           |
| change settings, keys or what agents are told  | [Configuration](docs/configuration.md), [Keys](docs/keys.md), [Presets](docs/presets.md) |
| get an alert on your phone, or labels on links | [Plugins](docs/plugins.md)                                                               |
| have agents work on tasks, and with each other | [Tasks](docs/tasks.md), [Messages](docs/messages.md)                                     |
| use Bazhen from a script                       | [Command line](docs/command-line.md)                                                     |
| find your data, back it up, go back to a build | [Data](docs/data.md), [Updating and backing up](docs/upgrades.md)                        |

[All pages](docs/README.md). `bazhen docs` lists them in a terminal and prints those of your version;
for the few it marks it gives the address on GitHub.

## Contributing

[docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) says how to set up, test and find your way in the code.
To report a security problem, see [SECURITY.md](SECURITY.md).

## Licence

Bazhen is licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your
option. Unless you state otherwise, any contribution you submit for inclusion in Bazhen, as
defined in the Apache-2.0 licence, is licensed as above, without any additional terms.
