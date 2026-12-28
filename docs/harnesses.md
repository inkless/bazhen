# Claude Code, Codex and opencode

A harness is the program an agent runs in. Bazhen starts the one on your `PATH`, on your own settings
and sign-in, and it works as it does without Bazhen. This page is for what differs between the three.

|                                                  | Claude Code                          | Codex                           | opencode                                          |
| ------------------------------------------------ | ------------------------------------ | ------------------------------- | ------------------------------------------------- |
| `--permission-mode`                              | `ask`, `acceptEdits`, `auto`, `plan` | `ask`, `auto`, `readOnly`       | `ask`, `acceptEdits`, `plan`                      |
| Starts on a past conversation                    | yes                                  | yes, but not through a launcher | not yet                                           |
| Through a [launcher](configuration.md#launchers) | yes                                  | yes                             | only to [another computer](opencode-elsewhere.md) |

The first time an agent works in a repository you haven't told Claude Code or Codex to trust, it asks.
The agent waits at that question in its terminal, shown as starting, until you answer there. After a
minute it is in Needs you too. Codex keeps your answer for the repository and all its worktrees.

## Codex

Messages to a Codex agent need Codex 0.178.0 or later. Codex starts full screen, as it does outside Bazhen. It keeps its place when the page reloads, and the
prompt it is answering stays in view. In exchange:

- its conversation isn't in the terminal's history, and is gone from the terminal once Codex exits
- a link you click opens on the machine Codex runs on as well
- a wheel notch scrolls one line; `mouse_scroll_speed = 3` under `[tui]` makes it three, and a swipe on
  a phone three times as far

To have Codex draw inline instead, with its conversation in the history, set this in
`~/.codex/config.toml`. If there is a `[tui]` table already, add the line to it: Codex starts no agent
on a file with two. Agents started or respawned after that follow it.

```toml
[tui]
alternate_screen = "never"
```

The first launch in a Codex home takes longer, up to 10 minutes: Codex first copies its whole package
there, about 450 MB.

## opencode

Bazhen works with opencode 2.6 or a later 2. Start one from the app or with `bazhen agents launch opencode`. Bazhen starts it again on its
conversation, says what it is doing, and sends it messages, which an agent at work reads before its
turn ends. Each has a server and a screen of its own, about 500 MB of memory. None of this has been
tried on macOS.

**What it may do unasked.** With no `--permission-mode`, your opencode settings decide. With one, what
you chose to always allow still holds. opencode has no `auto`, so an agent in `auto` starts an opencode
agent with no mode, and your settings may allow more than Claude Code's `auto` does.

**Allow in Needs you is for that one request.** Bazhen never has opencode always allow anything. If you
answer "always" on opencode's own screen, opencode saves it for the whole project: every opencode of
yours in it does that unasked from then on, agent or not.

**After an update of Bazhen,** an agent that was already running may still take the answers to its
questions on its own screen only, until you respawn it.

**Bazhen's own commands don't ask,** except one with a `>` in it, as when its output goes to a file.

**Name a model** with `--model`, or in opencode's settings, before the first message you type: until
opencode has read its settings it can pick one of its own.

**Don't open an agent's conversation in a second opencode** while the agent runs: each runs turns
without knowing of the other's, and Bazhen sees only the agent's.

An older session you go on with on the agent's screen gets the agent's mode and instructions with its
next turn, and keeps them.
