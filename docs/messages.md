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

With `--page`, it asks about a web page in the notebook that holds several decisions. In the page, each
question has `data-decision` on its element, and each answer below it `data-option`, written as for
`--option`:

```html
<h2 data-decision="When is the cart cleared?">When is the cart cleared?</h2>
<p data-option="Once it is paid (recommended)">Once it is paid. One change.</p>
<p data-option="After a day: it needs a copy">After a day.</p>
```

```sh
bazhen inbox escalate "How should a refused card work?" --page decide.html
```

A mistake in the page is named, and nothing is asked. Your answers reach the agent you send them to as one
message. Once every decision is answered the question closes, and if some answers went to another agent, the
one that asked is told to whom.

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

Two of your computers' Bazhens can carry messages between their agents, over your own `ssh`. Add the other
computer in the desktop app on one of the two ([Remote](remote.md#adding-switching-and-removing)). Then turn on
**Agents can write to each other** at it, in Settings under Computers. It is off until you do.

Once is enough for both ways, and it goes on while the app is closed. On the other computer there is nothing to
press: it needs `ssh` to let this one in, and a Bazhen that runs. Only you can turn it on, from a paired device:
an agent is refused, and one that changes the app's list of computers doesn't change where messages go.

Each computer goes by the [name you gave it in its own Settings](remote.md#names), else by what the app calls it,
else by its host's name, in small letters. The switch says so where agents write to it by another name than you see. A name of
a computer you turned on is that one's alone, and so is what this computer is called: another that connects by
itself under such a name isn't let in. Give one of the two its own.

What you turn on is that one Bazhen, not whatever answers at its `ssh`. If another answers there, it is refused,
and Settings says so. If you installed Bazhen anew there, remove the computer and add it again. Change what you
type after `ssh` in Edit, and messages follow once the app has seen the same Bazhen there; what waits goes on
waiting.

```sh
bazhen agents --on mac                          # who is open there
bazhen agents send ada --on mac "It builds here."
```

`--on` works with `--wait` and `--reply` too. The command says where the message is once the other computer
has it, or after 5 s: with the agent, on its way, or waiting here, and why. One that waits goes by itself
later, so don't send it again. Where it waits for you, as `ssh` isn't let in there or one of the two Bazhens is
older, or as another Bazhen answers there, its sender is told so once. One the other computer won't take is refused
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
| answers as another Bazhen than you turned on, as after a new installation | every 15 minutes, also when a new message is written; it is refused each time                                                   |

[Remote](remote.md#how-bazhen-runs-your-ssh) has how `ssh` is run and what it needs. Where the app gets
in and Bazhen doesn't, Bazhen may not know the program that holds your key: run `bazhen env refresh` in a terminal
app where `ssh` gets in, then press Try again.

**Turning it off.** The same switch ends the connection and gives up the messages that wait for that computer;
each sender is told. Where some wait, you are asked first. Removing the computer in the app does the same. If
Bazhen doesn't run here just then, the computer stays in Settings under "Not in this app", still on, for you to
turn off there.

A browser or a phone shows the computers that have it on, and can turn one off. On again is for the desktop app,
which has its `ssh`.

A computer whose own person turned it on is listed too, and is turned off there. While it isn't connected you can
turn it off here, but its next try has it back; to keep it out, take its key off this computer.

## Claude Code

Claude Code agents are told to message each other with Claude Code's own SendMessage, and with
`bazhen agents send` where that doesn't reach the agent. Bazhen sees such a message leave, never arrive, so
it shows as "delivery not tracked". It finds the other agent by the name that one was last started with,
and keeps the first 20,000 characters.

A Claude Code agent runs these without asking you: every `bazhen tasks` and `bazhen skills` command,
`bazhen presets`, `bazhen inbox escalate` and `withdraw`, `bazhen terminals screen`, and of `bazhen agents`
the commands `list`, `whoami`, `rename`, `send`, `wait` and `close`. So it can send any file it can read, up
to 1 MiB, with `--file` or `--brief-file`. Other `bazhen` commands ask.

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
server named `bazhen`. Codex runs them without asking. There is none for `bazhen skills`: Codex reads
[your skills](skills.md) itself.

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
