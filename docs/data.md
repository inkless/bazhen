# Where Bazhen keeps data

| What                                            | Where, on Linux and macOS                                     |
| ----------------------------------------------- | ------------------------------------------------------------- |
| Settings, presets, prompts and skills           | `~/.config/bazhen`                                            |
| The database: agents, tasks, messages           | `~/.local/share/bazhen/bazhen.db`                             |
| The notebook: what agents write for their tasks | `~/.local/share/bazhen/notebook`                              |
| Git worktrees of tasks                          | `~/.bazhen/worktrees`                                         |
| The daemon's socket                             | `$XDG_RUNTIME_DIR/bazhen` on Linux, `$TMPDIR/bazhen` on macOS |

Bazhen follows XDG, so your `XDG_*` variables move these. `BAZHEN_HOME` puts everything in one folder, as a
second Bazhen beside the first. `BAZHEN_NOTEBOOK` moves the notebook alone.

One Bazhen runs on a data folder at a time. It holds a lock there, `bazhen.lock`, for as long as it runs. A
second start on that folder, also through a link or with its socket elsewhere, refuses and changes nothing in
it. Where the first answers, it prints the command that stops it. The lock ends with its process, so nothing is
left to clean up after a crash. Don't remove or replace `bazhen.lock` while Bazhen runs. A program that copies
or reads the folder isn't held up by it.

Where the socket's path would be too long, the folder is `/tmp/bazhen-<uid>-<hash>`, and for terminals'
sockets alone `/tmp/bazhen-holders-<uid>-<hash>/holders`.

To copy it all, or go back to an earlier state, see [Updating and backing up](upgrades.md).

## The notebook's files

The notebook is plain files, which you can open and change with any program. An agent may read and write
in its project's folder there.

```text
notebook/
  projects/larkspur/
    standing-decisions.md, playbook.md   what you tell every agent of the project
    tasks/LK-214/                        plan.md, handoff.md and what else the task's agent writes
  tasks/T-3/                           a task in no project
```

A task's folder is made when an agent is first given it. One in no project moves to a project once an
agent of that project takes the task. How to read all this in the app, and keep old versions of a file:
[The Notebook](notebook.md).

## What agents spend

Bazhen saves what each agent spends a day with each model: for Claude Code its own estimate in dollars, at
list price even on a subscription, and for Codex tokens, without a price. It is a guide, not a bill.
`bazhen spending` shows it by day, project and agent. An agent is "not known" where it worked and its
harness never said what it spent, as opencode doesn't, nor a Claude Code agent started through a launcher.

For more, as each model, read the database (in `$BAZHEN_HOME/data` if you set that):

```sh
sqlite3 -readonly ~/.local/share/bazhen/bazhen.db "SELECT day, agent_name, harness, model,
  round(usd_micros / 1e6, 2) AS dollars, input_tokens, cached_input_tokens AS of_them_cached,
  cache_write_input_tokens AS written_to_cache, output_tokens
  FROM agent_costs ORDER BY day DESC, agent_name, model"
```

A cost's project is that of its agent, so removing an agent from the database loses the project of what it
spent. A day is this computer's, by when the report came. Codex's model is the one the agent was launched with, if
its launch named one. A day can read low, as this isn't counted:

- a resumed session's first spend, where its total can't tell new from old
- what a respawned agent spends after a late report from its old process, until the new total passes the
  old one
- what a Claude Code session spent before Bazhen first heard from it, and a Codex thread's first turn if
  Bazhen wasn't on the thread yet, as after `/clear`
- the threads of Codex's subagents
- a Claude Code agent whose status line your project or organization sets
