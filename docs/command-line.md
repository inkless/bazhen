# Bazhen from a script

Everything the page does with agents, shells and tasks, `bazhen` does from a terminal:

```sh
bazhen agents launch claude-code --dir ~/src/web --name ada --model opus
bazhen agents send ada "Run the tests and fix what fails."
bazhen agents wait ada idle --timeout 3600 && bazhen agents close ada
```

`bazhen --help` lists every command, and `bazhen agents --help` those for agents, with what each option
does. This page is for what a script has to know beside that.

## Exit codes

| Code | Means                                                    |
| ---- | -------------------------------------------------------- |
| 0    | Done, or there was nothing to do; a wait ended as asked  |
| 1    | Refused; or what a wait waits for can't happen any more  |
| 2    | A mistake in the command; nothing was sent               |
| 3    | No daemon answers                                        |
| 4    | A message bounced                                        |
| 5    | Time ran out: a wait, or an agent that is still starting |
| 6    | `update --yes`: an open terminal would be lost           |

`--json` prints the answer as JSON: `{ agentId, eventIds }` for a command on an agent, with `terminalId` for
a launch, and `{ terminalId, eventIds }` for one on a shell. Four commands that only read print
[an answer made for a script](#what-a-script-can-read).

A command acts on the agent as it is at that moment. If it moved on before the command arrived, the daemon
refuses it as stale, and the CLI doesn't send it again.

## What a script can read

```sh
bazhen tasks list --all --json
bazhen tasks show LK-214 --json
bazhen agents list --json
bazhen projects list --json
bazhen inbox list --json
```

Each prints one object with the fields here, all of them each time: `null` or `[]` where there is nothing.
More may come, so leave alone what you don't know.

**`tasks list`**: `tasks`, the open ones. Inside an agent they are its own, unless you give `--all`. Each has:

| Field    | What it is                                                                       |
| -------- | -------------------------------------------------------------------------------- |
| `id`     | As every command takes it: `LK-214`, or a long id for a task without a short one |
| `title`  | Its title                                                                        |
| `agents` | The agents on it now, each with its `id`, as in `agents list`, and its `name`    |

The letters of an `id` are those its project had when the task was made, and stay when the project gets
others. `tasks show` says for certain which project a task is in.

**`tasks show`**: the task's `id`, `title` and `agents`, as above, and:

| Field     | What it is                                                                 |
| --------- | -------------------------------------------------------------------------- |
| `project` | Its project's name, `null` for none                                        |
| `state`   | `open`, `done` or `cancelled`                                              |
| `parts`   | The tasks that are part of it, each with its `id`, `title` and `state`     |
| `links`   | The links on it, each with its `address`, but not what a script says of it |

**`agents list`**: `agents`, those that are open. Each has:

| Field      | What it is                                                                             |
| ---------- | -------------------------------------------------------------------------------------- |
| `id`       | Its id, which stays when it is renamed                                                 |
| `name`     | Its name                                                                               |
| `project`  | Its project's name, `null` for none                                                    |
| `state`    | How its program is: `starting`, `running`, `exited`, `lost`, `closing` or `unknown`    |
| `activity` | What it last said it is doing, such as `working`, `idle` or `limited`; `null` at first |
| `tasks`    | The tasks it is on, each with its `id`                                                 |

The list omits labels. In the daemon's full agent snapshot, `labels.preset` names the preset
the agent started with, if any. With `--on <computer>`, each has its `id` and `name` alone.

**`projects list`**: `projectCount`, how many there are, and `projects`, of which one
answer holds at most 500. Each has:

| Field    | What it is                                                                   |
| -------- | ---------------------------------------------------------------------------- |
| `name`   | Its name                                                                     |
| `folder` | The folder its agents start in                                               |
| `prefix` | The letters its new tasks' ids start with, as `LK`; `null` before it has any |

**`inbox list`**: what is open in Needs you. No agent can run it, as the list is yours; your own scripts can,
and those of your [plugins](plugins.md). It has `needsYou`, the address of Needs you in a browser on this
computer, `null` where there is none; `openCount`, how many are open; and `open`, the first 50. Each has:

| Field      | What it is                                                                                     |
| ---------- | ---------------------------------------------------------------------------------------------- |
| `agent`    | The agent it is from, with its `id` and `name`; `null` for a notice of Bazhen's own            |
| `project`  | That agent's project, `null` for none                                                          |
| `kind`     | What it is, such as `escalation`, a question asked with `bazhen inbox escalate`, or `approval` |
| `question` | The question, or what else the card says; only the start of a long one                         |
| `since`    | When it came, as `2026-07-01T04:25:00.000Z`                                                    |

Titles, names, folders, addresses and questions are words that people and agents chose. Show them, but don't run them
or take them for what Bazhen says.

## The docs, without a browser

`bazhen docs` lists these pages and the texts Bazhen gives its agents, all of its own version, and
`bazhen docs presets` prints one. It needs no running daemon and no network. A page the list marks
"on GitHub" isn't in the program: its address is printed instead. An agent can read them too, so you can
ask one to change a setting or a preset for you.

## Putting Bazhen in place

`bazhen install`, run from wherever a Bazhen was unpacked, copies it into `~/.local/share/bazhen-versions`
and links `~/.local/bin/bazhen` to it, so that your terminals find the command. `--no-command` leaves the link
out, and a `bazhen` of another kind that is there already stays. The version from before is kept beside the
new one. It needs no password, downloads nothing and stops nothing: its last line says how to start the new
one. Run it again to mend an install whose files are missing or were changed.

## A plugin to begin from

`bazhen plugins example` writes an example [plugin](plugins.md) into your plugins, or into those of the Bazhen
that `--home` or `BAZHEN_HOME` names: `github-links` for GitHub's pull requests, or `jira-links` for Jira's
tickets. It needs no running daemon, and exits 1 if something of that name is there.

## Your skills

`bazhen skills` lists your [skills](skills.md), what is wrong with one that can't be used, and any harness
that doesn't take them. `bazhen skills <name>` prints one, and exits 1 if there is none of that name.
`bazhen skills example question-plan` writes one to begin from into your skills, or into those of the
Bazhen that `--home` or `BAZHEN_HOME` names. It needs no running daemon, and exits 1 if something of that
name is there.

## Waiting

A wait blocks until what it waits for happens, then exits once. Run one in the background rather than ask
again and again. Nothing that happens between asking and waiting is missed.

- **`idle`**: the agent ended a turn after every message sent to it arrived, and left no subagent at work.
  An agent you just sent work isn't idle until it has taken it up. The wait exits 1 if its turn failed or
  its usage limit is used up, and says what it needs to go on.
- **`ready`**: its harness is up. **`ended`**: it closed or failed.
- **The time** is 60 s unless `--timeout` says otherwise. While the daemon is away, the wait tries again.
- **`--reply`** on a message waits for the first message the agent sends back after yours reached it. It
  prints who replied, not the text, which arrives as a message.
- After a restart of the daemon, an agent that was idle and got no message since is still idle. One that
  was busy is idle once it next reports a turn ended.

One caller can hold 64 waits at once. `bazhen tasks wait` and `bazhen shells wait` work the same way.

`bazhen events follow` prints every event as it happens, and says when some were missed. Only you can run
it, not an agent.

## Starting an agent takes a while

`agents launch`, `respawn`, `restart`, `relaunch`, `tasks start` and `tasks create --launch` wait up to
60 s for the harness. The first launch in a Codex home can take up to 10 minutes. The agent goes on
starting whether or not the command waits: it then exits 5. Asked again after an answer was lost, a launch
never starts a second agent.

## An agent or a shell that stopped or hangs

`bazhen agents` and `bazhen shells` list what is open, an agent with how it is. Then:

- **`exited`**: its program ended, because you quit it or it crashed. `bazhen agents respawn ada` starts it
  again, and it goes on in its conversation.
- **`lost`**: its terminal is gone, as after the computer restarted. `bazhen agents relaunch ada` does the
  same in a new terminal. If the old conversation can't be resumed, `--fresh` begins a new one.
- **It runs but hangs**: nothing moves in `bazhen terminals screen ada`, and it takes no key and no message.
  `bazhen agents signal ada TERM` ends its program, then respawn it. Try `KILL` only where `TERM` did
  nothing.
- **It runs, and should start anew**, as to take up a new version of Claude Code:
  `bazhen agents restart ada`. Text typed in its prompt and not sent is lost.

`bazhen agents rename ada grace` gives one another name, as when a new agent should have the old one.

`bazhen shells open ada` opens a shell beside an agent, and `bazhen shells open --dir ~/src/web` one by
itself. `bazhen shells close <shell>` closes it; while a program runs in it, only with `--confirm-busy`.

## What only you can do

An agent may launch, close, respawn, restart, relaunch and signal other agents, list shells, and make
and change projects and worktrees. It may not open or close shells, run `bazhen install` or
`bazhen update`, use `--force` or `--confirm-busy` when closing, follow events, or see with `bazhen spending`
what agents spend. [How Bazhen tells an agent from you](who-is-calling.md).

## Which Bazhen a command reaches

Every agent and shell has the socket of its own Bazhen in `BAZHEN_SOCKET`, and every command there but
`start` goes to it. It wins over `BAZHEN_HOME`. A `--home` that names another is refused, so
`bazhen stop --home <dir>` in a Bazhen shell never stops the one that hosts it. To reach another from
inside one:

```sh
BAZHEN_SOCKET= bazhen status --home <dir>
```

`start` starts the one that `--home` or `BAZHEN_HOME` names, else the usual one.

If another Bazhen already uses that one's data folder, `start` refuses and exits 1. The other may have its
socket elsewhere, as under another `XDG_RUNTIME_DIR`, where a plain `bazhen stop` doesn't look. So where the
other answers, `start` prints the command that stops it:

```sh
BAZHEN_SOCKET='/run/user/1000/bazhen/bazhen.sock' bazhen stop
```

## When no daemon answers

A command says what it saw and exits 3. "Not running" means that nothing is at the socket and no daemon
holds its lock, `<socket>.lock`. One that holds the lock without a socket is starting or stopping; one that
has the socket and doesn't answer may be stuck or busy.

`bazhen stop` exits 0 once the daemon has let go of its lock, or wasn't running. It waits up to 6 s for
that, and exits 1 when the time runs out or a stuck daemon doesn't answer. If another daemon was started
meanwhile, it says so and exits 0. Where [the service](service.md) is about to
start a crashed Bazhen again, it waits up to 20 s for that one and stops it. It exits 1 and stops nothing
where the service's file was deleted by hand, as agents and shells would end too.

**If Bazhen's files are deleted while it runs,** as by a cleanup of an old home under `/tmp`, `status` and
`doctor` say `store: can't be read` and exit 1. `stop` still works, and the daemon still tells agents from
you. What the store held is gone: the next start makes a new, empty one, which knows none of the terminals
still running. The same is said when another database was put in its place, and nothing is read from that
one. A restart opens whatever is there, so put the right one back first. If it is an older copy, revoke
again each device you revoked since. A store so damaged that the daemon can't tell you from an agent has
it refuse every call, `stop` too, until its process is ended.

## Updating

`bazhen update` looks for a newer Bazhen, gets it, and asks before it restarts Bazhen. Agents and shells run
on. `--yes` answers the question. Only a person can run it, not an agent.

What it does goes by who installed Bazhen:

| Installed by                                             | `bazhen update`                                                                                                                   |
| -------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `bazhen install`, or the desktop app                     | downloads the release from GitHub with `curl`, checks it against the release's checksums, and puts it beside the version you have |
| Homebrew, npm or Cargo                                   | shows their command and runs it, then restarts Bazhen                                                                             |
| nobody, as in a build from source or an unpacked archive | says what to do instead                                                                                                           |

Before anything stops, the new version's own program is asked whether it can start with your settings, open
the database, and go on with each open terminal. If not, it says so and nothing changes. Where terminals
would be lost it names them and asks once more. `--yes` doesn't answer that: it then changes nothing and
exits 6. If the new version changes the database, it says so, and how big that is: it makes a copy first.
That needs twice as much free room on the disk, and without it nothing is stopped. After your yes it looks
again, and asks once more if something changed while the question waited.

**If the new version doesn't start, the old one runs again.** If the new one had changed the database
already, the copy from before is put back, and the changed one stays beside it. `update` names that file.
It never ends a process by force: a new version that neither answers nor ends is waited for. After two
minutes `update` says so and leaves the rest to itself, and `bazhen status` says how it ended. If that way
back was cut short, as by a power cut, the next `bazhen update` offers to finish it before anything else.

As with a restart, it finishes by itself once the stop has begun, also if the terminal closes. If Bazhen
doesn't run, the new version is put in place and nothing is started. If you have several homes with one
install, only the Bazhen of this terminal is restarted; the others take the new version up at their own next
restart. If another version is installed than runs, as after `brew upgrade` by hand, `update` offers the
restart into that first.

## Going back

`bazhen rollback` starts the version you had before the last update. Agents and shells run on. It is for a
Bazhen that `bazhen install`, `bazhen update` or the desktop app put there; for any other it says what to do.
Only a person can run it, not an agent. There is one version to go back to: after it, `bazhen update` gets
you the newer one again.

If the older version can open the database, nothing is lost, and it asks only whether to restart. `--yes`
answers that.

**If the newer version changed the database, the copy from before the update takes its place, and what
Bazhen recorded since is lost.** It first says what that is, and `--yes` doesn't answer the question:

- tasks made since, by name, and how many agents, messages and paired devices. Your notebook stays as it is,
  and no new task gets the number of a lost one.
- agents and shells opened or restarted since. It closes them before it goes back, with what runs in them. An
  agent takes the shells beside it along, also older ones, which are named under it. Run it in another
  terminal than one of these.

It looks again after your yes, and asks once more if there are more tasks, devices or terminals by then. Agents
work until Bazhen is stopped, so it looks a last time after that. If one more terminal was opened, it starts the
newer version again and names it; run `bazhen rollback` again. A task made in those seconds is lost too, and
named at the end.

What you took away since stays so: a device you revoked, a plugin you stopped, the approver or the daily look
you switched off, a project's worktrees, a computer you turned messages off for. What you allowed since is
gone; allow it again. A plugin you confirmed anew since with other files is stopped, as neither its old nor
its new files hold.

If Bazhen doesn't run, nothing can be closed. The older version then ends each agent opened since as it
starts, and leaves shells alone, which run on where it can't see them. It names all of them with their pids
before it asks. Run `bazhen start` first if the newer version still starts.

The newer database stays beside the one in use, and it names the file. If the older version doesn't start, it
says so. `bazhen update` then brings the newer version back, but not what it had recorded: how to have that
too is in [upgrades.md](upgrades.md#have-the-newer-database-again). If the older one can't have its database,
the newer one is started again. If it was cut short, as by a power cut, run `bazhen rollback` again: it
finishes, or begins anew.

Two homes (`BAZHEN_HOME`) on one install go back together, each at its next start, but only the one you ran it
for gets its copy of the database. If the newer version changed the other's too, that one then can't start until
`bazhen update` brings the newer version again, for both.

## Restarting

`bazhen restart` stops the Bazhen that runs and starts it again, with the home, the port and the settings of
its own that it was started with, `HOME` among them, whatever the terminal has. Agents and shells run on. If
no Bazhen runs, it starts one.

It stops nothing, says why and exits 1 where

- there is a mistake in your config.toml, or a file of the installed version is missing,
- the installed version can't open the database, or go on with a terminal that is open,
- another copy of Bazhen runs than the one you typed,
- the terminal names another home than the one that runs, by `--home`, `BAZHEN_HOME` or a `HOME` of its own,
  so that another data folder would be meant. It names both folders and says what to type for either,
- [the service](service.md) of this Bazhen would start it on another data folder.

A Bazhen built before the command was there can't be restarted by it: it says so. That once, run
`bazhen stop`, then `bazhen start`.

Once the stop has begun it finishes by itself, also if the terminal closes or the ssh connection drops. Only
where the system ends all that a login started, as systemd does with `KillUserProcesses=yes`, it may end in
between: `bazhen start` then starts Bazhen. A Bazhen that takes over a minute to stop isn't followed by a new
one, and `restart` says what to type.
