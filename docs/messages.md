# Messages between agents

```sh
bazhen agents send ada "The tests pass on Linux. Can you try macOS?"
bazhen agents send ada "Which port?" --reply  # from inside an agent: waits for ada's reply
```

An agent whose turn is over is woken by a message. One at work gets it as its harness allows. You see
them all under **Agent messages** in an agent's Details, with what Bazhen told it and what you answered
in Needs you. Agents can't read these texts back from Bazhen; only you can.

**A question to you** is `bazhen inbox escalate "…"`. Its first line is the title, at most 120 characters,
with text and simple lists below. An address in it, or the whole path of a file in the notebook, is a
link. It stands in [Needs you](needs-you.md) at once, and your answer reaches the agent as a message.

With `--option`, given two to four times, it offers answers to pick from. What an answer means stands
after a colon, and `(recommended)` at the end of the one the agent would take:

```sh
bazhen inbox escalate "May I delete the old backups?" \
  --option "Yes: I delete all but the newest five (recommended)" --option "No: they stay"
```

**Names.** `ada` and `@ada` are the same agent. An agent has the name it was launched with (`--name`), its
task's short id, or `<project>-<n>`, unique among the agents running. Messages follow the agent, also when
it is renamed. Claude Code goes on showing the old name until the agent next starts.

## Waking up later

To go on in two hours, an agent leaves this running in the background, and ends its turn:

```sh
sleep 7200; bazhen agents send <its own id> "check the build"
```

Bazhen keeps no list of such times. One is lost if the harness exits first, if Codex was moved to another
thread (`/new`), or if the daemon isn't running at that moment. A restart of the daemon in between doesn't
matter. The harness may ask you to allow the command; Codex always does, and in `readOnly` can't set one.
Waits of hours are untried.

## An agent on another computer

Two of your computers' Bazhens can carry messages between their agents, over your own `ssh`. On one of
the two, name the other in `config.toml`, by what you type after `ssh`, and reload:

```toml
[computers.mac]
ssh = "my-mac"
```

It does nothing until you press Connect for it in Settings, under Messages to other computers. An agent can
write that file, so Connect is for that name and that `ssh` alone, and a change of either asks again. One
entry is enough for both ways: the other computer needs `ssh` to let this one in, and a Bazhen that runs. Each
computer goes by the `[computer] name` of its own `config.toml`, else by what you named it here, else by its
host's name.

A name you gave in `config.toml` always counts. Of the names computers give themselves, the first to have one
here keeps it: a computer you connect that says the same later goes by what you named it. What this computer
is called counts as taken too, so one that connects by itself under that name isn't let in: give one of the two
its own.

An entry leads to one computer, and one computer to one entry. Where a computer answers at a new entry that this
one knows already, as another entry leads to it or it connects by itself, Settings says which one it says it is.
Press Accept if it is. So where both computers have an entry for each other, the second Connect takes that
press too. A new `ssh` for the same computer doesn't.

```sh
bazhen agents --on mac                          # who is open there
bazhen agents send ada --on mac "It builds here."
```

`--on` works with `--wait` and `--reply` too. The command says where the message is once the other computer
has it, or after 5 s: with the agent, on its way, or waiting here, and why. One that waits goes by itself
later, so don't send it again. Where it waits for you, as `ssh` isn't let in there or one of the two Bazhens is
older, its sender is told so once. One the other computer won't take is refused
with the reason, and exits 4. A message to an agent's name is for the agent that had it when that computer was
last connected: if that one closed since, its sender is told, though another may have the name. Only messages
cross: every other command refuses `--on`.

There is no limit on how many messages another computer may send here.

An agent sees the names of the other computers and of the agents open there, not how a computer is reached.
What `ssh`, or that computer through it, said as it failed is in Settings alone. You see such messages under Agent messages like any
other, as from or to ada on mac, with whether one waits here or arrived there.

**When it tries again.** At once when Bazhen starts, when this computer wakes, when you press Try again, and,
but where the table says otherwise, when an agent writes to one there. After that:

| The other computer                                                        | is tried again                                                                                                                  |
| ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| can't be reached, or runs no Bazhen just now                              | after 1 s, then up to every 60 s, while a message waits for it or Settings is open; else every 15 minutes, as a try may wake it |
| ended the connection itself, as its Bazhen starts again                   | after 1 s, then up to every 60 s, for 10 minutes while none runs there; then as in the first row                                |
| doesn't let `ssh` in, has a key `ssh` doesn't know, or has no `bazhen`    | every 15 minutes; for a new message only where the last try is over a minute old                                                |
| has a Bazhen of another version, or refuses this one                      | every 15 minutes, also when a new message is written                                                                            |
| answers as another Bazhen than you connected, as after a new installation | not before you accept that one in Settings                                                                                      |
| says it is one known here already, at a new entry                         | not before you accept it in Settings                                                                                            |

[Remote](remote.md#how-bazhen-runs-your-ssh) has how `ssh` is run and what it needs.

**Taking it back.** Disconnect in Settings, or taking the entry out of `config.toml`, ends the connection and gives
up the messages that wait for that computer; each sender is told. After a new `ssh` in the entry that is the
computer from before it, until one answers there. Accepting another Bazhen in a computer's place does the same,
and so does a new `ssh` at which another computer answers: the one before is let go, and where it also connects
to this one by itself, it is back at its next try.

A computer that connects to this one by itself is listed there too, and can be forgotten while it isn't connected;
to keep it out, take its key off this computer. Of two that say the same name only one gets in: give the other its
own, or forget the one that is gone.

## Claude Code

Claude Code agents are told to message each other with Claude Code's own SendMessage, and with
`bazhen agents send` where that doesn't reach the agent. Bazhen sees such a message leave, never arrive, so
it shows as "delivery not tracked". It finds the other agent by the name that one was last started with,
and keeps the first 20,000 characters.

A Claude Code agent runs these without asking you: every `bazhen tasks` command, `bazhen presets`,
`bazhen inbox escalate` and `withdraw`, `bazhen terminals screen`, and of `bazhen agents` the commands
`list`, `whoami`, `rename`, `send`, `wait` and `close`. So it can send any file it can read, up to 1 MiB,
with `--file` or `--brief-file`. Other `bazhen` commands ask.

What comes in the first 2.5 seconds after an agent's start, or after its turn, reaches it together. If an
`asyncRewake` hook of your own wakes Claude Code at once 8 times in a row, Claude Code stops waking for a
while, and a message can wait until the agent's next turn.

## Codex

Codex keeps the messages for its agent in a queue, and takes the next one as each turn ends. After you
press Esc in a running agent, messages wait until you go on or the agent starts again. A message of your
own that comes first in the queue holds back those behind it, until you go on. One that Codex took while
Bazhen wasn't connected shows as delivered once it is again, unless 100 turns or more began since.

**It uses tools, not commands.** Codex's `workspace-write` sandbox keeps a command from the daemon, so
Bazhen gives each agent the same commands as tools, `agents_list`, `tasks_start` and so on, from an MCP
server named `bazhen`. Codex runs them without asking.

- The agent's permission mode picks the tools: `ask`, `auto` and no mode get all; `readOnly` gets those that
  only read, and those that ask you a question or take it back.
- A tool reads no file: it takes no `--file` or `--brief-file`, and a text that reads like a path is sent
  as text. Only `dir`, the folder a new agent starts in, is a path.
- A thread's tools stay those of the mode it was launched in: Codex's `/permissions` changes its sandbox,
  not its tools. To change them, launch the agent again in another mode. After an update of Bazhen, a
  respawn gives the agent the new build's tools.
- **Don't name a server of your own `bazhen`** in your Codex config. Bazhen sets every field that could
  switch its own off, and one with a `url` makes Codex refuse the thread
  (`url is not supported for stdio in mcp_servers.bazhen`).

## opencode

An opencode agent at work reads its messages before its turn ends.
