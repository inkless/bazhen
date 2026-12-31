# Tasks

A task is a title and a brief, given to an agent started for it:

```sh
bazhen tasks create --title "Fix the login test" --brief "It fails one time in five. Find out why." \
  --launch claude-code --as worker
```

This prints the task's short id, such as `LK-214`. From then on:

```sh
bazhen tasks show LK-214       # the brief, who is on it, its parts, its folder
bazhen tasks wait LK-214 done  # waits until it is done
bazhen tasks reopen LK-214 --note "Also run it on macOS."
```

`create` without `--launch` only writes the task down: `bazhen tasks start LK-214 --launch claude-code`
starts an agent on it later. `--launch` takes `claude-code`, `codex`, `opencode` or the name of a
[launcher](configuration.md#launchers) of yours.

While it is open:

```sh
bazhen tasks set LK-214 --waits-on LK-213  # what it waits for, for you to see: it holds nothing back
bazhen tasks set LK-214 --later            # put off, until --now or an agent is started on it
bazhen tasks note LK-214 "Waits for CI."   # one line on how it stands, shown beside its agent
bazhen tasks cancel LK-214                 # not wanted any more; reopen brings it back
```

A script reads them with `bazhen tasks list --all --json` and `bazhen tasks show LK-214 --json`:
[what each prints](command-line.md#what-a-script-can-read).

`bazhen tasks --help` has every command and option. You and any running agent may do each of them to any
task. Who should is for the [presets](presets.md) to say: as shipped, a lead starts workers, reviewers or
other leads on parts of its task, and those keep to their own.

## One agent, one task

- A task is started on a new agent, named after it: `LK-214`. An agent already running is never given
  another task: send it a message, or start a new agent.
- One agent is started on a task at a time. While another agent has its name, no new one is started. If
  that is the agent that was last on the task, go on with it: respawn it if it has exited, then
  `bazhen tasks reopen`. Otherwise close or rename it.
- Without `--as`, the agent starts from no [preset](presets.md).

## Projects and ids

A project is a name and the folder its agents start in:

```sh
bazhen projects add larkspur ~/src/larkspur
bazhen projects folder larkspur ~/work/larkspur  # after you moved it
bazhen projects forget larkspur                  # off the list; its agents and its files stay
```

A task belongs to a project, or to none. `create` takes the one `--project` names, else the one of its
`--parent`, else the one whose folder the command runs in or `--launch` starts its agent in. It prints
which: `created LK-214 in larkspur`. An agent's task is in the agent's own project, or else in its parent
task's.

The letters come from the project's name until you choose others with
`bazhen projects prefix larkspur LK`. A task in no project starts with `T`. Ids are read in capitals or
not.

## Where its agent starts

In the folder `--dir` names. Without it:

- in the folder the command runs in, if that is in the project's folder or in a git worktree of its
  repository, or if the task is in no project. When an agent starts another, its own folder counts
- otherwise in the project's folder. The command then says so

## A worktree for each task

An agent started on a task in a git repository gets a git worktree of its own, so agents stay out of each
other's way. Nothing keeps an agent in it, though.

- It is `~/.bazhen/worktrees/LK-214/<repository>` (in `$BAZHEN_HOME` when that is set), on a new branch
  `LK-214` ([or as you name it](#what-its-branch-is-called)), from the repository's main branch as its
  origin has it now, or, with no origin, from the commit checked out there.
- The task's next agent goes on in the same one.
- **Files git ignores aren't in it,** but for those that `.worktreeinclude`, in the repository's own
  folder, names in `.gitignore`'s form.
- **To do without,** use `--no-worktree` for one start, or `bazhen projects worktrees <project> off`.
- **To review a task,** `--in LK-213` starts the agent in that task's worktree. `--from LK-213` starts a
  new worktree from what is committed there.
- **For a change in a second repository,** `bazhen worktrees create ~/src/other` gives the task a worktree
  there too, so one task can end in a pull request in each.

### What its branch is called

As the task, unless [`config.toml`](configuration.md#every-setting) says otherwise for every repository on
this computer:

```toml
[worktrees]
branch = "me/{task}-{slug}" # me/LK-214-fix-the-holders-restart
```

- **`{task}`** is the task's id, and has to be there, so no two tasks want one branch. The worktree's folder
  is always called by the id alone.
- **`{slug}`** is the task's title in small letters, digits and dashes, cut at a word after at most 40. It is
  left out for a title without a letter from a to z or a digit.
- **It counts for new worktrees,** once you reload `config.toml`. One that is there keeps its branch, whatever
  the setting or the task's title says later.
- **A branch in the way stops the start,** before anything is made: one of the same name, or one called `me`,
  as git then can't make `me/…`.
- **Bazhen notes the branch in the repository,** as the ref `refs/bazhen/made/LK-214`, so that it later
  finds the branch it made and deletes no other; `git push --mirror` sends that ref along with every other.

### When they go

Once a task is done and its last agent closes, its worktrees and their branches go by themselves. Each one
stays that would lose something: where a shell is open in one, something isn't committed, or main doesn't
have its commits, squashed or not. So do those of a task that was cancelled, or done only after its agent
closed.

`bazhen worktrees list` says what keeps each. In a repository, or a worktree of one, it lists only that
repository's and says how many others there are; `--all` lists every one. `bazhen worktrees remove LK-214` takes a task's away by the
same rule. `--force`, which only you may give, removes a folder with what is in it.

**Files git ignores go with the folder, and nothing says so:** what a build left, but also an `.env` an
agent wrote there. Only those `.worktreeinclude` names keep it, while they differ from the ones in the
repository's own folder.

## Parts, and who is told

`--parent LK-214` makes a task a part of another.

- `done` finishes a task for every agent on it. Its open parts stay open, unless `--cascade` cancels them.
  A part can be opened again only once the task it is part of is open.
- When a part is done, every agent on the task it is part of gets a message. Where nobody is on that one,
  or it is part of none, the agent that made it does. You aren't told.
- When the last agent on a task closes or fails to start, the same agents are told that no one is on it.
- Closing an agent ends its own work and no one else's: the agents a closed lead started stay on their
  parts. A turn a Codex agent left with `/new` while it ran goes on to its end.

## Its folder and its links

Each task has a folder in the [notebook](notebook.md) for its plan and notes, which the app shows
beside the agent. `bazhen tasks show` prints its path.

`bazhen tasks link LK-214 https://github.com/you/repo/pull/7 --labels "in review:accent"` puts an address
on it. A script can [keep the labels up to date](plugins.md#how-links-stand).
A task has up to 50 links, and a link up to 10 labels. The link last added, or whose name or labels
last changed, comes first; a task's row and the details beside a terminal show the first 5. The row
shows 3 labels of each, on a phone 1; the details show 3 lines of them, and the rest at a press of "+7".
