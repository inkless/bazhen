# The approver

The approver answers permission requests for you. Switch it on in Settings, and each request goes to a
model first. When it says yes or no, that is the answer, and you aren't asked. Otherwise the request
comes to you as always. It is off until you switch it on.

**What it says counts as your answer.** It is a model's judgement, and it can be wrong. It is also asked
about what a safety check of your own, such as a hook that makes the agent ask first, wanted you to see.
Leave it off where only you should decide.

## Switching it on and off

Only a paired device can turn it on, and each time a notice in Needs you names the device. Any browser
can turn it off, and so can `bazhen approver off` from any terminal, which an agent may run too.

**Each request is a real call to a model,** on the account Claude Code, or Codex, is signed in to on this
computer. **Try**, in Settings, is one too, about a sample request.

## Choosing the model

```toml
[approver]
harness = "claude-code" # or "codex"
model = "sonnet"
launcher = "gateway" # leave it out to use the harness by itself
```

A launcher counts once you have started an agent through it yourself. After a change, press Reload in
Settings: it counts from the next request on.

Codex's sign-in has to be in its `auth.json`, where it is unless you set `cli_auth_credentials_store`.
With one in the system's keyring, every request comes to you.

## What to expect

- **A no** tells the agent that the automatic approver refused, and why. Each answer is in Needs you
  under what was closed, with its reason.
- **It is asked only** about permission requests that Bazhen can hold and show in full. One with a very
  long command comes to you. Only the text of a file to be written may be cut. It never answers an
  agent's question.
- **While it runs** nothing shows in Needs you, and your time to answer starts only when the request comes
  to you. You can answer in the agent's terminal meanwhile; the approver's answer is then dropped. It is
  dropped too if the switch was turned off or the rules changed before it came.
- **If it fails** or takes over a minute, the request comes to you, and a notice says how it failed. While
  that notice is open, no other is added.
- **It can do nothing but answer.** Claude Code is given no tools, and none of your hooks, settings or
  `CLAUDE.md` files. Codex has its tools switched off and none of your settings; if it uses a tool all
  the same, its answer doesn't count. Codex does read the `AGENTS.md` in its home folder, and may start an
  MCP server your organization's cloud config gives it. Your organization's own settings still apply.

## Rules of your own

Bazhen ships [its rules](../crates/bazhen-daemon/config/prompts/approver.md). To replace them whole, write
yours to `~/.config/bazhen/prompts/approver.md`, as plain text of at most 64 KiB. Start from Bazhen's, and
keep how they end: an answer is two lines, `yes`, `no` or `pass`, then why.

**They count from the next request on, and nothing asks you to confirm them.** Any program that runs as
you can write that file, an agent too. While the file is there but can't be used, as when it is empty,
every request comes to you, and Settings says why. Delete it to go back to Bazhen's rules.
