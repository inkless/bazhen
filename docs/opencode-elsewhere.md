# opencode on another computer

An opencode server on another computer keeps its sessions there. A launcher of yours can lead Bazhen
to it: you list those sessions, open one or begin a new one, and each is an agent of its own here,
with opencode's screen in its terminal and the word `remote` beside its name.

## The launcher

```toml
[launchers.devbox] # a name of yours
tool = "opencode"
remote = true # its server is another computer's: the only kind opencode takes a launcher for
look = ["devbox-where"] # the command that says where the server can be reached now
connect = ["devbox-up"] # the command that opens the way there; left out where it is always open
model = "some-provider/some-model" # the model of new sessions; left out, opencode picks
effort = "high" # how hard that model thinks, in one of its own words; only with a model
```

Bazhen runs `look`, with nothing to type into it, each time it needs the way: when you list the
sessions, when an agent starts, and every few seconds while an agent has lost its way. The command
must:

- only look: open nothing, and start no computer
- say what is so now, not what was once written down, and within a few seconds
- print one JSON object on stdout, and nothing else there: `{"url": "http://127.0.0.1:4096"}`
- name the computer in `box` as well where there can be more than one, as in
  `{"url": "…", "box": "one"}`: an agent then never goes on with another computer's session
- end with an exit code other than 0 when there is no way now, with the reason on stderr, whose last
  lines Bazhen shows

Bazhen runs `connect` only when you press "Connect" or run `bazhen agents connect devbox`, never by
itself and never for an agent, as it may start a computer. It is ended after ten
minutes, and when Bazhen stops. It must:

- open the way to the server, such as a forwarded port, starting the computer first where it is off,
  and end with 0 once `look` finds it
- where the way is open already, end with 0 and change nothing: each agent there has a Connect
- stand being run again while an earlier run still works, as after a restart of Bazhen
- leave the way open when it ends, in a session of its own, as `ssh -f` or `setsid` make, with its
  output sent elsewhere, as in `setsid devbox-way >/dev/null 2>&1 &`: nobody reads it any more
- end with an exit code other than 0 when it can't, with the reason on stderr

What `connect` leaves running serves one computer for its whole life. It may close each connection
after one answer, but one that becomes a WebSocket must stay open, as an agent sends its messages over
one. It must pass on the folder that a request names, in its query or its body: behind a
connection that doesn't, opencode makes each new session in the folder its server was started in.
Bazhen compares the two, and where they differ no agent starts, and it says which folder opencode
would work in: start the agent in that one, or have the connection pass the folder on.

`url` is plain HTTP at this computer's own loopback address, `127.0.0.1` or `[::1]`, with a port. It
must answer requests that carry no login, as Bazhen knows none: what `connect` leaves running adds
the server's own. A port forwarded by `ssh -L` alone doesn't, so such a server answers each request
with 401. Whoever can use this computer can use that address as well while it is open.

Put no secret in either command: they are shown before the first start, in `bazhen doctor`, and to
other programs on this computer.

It takes opencode 2 from 2.5.1 on there, and the `opencode` on your `PATH` here for the screen.

## Its sessions

In the app, press "+ Agent" and choose the launcher under "Start with". "New session" asks for a
repository there, a model and an effort, and "Existing session" lists those that are there. It begins
with the repository of the newest session, or, where no session is in one, with the folder the
server was started in, which a start by command without `--dir` then takes too. The first time, and again when its entry has changed, the form shows both commands, and runs `look`
only once you press "Look".

Where there is no way now, the form says that devbox isn't connected, and "Connect" opens the way. A
computer that is off can take minutes to start: the form says for how long it has been connecting,
and it goes on if you close the form.

By command:

| Command                                                      | Does                                                               |
| ------------------------------------------------------------ | ------------------------------------------------------------------ |
| `bazhen agents connect devbox`                               | Opens the way there, and waits until it is open                    |
| `bazhen agents sessions devbox [--search <words>]`           | Lists the sessions there, newest first, with the agent on each     |
| `bazhen agents launch devbox [--dir <folder there>]`         | Starts an agent on a new session, on `--model` or the launcher's   |
| `bazhen agents launch devbox --session <id> [--name <name>]` | Goes on with one of them: itself, not a copy, and on its own model |

An entry you haven't started as it is now shows you its command first, as with every launcher. Of
agents, only one in `auto` may list or start such sessions, and none may connect: it is told to ask
you.

The other computer's settings say what an agent may do there. What it asks shows in Needs you, and is
answered on its own screen alone; the approver never sees it. An answer of "always" on that screen
is saved by opencode for the whole project there.

The work is on the other computer, so it goes on when the agent here is closed or restarted, and when
the way is lost. The agent then says "no connection", with why in its Details and "Connect" beside
it, and joins the session again once `look` finds the way. Connecting once brings back every agent
there.

## Its messages

Such an agent takes messages like any other: yours, from its page or by `bazhen agents send`, and
those of the agents beside it. While the way is lost they wait here, and it gets them once it is back.

There is no `bazhen` command on the other computer, so Bazhen lends the session a tool in its place,
over a connection it opens from here: `send`, a message to an agent of the same project, on this
computer alone. A few lines among the session's instructions tell it so; they are taken out again when
the agent is closed. One that an agent starts is in that agent's project. Where you start it yourself,
name its project, with `--project`: its folder isn't here, so Bazhen can't tell by that, and one in no
project gets messages but sends none.

opencode lends tools to a folder, and a connection there may take one folder for every request. An
agent whose session is in another folder than that gets messages, and has no tool to answer them
with. So does the first of two agents that reach one server by two launchers.

A message sent just as the way is lost may have arrived although the agent was told that the
connection closed, so now and then one comes twice.

## What it doesn't do

- It takes no task and no preset (`--as`) from Bazhen yet.
- Bazhen shows no changes and opens no shell for it, as its folder isn't on this computer.
- opencode's own terminals don't work on its screen.
- Bazhen sees only the sessions that are agents here, and of those only what they do.
