# How Bazhen tells an agent from you

An agent may do a lot with `bazhen`, but not everything you can. It can't answer permission requests, pair
or remove a browser, start an agent that may do more unasked than it may itself, use other agents'
terminals or your shells, or pass as another agent. So for each call the daemon works out whose it is.

**These checks catch an agent's ordinary and accidental calls, not a determined agent's.** Agents run as
you, the same user. To hold one that sets out to get past them, run it in its harness's sandbox.

An agent can stop and start the daemon and run `bazhen env refresh`. Later agents still get what your login
shell says, not what that agent has.

## The rule

**A call from a process in an agent's terminal is that agent's.** The daemon reads which process made the
call, so this holds even when the process unsets its environment. Only a call made outside every agent's
terminal is yours.

A call on the daemon's socket whose process can't be read for sure is refused, or told to try again. It is
never taken for yours.

Each start of an agent also gets a token, in a file only you can read, which its `bazhen` commands and hooks
present. A token shows only that the call comes from a process of yours: other agents can read the file too.
One presented from an agent's terminal must be that agent's own.

A command that means "me" when it names no one, such as `bazhen agents whoami` or `bazhen tasks done`, asks
the daemon which agent it takes the call for, whatever the environment says.

## Codex

Codex runs an agent's commands in a server of its own, outside the agent's terminal. So a call from under
`codex app-server`, or from a process whose environment has a `CODEX_THREAD_ID`, is never yours. It is the
agent's whose thread that id names, and is refused when the thread is no running agent's, such as your own
Codex session's.

- **Between Codex agents, only the thread tells them apart,** and any of them can name another's. A process
  in an agent's terminal stays that agent's, whatever thread it names.
- **A sandboxed command can't reach the daemon at all.** The agent uses
  [Bazhen's tools](messages.md#codex) instead. Their server names its agent and its thread, and the daemon
  refuses the call unless the two belong together.
- **A call that names a thread and no agent,** from no Codex command, is refused.
- **The server keeps the environment of whatever started it,** which can be another agent. So each thread
  sets `BAZHEN_AGENT_ID` and `BAZHEN_AGENT_AUTH_FILE` empty, and `BAZHEN_SOCKET` to its own daemon's.
- **The daemon knows the server by its command line** (`codex` or `codex-<platform>`, run as `app-server`).
  A Codex that renames either would be missed: `make test-real ARGS=rust` checks the one the tests install,
  and `bazhen doctor` warns when a running agent's server doesn't match.

A command left running after its shell exits is known by its `CODEX_THREAD_ID`. The kernel hides that from
the daemon in two cases:

- on macOS, for a process it restricts (`cs_restricted`, unless SIP is off). The `bazhen` CLI isn't one
- on Linux, for a process that runs as another of your groups, as in a `newgrp` or `sg` shell. The id that
  `bazhen` sends then counts instead, so a client that sends none isn't known

## Over HTTP

On its web port the daemon looks at no process. Every request there needs a pass, which a
[paired](other-devices.md#pairing) browser gets with its key, and the desktop app over the socket. An
agent's `curl` or script has none, and is refused.

**Whoever holds a pass, or a paired browser's key, is taken for that browser.** The browser keeps the key in
its own files, which programs that run as you, agents included, can read.

## What gets past it

An agent that does one of these looks like you to Bazhen:

- It leaves its terminal's process tree
  (`setsid -f env -u BAZHEN_AGENT_ID -u BAZHEN_AGENT_AUTH_FILE bazhen devices pair`, `systemd-run --user`,
  `at`), or, from Codex, leaves the server's tree with `CODEX_THREAD_ID` unset.
- It fakes a Codex server above itself (`exec -a codex … app-server`).
- It types into one of your shells through its holder's socket.
- It drives your browser, or copies its key.
- It rewrites Bazhen's files.

A process that takes a caller's pid after it exits is told apart by its start time, but can pass as that
caller within about 3 seconds of the connection. On macOS the socket may name the last process to use it
rather than the one that connected, as XNU's source reads. That hasn't been checked on a Mac, nor how far
the start time covers it there.
