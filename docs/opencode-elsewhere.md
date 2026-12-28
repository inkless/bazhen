# opencode on another computer

An opencode server on another computer keeps its sessions there. A launcher of yours can lead Bazhen
to it: you list those sessions, open one or begin a new one, and each is an agent of its own here,
with opencode's screen in its terminal and the word `remote` beside its name.

## The launcher

```toml
[launchers.devbox] # a name of yours
tool = "opencode"
server = ["devbox-server"] # the command that says where the server can be reached
remote = true # its server is another computer's: the only kind opencode takes a launcher for
model = "some-provider/some-model" # the model of new sessions; left out, opencode picks
effort = "high" # how hard that model thinks, in one of its own words; only with a model
```

Bazhen runs `server`, with nothing to type into it, each time it needs the way: when you list the
sessions, when an agent starts, and when the way was lost. The command must:

- open the way to the server, such as a forwarded port, and leave it open when it ends: in a session
  of its own, as `ssh -f` or `setsid` make, else it closes with the agent it was opened for
- print one JSON object on stdout, and nothing else there: `{"url": "http://127.0.0.1:4096"}`
- name the computer in `box` as well where it can reach more than one, as in
  `{"url": "…", "box": "one"}`: an agent then never goes on with another computer's session
- end with an exit code other than 0 when it can't, with the reason on stderr, whose last lines
  Bazhen shows

`url` is plain HTTP at this computer's own loopback address, `127.0.0.1` or `[::1]`, with a port. It
must answer requests that carry no login, as Bazhen knows none: what the command leaves running adds
the server's own. A port forwarded by `ssh -L` alone doesn't, so such a server answers each request
with 401. Whoever can use this computer can use that address as well while it is open.

Put no secret in `server`: it is shown before the first start, in `bazhen doctor`, and to other
programs on this computer.

It takes opencode 2 from 2.5.1 on there, and the `opencode` on your `PATH` here for the screen.

## Its sessions

In the app, press "+ Agent" and choose the launcher under "Start with". "New session" asks for a
repository there, a model and an effort, and "Existing session" lists those that are there. The
first time, and again when its entry has changed, the form shows the command, and runs it only once
you press "Connect".

By command:

| Command                                                      | Does                                                               |
| ------------------------------------------------------------ | ------------------------------------------------------------------ |
| `bazhen agents sessions devbox [--search <words>]`           | Lists the sessions there, newest first, with the agent on each     |
| `bazhen agents launch devbox [--dir <folder there>]`         | Starts an agent on a new session, on `--model` or the launcher's   |
| `bazhen agents launch devbox --session <id> [--name <name>]` | Goes on with one of them: itself, not a copy, and on its own model |

An entry you haven't started as it is now shows you its command first, as with every launcher. Of
agents, only one in `auto` may list or start such sessions.

The other computer's settings say what an agent may do there. What it asks shows in Needs you, and is
answered on its own screen alone; the approver never sees it. An answer of "always" on that screen
is saved by opencode for the whole project there.

The work is on the other computer, so it goes on when the agent here is closed or restarted, and when
the way is lost. The agent then says "no connection", with why in its Details, and joins the
session again once the command finds the way.

## What it doesn't do

- It takes no messages, tasks or preset (`--as`) from Bazhen yet.
- Bazhen shows no changes and opens no shell for it, as its folder isn't on this computer.
- opencode's own terminals don't work on its screen.
- Bazhen sees only the sessions that are agents here, and of those only what they do.
