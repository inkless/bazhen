# Presets, and what agents are told

A preset is a text an agent starts with, such as "you do one task and report when done". Bazhen ships
three: lead, worker and reviewer.

```sh
bazhen agents launch claude-code --as reviewer
bazhen presets  # lists them, and any file of yours that can't be used
```

A preset limits nothing: any agent may do what any other may. Without one, an agent is one of these:

- **Standard:** told how to work with your other agents, nothing more. It gets
  [what every agent is told](#what-every-agent-is-told). The app's form begins with it, and a start from a
  shell without `--as` is one.
- **Minimal:** [a few words](#minimal-agents) about Bazhen, nothing more. It is started in the app's form.

An agent's Details say which it is. To read a text, press **Read** beside it in Settings: its page says
which file changes it.

None of Bazhen's presets names a model: `--model` does at the start, or
[`config.toml` for every start](configuration.md#the-model-new-agents-start-on).

## Write your own

Put a file in `~/.config/bazhen/presets/`. `tester.md` adds a preset; `worker.md` replaces Bazhen's whole.
`bazhen docs presets/worker.md` prints Bazhen's, to begin from.

```markdown
---
title: Tester
description: Tries a change by hand and says what breaks.
icon: flask
color: cyan
priority: 10
notesFolder: tests/{{name}}
---

You try a change as its user would. You change no code…
```

| Setting       | What it does                                                                                         |
| ------------- | ---------------------------------------------------------------------------------------------------- |
| `icon`        | `flag`, `hammer`, `eye`, `compass`, `flask`, `bug`, `book`, `pen`, `shield` or `star`                |
| `color`       | `purple`, `pink` or `cyan`, for the icon                                                             |
| `priority`    | A project's agents are listed by it, highest first; 0 unless given. Agents you pin stand before them |
| `notesFolder` | Gives each agent a folder of its own for notes                                                       |

With all projects shown, the agents you pin stand in a section above every project, in the projects'
order and then by `priority`.

A `notesFolder` is below the project's folder in the [notebook](notebook.md), or below its
`tasks/` for an agent in no project. `{{name}}` is the name the agent is launched with, so Bazhen's lead,
with `leads/{{name}}`, keeps its notes in `leads/ada/` when it is named `ada`. Names in the path are of
letters, digits, `-` and `_`, and YAML needs quotes around a value that starts with `{{`. The agent makes
the folder when it first writes there, and its Details list the files. Renaming the agent leaves the
folder as it is. A preset that replaces Bazhen's lead needs the setting too.

Any agent can have such a folder, with a preset or without:

```sh
bazhen agents notes ada notes/printer-setup  # a project, then a folder in it
bazhen agents notes ada                     # shows it
bazhen agents notes ada --none              # back to its preset's, or to none
```

The agent's Details have the same under Notes: Set or Change, where an empty field is `--none`. It takes
the place of the one its preset names. No file is moved, and the agent is told. You can ask an agent to
set its own. The folder may be in any project, but not in its `tasks/`. One outside the agent's
own project is written with the permissions the agent has: nothing is added for it. An agent on another
computer can't have one.

A changed file counts for agents launched from then on. A running agent keeps its text, also when it is
started again, and is then told the folder set on it too, unless it is a Minimal one. A file that can't be
read is reported and skipped, and the last good text, or Bazhen's, stands.

## A text for some tasks only

A preset is told whole to each agent started from it. What an agent needs only now and then, such as how
you write a release note, is better one of your [skills](skills.md): the agent sees its name and what it
is for, and reads the rest when a task calls for it.

## What every agent is told

Before the preset's text comes Bazhen's own: how to use `bazhen`, whom to ask, how to hand over.

**To add words of your own,** write them in `~/.config/bazhen/AGENTS.md`, as plain text of at most 64 KiB:

```markdown
Write to me in German. Never push to a main branch.
```

Agents started from then on are told it last, after their preset, exactly as you wrote it. Minimal agents
are too. `bazhen presets` says if the file can't be used.

**To change Bazhen's text,** write these in `~/.config/bazhen/prompts/`. `bazhen.md` replaces Bazhen's text;
`AGENTS.md` is added after it.

| File            | Says                                   | Can use                                 |
| --------------- | -------------------------------------- | --------------------------------------- |
| `bazhen.md`     | what every agent but Minimal is told   | `{{folder}}`, its project's folder      |
| `preset.md`     | how an agent with a preset starts      | `{{bazhen}}`, `{{title}}`, `{{prompt}}` |
| `minimal.md`    | what a Minimal agent is told           | nothing                                 |
| `agent-mail.md` | how another agent's message reaches it | `{{sender}}`, `{{from}}`, `{{message}}` |

Each replaces Bazhen's own at its next use. `bazhen docs prompts/bazhen.md` prints Bazhen's, to begin from.
A text can't hold any other `{{`: such a file is skipped, and `bazhen presets` says why. A blank file has
agents start with no instructions of Bazhen's, only with your `AGENTS.md`.

`agent-mail.md` counts for every agent, a Minimal one too, and has to hold `{{sender}}` and `{{message}}`:
without them, or blank, it is skipped. `{{from}}` is whom to answer, as `bazhen agents send` takes it.

Agents can ask for presets too, so a problem names the file, the line and the kind of mistake, never what
the file says.

### Minimal agents

A Minimal agent is for a quick question, or work that has nothing to do with Bazhen. It is told in four
sentences that it runs in Bazhen, that `bazhen` reaches the other agents and prints these docs, to use it
when asked, and never to leave a question for you only in its text. Your `AGENTS.md` comes after them. It
gets no reminders as its memory runs out. To have it told only your `AGENTS.md`, make `prompts/minimal.md` a
blank file.

## Instructions for one project

Every agent but a Minimal one is told to read two files in its project's folder in the notebook, `projects/<name>/`, before
it starts and after its memory was shortened:

- `standing-decisions.md`: your instructions, and what was decided
- `playbook.md`: how work is done there, such as the repository, the tests and the tracker

Write them yourself, or ask an agent to. Bazhen reads neither. An agent already running isn't told of
them. Agents are told to change them only when you ask or their preset says so, but nothing enforces
that. To see a wrong change, [keep old versions](notebook.md#old-versions-of-files). Nothing in them counts as
an answer to a permission request.

For example, in `standing-decisions.md`:

```markdown
- 2026-03-02: Prices are shown with tax.
- 2026-03-09: No new dependency without asking me.
```

and in `playbook.md`:

```markdown
- Run `make test` before you call a change done.
- A lead keeps at most three agents at work.
- A worker needn't wait for a yes on its plan, unless the change touches the database.
```

Bazhen's own texts leave such choices to you: how many agents a lead keeps at work, for one, is in none of
them. What holds for all your projects goes in [`AGENTS.md`](#what-every-agent-is-told).

For what belongs to no project, make the folder `projects/notes/` in the notebook, with an `AGENTS.md` that
says how notes are written, and tell every agent of it in your own `~/.config/bazhen/AGENTS.md`:

```markdown
When I say "save this in notes", it goes in ~/.local/share/bazhen/notebook/projects/notes: read AGENTS.md there first.
```

## When an agent's memory runs out

A harness shortens an agent's memory when it is full, and what only the agent remembered may be lost. So
Bazhen sends two reminders:

- **nearly full:** write your `handoff.md` anew. Sent once the memory is `remind_at` full, and again only
  after it was shortened and filled up once more
- **shortened:** read your project's files, your tasks and your `handoff.md` again

```toml
[memory]
remind_at = "80%" # optional: 1% to 99% of what shorten_at says, or tokens as "260k"
shorten_at = "400k" # 100k to 10000k; the harness's own size unless set
```

`shorten_at` counts for agents launched from then on; `--compact-window` at a launch wins over it. Leave
room between the two sizes: a harness may shorten some tens of thousands of tokens early, and the agent
needs some to act on the reminder.

Unless set, `remind_at` comes at 80%, and earlier where the memory is under 300k so that 60,000 tokens
remain, but never before it is half full. For example, if the harness shortens at 400k, the reminder comes
at 320k even when the model's window is a million.

- A share is of `shorten_at`, or of the model's window where that is smaller. With no size set, it is of
  the size the harness shortens at by itself where that is known, and else of the window. Claude Code says
  it from version 2.1.336 on: near 400k on its current models, though their window is a million.
- A `remind_at` in tokens must be below `shorten_at`, or the daemon doesn't start. An agent whose window or
  own `--compact-window` is at or below it never gets the first reminder.
- An agent already past `remind_at` when the daemon starts, or when you apply a new one, gets the first
  reminder only after its memory was shortened and filled up again.
- For a Claude Code agent started through a launcher, Bazhen reads how full it is from the end of its
  conversation's file, at the end of each tool call and turn. With no `shorten_at`, it takes 400k for the
  models Claude Code shortens there. For any other model a share has nothing to be of, so the agent gets
  only the second reminder: set `shorten_at`, or a `remind_at` in tokens. If you gave Claude Code another
  size yourself, set the same `shorten_at`, or the first reminder comes at the wrong time.
- Claude Code may write an answer to that file just after the turn's end. Then the size is one
  answer old, and after a first turn without a tool call there is none until the next turn ends.

Opencode decides when to shorten the conversation. Both `shorten_at` and `--compact-window` have
no effect on it. A share, the default and the percentage in Details all use the model's full context
window. On a window of a million tokens the default reminder comes at 800k. The count is from
the last measured assistant step since the conversation was shortened. It includes input, cached
tokens read and written, output and reasoning. Bazhen sends the second reminder when it sees a new completed
summary in the session's last 16 messages. It may miss one during a restart or a long disconnection.

**To change a text,** write `nearly-full.md` or `shortened.md` in `~/.config/bazhen/reminders/`, up to
8,000 characters. An empty file turns that reminder off. Claude Code and opencode get reminders as
messages from Bazhen. Codex gets an instruction, which its own screen doesn't show. The daemon's log
says who was sent which.
