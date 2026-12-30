# Security policy

## Reporting a vulnerability

Report it privately through GitHub:
[Security → Report a vulnerability](https://github.com/inkless/bazhen/security/advisories/new).
Don't open a public issue or pull request for it.

Say what an attacker can do, from where, and how to reproduce it. A report is acknowledged within
7 days, on a best-effort basis. Where a report is confirmed, its fix is published with a GitHub
security advisory, which credits the reporter unless they'd rather not be named.

## Supported versions

Only the latest commit on `main` is supported, and fixes land there.

## Scope

In scope:

- The daemon's HTTP and WebSocket API, on its Unix socket and on `127.0.0.1`, the only address it
  listens on, over plain HTTP: the Host and Origin checks, pairing and paired devices, including
  requests a reverse proxy on the same machine forwards ([docs/caddy.md](docs/caddy.md)). The
  daemon has no LAN listener and terminates no TLS itself. An SSH port forward is the recommended way in
  from every other device ([docs/other-devices.md](docs/other-devices.md)).
- The passes `bazhen remote app` gives the desktop app on another computer
  ([docs/remote.md](docs/remote.md#the-desktop-app-on-another-computer)): one that an agent gets, that
  stands where an agent can read it, or that counts after the device was removed.
- The desktop app's window onto another computer: that computer's page, or what `ssh` prints, reaching
  this computer's Bazhen, another computer's, the app itself or an address that isn't its own, or
  getting what the person types while it isn't shown, or once it came up by itself. Looking up a
  name isn't reaching it.
- The web client, including escape sequences from a terminal reaching the page.
- The Rust binaries: the `bazhen` CLI, the hook, the holder and the peer.
- Anything that makes Bazhen signal, write to or end a process it didn't start.
- Anything that makes Bazhen run a program other than as a paired device confirmed it
  ([Plugins](docs/plugins.md#confirming-and-stopping)): another name, file, text, folder, list of pages or
  time limit, or a plugin that was stopped. Deleting a plugin's folder doesn't stop it; only Stop does.

Out of scope:

- An attacker who already runs code as the same OS user as the daemon, including an agent that
  sets out to evade the checks
  ([How Bazhen tells an agent from you](docs/who-is-calling.md)).
  That user is the trust boundary. So a paired browser's key isn't kept from it either: a program that
  runs as you can copy the key from the browser's files, and Bazhen then takes it for that browser.
- A change to what a confirmed plugin uses but the confirmation doesn't cover: what runs its scripts,
  that program's startup files and the modules it loads, what a script finds through `PATH`, and
  the files it names by their full path.
- What a launcher's program does. An agent can start others through a launcher in `config.toml`
  only once a person has asked for a start through it as its entry stands, but Bazhen checks that entry
  alone, not the program it names, as with any program on the `PATH`.
- A setup the docs refuse or warn against, such as a forwarder pointed at the web dev server, or a proxy
  that is open to the internet or lets in more than your own devices. Behind such a proxy, pairing is the
  only lock ([docs/other-devices.md](docs/other-devices.md#a-domain-of-your-own)). A way past pairing is in
  scope, whatever the proxy.
- A bug in a dependency, or in the Rust toolchain, that Bazhen's use of it doesn't expose.
  Report it upstream. If Bazhen does expose it, report it here too.
