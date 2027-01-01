# Skills

A skill is a text of yours that an agent reads when a task calls for it: how you write a release note,
how a report is laid out, how to question you about a plan. An agent sees only each skill's name and what
it is for until it needs one, so a skill costs little while nobody uses it.

Your skills are in `~/.config/bazhen/skills`, or in `$BAZHEN_HOME/config/skills` with `BAZHEN_HOME` set.
Bazhen gives them to agents of Claude Code, Codex and opencode as that program's own skills. It comes with
none, and where you have none, nothing is given to an agent.

## Write one

Each skill is a folder with a `SKILL.md` in it.
This one is `~/.config/bazhen/skills/release-note/SKILL.md`:

    ---
    name: release-note
    description: Write a release note. Use when a version is about to go out.
    ---

    Read what changed since the last version. Write a line for each change a user would notice, the most
    useful first. Leave out what only the code's authors would see.

- `name` is the name of its folder: at most 64 lowercase letters, digits and single `-` between them.
  It can't be `example` or `list`, which are words of the command.
- `description` says what it is for and when to use it, in at most 1,024 characters. Put it in quotes if
  it has a colon in it. The agent chooses by it, but for Codex, which shows its model the name alone: so
  give a skill a name that says what it is for.
- The text after it is what the agent reads. The file may be 64 KiB; keep it far shorter, and put the
  rest in files beside it that it names, such as a template or a script. An agent finds those in the same
  folder. Whether it may read or run one is up to its permissions, as for any file.

Other keys of the front matter stay as they are, for the program that knows them. The folder may be a link
to one elsewhere.

To begin from one, run `bazhen skills example question-plan`. It writes a skill that has an agent question
you about a plan into your skills, never over one that is there. You can read it first, with
the command `bazhen docs skills/question-plan`. An agent runs `bazhen skills example` only when you ask for
it, as every agent gets the skill from then on.

## See them

Run `bazhen skills` to list your skills, and `bazhen skills release-note` to print one with the folder it
is in.
Agents may run both without asking. A skill that can't be used is listed as skipped, with the line and what
is wrong there. It is left out for all agents and stops nothing else.

Settings in the app lists the same under **Skills**. Press **Read** beside one to see its text.

## Who gets them, and when

Every agent Bazhen starts gets them, but a Minimal one and one that works on another computer.

- **A skill you change**: an agent reads the new text the next time it uses the skill.
- **One you add or remove**: agents get the list as it is when they start, or are started again. A running
  agent of Claude Code or opencode keeps its list until then.
- **Codex** keeps with a conversation whether it has skills at all. One from before your first skill never
  gets any: start a new agent.
- **After an agent's memory was shortened** it still has the list. A Codex agent has to read the text of
  a skill it was using again; the others keep it.

In Claude Code and opencode a skill is called `bazhen:release-note`, so it never takes the place of one
that you or a project gave the program itself.

## Where they aren't taken

An agent whose program doesn't take your skills starts all the same, without them. Settings
says which program and why, and so does `bazhen skills`.

- **Claude Code** may be set by an organization to load no plugin folders, with `disableSideloadFlags`.
  Bazhen asks it once, before the first agent that would get a skill.
- **Claude Code** may have the plugin turned off, with `"enabledPlugins": { "bazhen@inline": false }` in its
  settings. That turns off Bazhen's plugin for agents started through a launcher too, and with it the
  hooks that tell Bazhen how such an agent is doing.
- **Codex** of an older version may not know the setting. One with `plugins = false` under `[features]` in
  its `config.toml` reads none, and `bazhen skills` can't tell: Codex takes the folder and says nothing.
- **opencode** takes them from `OPENCODE_CONFIG_CONTENT`. If you set that yourself, Bazhen adds to it; if
  what you set isn't plain JSON, or its `skills` isn't a list, Bazhen leaves it alone and the agent starts
  without your skills. `bazhen skills` doesn't show this one.

Bazhen keeps a folder of links to your skills in its state folder, `~/.local/state/bazhen/skills`, for these
programs to read. Don't put anything there: it isn't used, and `bazhen skills` names it.
