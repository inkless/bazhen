# Where Bazhen keeps data

| What                                            | Where, on Linux and macOS                                     |
| ----------------------------------------------- | ------------------------------------------------------------- |
| Settings, presets and prompts                   | `~/.config/bazhen`                                            |
| The database: agents, tasks, messages           | `~/.local/share/bazhen/bazhen.db`                             |
| The notebook: what agents write for their tasks | `~/.local/share/bazhen/notebook`                              |
| Git worktrees of tasks                          | `~/.bazhen/worktrees`                                         |
| The daemon's socket                             | `$XDG_RUNTIME_DIR/bazhen` on Linux, `$TMPDIR/bazhen` on macOS |

Bazhen follows XDG, so your `XDG_*` variables move these. `BAZHEN_HOME` puts everything in one folder, as a
second Bazhen beside the first. `BAZHEN_NOTEBOOK` moves the notebook alone.

Where the socket's path would be too long, the folder is `/tmp/bazhen-<uid>-<hash>`, and for terminals'
sockets alone `/tmp/bazhen-holders-<uid>-<hash>/holders`.

To copy it all, or go back to an earlier state, see [Updating and backing up](upgrades.md).

## The notebook

Plain files, in a folder for each project and task:

```text
notebook/
  projects/larkspur/                   an agent may read and write in its project's folder
    standing-decisions.md, playbook.md   what you tell every agent of the project
    tasks/LK-214/                        plan.md, handoff.md and what else the task's agent writes
  tasks/T-3/                           a task in no project
```

A task's folder is made when an agent is first given it. One in no project moves to a project once an
agent of that project takes the task.

In the app, **Notebook** shows what was written last, or the folders, and the five pages you opened last on
any device (Clear forgets those). Its search looks for every word in the names of tasks, folders and
files, and inside `.md`, `.txt` and web pages. It reads the files each time, for 3 seconds at most, and
says how many it didn't get to.

Folders that tools fill, `node_modules`, `__pycache__`, `venv` and `target`, and names that start with a
dot are left out. A link to a file in one of the four still opens it.

## Old versions of files

Any agent of a project can change its files. To be able to see a wrong change, have Bazhen keep old
versions. It keeps none unless `config.toml` says so:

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

- `files` is a pattern in the notebook. Its last part is a file's name. Before it, `*` stands for any part
  of a folder's name, and `**` for any folders.
- `to` is a folder beside the file, and a name with `{date}`, the day by this computer's clock. No two rules
  share one.
- `when` is `changed`, which adds each version to its day's file, or `daily`, which keeps only each day's
  last one: what was cut on the day it was written is then lost.

Bazhen looks once a minute, and keeps a version once it is five minutes old, so one written over sooner is
lost. It doesn't keep a file over 1 MiB, or a version that would take its day's file over 16 MiB; the log
says so. Links and the folders named above aren't looked in. Nothing is ever deleted from these folders.
Once a rule is gone, its copies show in the Notebook as any other file.

## What agents spend

Bazhen saves what each agent spends a day with each model: for Claude Code its own estimate in dollars, at
list price even on a subscription, and for Codex tokens, without a price. It is a guide, not a bill.
Nothing in the app shows it yet. To read it (in `$BAZHEN_HOME/data` if you set that):

```sh
sqlite3 -readonly ~/.local/share/bazhen/bazhen.db "SELECT day, agent_name, harness, model,
  round(usd_micros / 1e6, 2) AS dollars, input_tokens, cached_input_tokens AS of_them_cached,
  cache_write_input_tokens AS written_to_cache, output_tokens
  FROM agent_costs ORDER BY day DESC, agent_name, model"
```

A day is this computer's, by when the report came. Codex's model is the one the agent was launched with, if
its launch named one. A day can read low, as this isn't counted:

- a resumed session's first spend, where its total can't tell new from old
- what a respawned agent spends after a late report from its old process, until the new total passes the
  old one
- what a Claude Code session spent before Bazhen first heard from it, and a Codex thread's first turn if
  Bazhen wasn't on the thread yet, as after `/clear`
- the threads of Codex's subagents
- a Claude Code agent whose status line your project or organization sets
