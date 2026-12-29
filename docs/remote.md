# Reaching Bazhen from another machine

The daemon listens on IPv4 loopback (`127.0.0.1`) and nowhere else, and it never terminates TLS.
To open it from any other device, forward a port to that loopback address over SSH: it is the way we
recommend, and this page is about a laptop or another computer. For a phone or tablet, see
[Opening Bazhen from another device](other-devices.md#a-phone-or-tablet).
When the two machines aren't on one network, reach the daemon host's SSH port through a VPN such as
Tailscale. The forward carries the page and its API, and the daemon needs no extra configuration
for it. Build the web app first (`make build`): the daemon serves whatever was built last, and
answers that it isn't built until then.

The daemon has no LAN listener ([docs/other-devices.md](other-devices.md)): it refuses to start with
`web.listen = "lan"`, `web.lan_port` or `web.lan_allow`. A domain of your own, through a proxy such as
Caddy, is another route and a weaker one ([why](other-devices.md#a-domain-of-your-own)); this page needs
neither a proxy nor external origins.

`<daemon-host>` below is the machine the daemon runs on, `<user>` your account there, and `7900`
the daemon's port, which `bazhen status` says there. Replace them with yours.

## Forward the port

On the machine you'll browse from:

```sh
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:7900:127.0.0.1:7900 <user>@<daemon-host>
```

Then open `http://127.0.0.1:7900` in a browser on that machine. Leave the command running: the
forward ends when it does.

Each part matters:

- **Any free port on your side.** The first `7900` is the port on your machine. If it is taken (by a
  Bazhen of your own, say), choose another, as in `127.0.0.1:8000:127.0.0.1:7900`, and open
  `http://127.0.0.1:8000`. A browser keeps what it stores by address, port included, so pair it at
  the address you will go on using. `http://localhost:7900` is another address than
  `http://127.0.0.1:7900`, and pairs by itself. `ExitOnForwardFailure=yes` makes `ssh` quit instead of running
  without the forward.
- **`127.0.0.1` in the forward, and in the address bar.** The daemon listens on IPv4 loopback only,
  so name that address as the forward's target rather than `localhost`, which can mean `::1`. The
  daemon admits a browser at `127.0.0.1` or `localhost`, and refuses any other name with
  `host_not_allowed`, as a defence against DNS rebinding. So no `web.external_origins` is needed.
- **A local bind of `127.0.0.1`, never `-g`.** `ssh -L` binds loopback unless told otherwise.
  `-g`, a `0.0.0.0` or `*` bind address, and `GatewayPorts yes` in your `ssh_config` all make the
  forwarded port answer on every interface of your machine, so any device on its network reaches
  your daemon. Spelling out `127.0.0.1:7900:` in the option keeps a setting like that from
  widening it.
- **Not `-R`.** A reverse forward from the daemon host, `ssh -R` or `socat`, isn't this route.
  `-L` is the supported one.

## Pairing

Every browser pairs once, whichever way it reaches the daemon, so one on the forward pairs through the
forward. Forward to the port, not to the daemon's socket: nothing pairs there, and a caller that is
`sshd` itself is refused. A command run over SSH, as `ssh <user>@<daemon-host> bazhen devices`, is
yours as one typed there.

On the daemon host, run `bazhen devices pair`, and enter the code it prints on the page at
`http://127.0.0.1:7900`, opened through the forward. The code works once, for 5 minutes, and only at
the Bazhen of the computer the command names: a shell may be on another one. If the page doesn't take
a code, it says why, as the daemon's log does. The browser
stays paired until it goes 30 days unused, or loses its key.
`bazhen devices` lists paired browsers and `bazhen devices revoke <id>` ends one, as Settings does
under Devices.

When a browser pairs, it makes a key that only signs and can't be read out of it, and keeps it for
this address. With a signature (a DPoP proof, RFC 9449) it gets a pass from the daemon, good for 10
minutes and at this address alone, and gets the next one by itself. A pass is enough to be let in,
and a request without one is refused, an agent's too: the daemon doesn't look at which process holds
the connection. A restart of the daemon ends every pass, and the page gets a new one.

The browser keeps that key in its own files. They aren't kept from programs that run as the same user
on that computer: one that copies the key can do what the browser can, until you revoke it.

## The desktop app on another computer

The desktop app can show the Bazhen of another computer by itself, over your own `ssh`: it runs
`bazhen remote app` there and keeps it running. You don't run that command, and it refuses to run in
a terminal. It says which Bazhen it found and at which port, and hands the app a pass, good for 10
minutes, then a new one every 8 minutes, when the app asks, and after each restart of that Bazhen. It ends
with the `ssh` login.

A full `ssh` login is all it takes, as with it you, or anything else that has it, can do there what
you can. A key held to one command (`command="…"` in `authorized_keys`) gets no pass.

The first time, that Bazhen says "A new device paired", and lists the app in Settings, under
Devices, and in `bazhen devices` as the desktop app on another computer. It stays until you remove
it there: that ends its passes, closes what it has open, and refuses that app from then on. It gets
back in once you add the computer to the app again.

### Names

To tell computers apart, give each a name in its own Settings, under Computers: the first row is that
computer, and Edit names it, also in a browser or on a phone. It takes a paired device. Its page then says the
name in its title and its notifications, and on a phone before the project, and your other computers see it.
Empty the name, and the computer goes by its host's name again.

### Adding, switching and removing

Add a computer in the app's Settings, under Computers, by what you type after `ssh`. The app
asks for a name only where that computer has none. A strip at the left then shows each of your
computers, this one first, and `+` for the next. A click switches; each page stays as you left it.
One that can't be reached is dimmed, and its page says why, in `ssh`'s own words. Point at one to see
what you type after `ssh` for it; where two names look alike, that stands under them too.

Ctrl+Alt+1 to 9 go to the computer at that place, on a Mac ⌘⌥1 to 9. To change the order, drag one
up or down, or right-click it for Move up and Move down. This computer stays the first.

**Computers** in this computer's Settings lists them all in the app: what you type after `ssh`
for each, whether it can't be reached now, a switch that lets
[agents write to each other](messages.md#an-agent-on-another-computer), and Edit. Reorder puts buttons to move them there. It all
works by keyboard. `+` and Edit in the strip open the same windows there, so they show this computer.
Where its page says that Bazhen isn't running, they wait until it runs. A window that is open as Bazhen
stops is lost, with what you typed in it. Moving and removing in the strip work without Bazhen here.

Edit, which a right click in the strip has too, changes two things:

- **Name.** What this app calls that computer, in the strip, the window's title and its own notices.
  The computer isn't told: its page, its notifications and the messages between computers go by the
  [name in its own Settings](#names). Leave it empty, and the app goes by that one again from the next
  connection on. A computer you never renamed follows its own name by itself.
- **What you type after `ssh`.** The app connects first, and changes it only if the same Bazhen
  answers there. Then its page stays paired and keeps its settings, and is loaded again, and messages
  that are on go by the new `ssh` too. If another
  Bazhen answers, or none, the app says so and changes nothing.

A red number counts what needs you on that computer, and the app's icon counts all of it. One that
can't be reached has no number.

While you have the app before you, a computer it doesn't show counts as seen too: its page tells you
here, and that computer sends [no alert to your phone](programs.md#an-alert-on-your-phone) for the
first 5 minutes. For that the app tells the page that you are there, and nothing else. The Bazhen
there must be as new as the app, or it sends the alert at once.

Click a notification, and the app shows the computer it came from. The app can't tell such a click
from a page that comes up by itself, so another computer's page doesn't get what you type until you
click in it or in the strip, or press its key. Leave it within 10 seconds, and it can't come up
again for a minute.

A link to `localhost` on another computer's page, as an agent there prints for a site it runs, opens
in your browser at this computer's own port. Bazhen forwards no port but its own, so forward that one
yourself first. For `http://localhost:3000` on the computer you reach by `ssh dev-box`:

```sh
ssh -N -L 127.0.0.1:3000:localhost:3000 dev-box
```

In an HTML page of the Notebook there, a link to a site opens in your browser by a click or Enter. By
a tap on a touch screen it doesn't yet.

To remove one, press Remove computer… in its Edit, or right-click it in the strip. The app asks first,
then forgets it, with all its page kept here, and takes itself off the list of devices there if that
computer is reached just then. If it isn't, remove the app there too, in Settings under Devices.
Messages between the agents there and here end too, where you had turned them on.

**What stays apart.** Each computer's page has storage of its own here, and reaches its own Bazhen
and no other address: not this computer's, not another's, not the web. This computer may still look
up the name of an address the page writes, as a browser does before it asks there. The page learns
of no other computer you added: only this computer's own page has the list, and only it can have the
app change it. It opens one address in your browser for a click or Enter of yours
in it, and none by itself. It can raise no `alert` or `confirm`, print nothing, save no file and
show no video in a window of its own. While it isn't shown it doesn't get the keyboard, and no page
takes it from another program by itself. One that closes itself, or that does nothing but change its
title, is opened again once, and then the app says that it keeps stopping. Its pass stays
in the app's memory and goes to that Bazhen alone, at a port of `127.0.0.1` that the app itself
listens on; if another program has taken that port, the app opens the page at a new one, where its
settings start afresh. While the app is connected, other programs on this computer can reach that
port too, but Bazhen there lets none in without a pass.

`computers.json` in the app's data folder keeps what you added: the name and whether you gave it,
what you type after `ssh`, the ports and the ids. It holds no pass and no key. Should the app not be
able to read all of it, it puts the file aside as `computers.json.unread` before it writes a new
one.

### How Bazhen runs your ssh

This is how the app opens another computer's Bazhen. The daemon runs `ssh` the same way to carry
[messages between agents](messages.md#an-agent-on-another-computer), but that it opens no forward, not
even your config's, and tries again at times of its own, which that page has.

The app runs the `ssh` you have, with your own `~/.ssh/config`, keys and agent, which Bazhen neither reads
nor changes. So a computer can be added once `ssh <name>` gets in from a terminal without asking
anything:

- **It never asks.** A key with a passphrase must be held by your agent (`ssh-add`), and a computer
  you never connected to is refused until you ran `ssh <name>` once and said yes to its key. When
  `ssh` isn't let in, the app says so and waits for you to try again. For a jump host (`ProxyJump`)
  `ssh` starts a second `ssh`, which takes none of the app's options. From OpenSSH 8.4 on it opens no
  window to ask in, but if you started the app in a terminal, it may ask there.
- **What you name** is what you type after `ssh`: a name from your config, `host`, `user@host`, or
  `ssh://user@host:port`. No options: those go in your config.
- **Your own forwards open too.** If your config has `LocalForward` or `RemoteForward` lines for that
  computer, they open as in a terminal. One whose port is taken already is left out. `ssh` stays for as
  long as a program still uses one of them, also after the app has quit. When the app makes a new
  connection beside one that no longer answers, they may be gone until the connection after that.
- **Your config may be one that only forwards.** The app needs a command and its own forward to run,
  so it sets `ClearAllForwardings`, `SessionType`, `StdinNull` and `ForkAfterAuthentication` for
  itself. An older `ssh` doesn't know the last three, so the app has it pass over what it doesn't
  know. That holds for your config too: a misspelt line there, which a terminal would name, is passed
  over. The oldest `ssh` the app works with is OpenSSH 6.7, of 2014, and it knows every option that
  keeps `ssh` from asking, from trusting a new host and from lending anything.
- **It says why.** The app shows what `ssh` complains of, so it sets `LogLevel` too, as with `QUIET`
  in your config `ssh` wouldn't tell why it wasn't let in.
- **Nothing of yours is lent** to the other computer: no agent, no X11, no tunnel. No master
  connection is made or used, as any program here could then log in there through it.
- **Finding `bazhen` there.** It is run by name, and where the short `PATH` of a command over `ssh`
  lacks it, once more by your login shell there.
- **A lost connection** is noticed within about 15 seconds, and `ssh` ends by itself. The app ends an
  `ssh` only by closing its input, so one whose command there hangs stays until that ends. The app
  makes no new connection until then, and says so after 15 seconds. Try now makes one beside it.
- **It tries again by itself** when a connection is lost or `ssh` can't get there. The computer you
  look at is then tried again after 1 second, and up to every 30. One you don't look at and that fell
  silent is tried every 15 minutes, as a try may wake it, and at once when you switch to it or when
  this computer wakes.

<details>
<summary>The options, for whoever builds on them</summary>

```
ssh -T -o IgnoreUnknown=* -o BatchMode=yes -o LogLevel=INFO -o StrictHostKeyChecking=yes
    -o ConnectTimeout=10 -o ServerAliveInterval=5 -o ServerAliveCountMax=2
    -o ForwardAgent=no -o ForwardX11=no -o Tunnel=no
    -o PermitLocalCommand=no -o RemoteCommand=none
    -o ControlMaster=no -o ControlPath=none -o ExitOnForwardFailure=no
    -o ClearAllForwardings=no -o SessionType=default -o StdinNull=no
    -o ForkAfterAuthentication=no
    -L <a socket of the app's own>:127.0.0.1:<the port of that Bazhen> -- <destination>
    'command -v bazhen > /dev/null && exec bazhen remote app; exec "$SHELL" -lc "exec bazhen remote app"'
```

A destination has letters, digits and `._-:[]` alone, with one `@` at most, and no part of it begins
with `-`. Only a plain address may hold a `%`, as in `fe80::1%eth0`. The app adds
`SSH_ASKPASS_REQUIRE=never` to the environment, which OpenSSH knows since 8.4. The command ends as its
input is closed, and `ssh` with the command: nothing sends either a signal.

The daemon runs it for messages, this instead:

```
ssh -T -o IgnoreUnknown=* -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=10
    -o ServerAliveInterval=5 -o ServerAliveCountMax=2
    -o ForwardAgent=no -o ForwardX11=no -o Tunnel=no
    -o PermitLocalCommand=no -o RemoteCommand=none
    -o ControlMaster=no -o ControlPath=none
    -o ClearAllForwardings=yes -o SessionType=default -o StdinNull=no
    -o ForkAfterAuthentication=no -o LogLevel=INFO
    -- <destination>
    'command -v bazhen > /dev/null && exec bazhen remote mail; exec "$SHELL" -lc "exec bazhen remote mail"'
```

It gives `ssh` the environment agents get, without what starts with `BAZHEN_`, and with
`SSH_ASKPASS_REQUIRE=never` too.

</details>

<details>
<summary>What the command and the app say to each other</summary>

Each line the command prints for the app starts with `bazhen-remote `, then one JSON object. The app
skips any other line, as a shell's startup files may print something first.

```
bazhen-remote {"v":1,"greeting":{"daemonId":"host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d","port":7900,"version":"0.1.0","name":"Mac"}}
bazhen-remote {"v":1,"pass":{"pass":"…","expiresInMs":600000}}
bazhen-remote {"v":1,"refused":{"code":"revoked","message":"…"}}
```

The greeting comes at once, `name` only where one is set. The app then writes one line to the
command's input, with a random id of 32 lowercase hex digits that it makes once for this computer
and keeps, and the name the list of devices shows, which follows what the app said last:

```
{"v":1,"id":"5f0c6f0e9b7d4c21a8e3d2b1c0f9e8d7","name":"PC"}
```

It gets a pass at once, and another each time it writes that line again, as after a 401 or once a
computer slept. The newest counts. A pass is plain text on the command's output, so whoever runs as
the same user on that computer can read it. The command ends as its input does. A refusal is its
last line, with a message to show as it is, and the command then exits with a code other than 0.

`v` is a version of what the app needs of a Bazhen, not of either program. Each side speaks its own
and the one before, so the app and Bazhen may be one apart, whichever is older. The greeting says the
one Bazhen speaks, and both then write the lower of the two. Further apart, the older one is to be
updated: the app says so, or the command does, with the code `version`. The daemon's health answer
has the same `v`, for the app on the same computer, by the same rule. A daemon whose answer has none
counts as version 1.

The command and the daemon behind it may be of two builds, where Bazhen was updated and not started
again. The greeting then says the lower of theirs, and an app is let in only with a version that both
speak. Where they are two apart themselves, the command says to start the daemon again, or that
`ssh` finds an old `bazhen`. If the daemon comes back in another version, the command ends with the
code `changed`, and the app connects again.

A side ignores fields and kinds of line it doesn't know, and `v` grows only when an older side would
misread a line. The start of the line, `v`, and a refusal's `code` and `message` stay as they are in
every version, and a greeting can always be read by the version before.

</details>

## Tailscale

When the daemon host is on your tailnet, run `ssh` against its tailnet name or address. Allow the
tailnet's devices to reach port 22 of the daemon host and nothing else. The daemon's port needs no
rule at all, since it never leaves the host's loopback, and a rule for it would only invite a
mistake. As an example, to merge into your tailnet policy file, not replace it (adapt it to your
tailnet's tags and groups; the tag has to be applied to the daemon host, for example with
`tailscale up --advertise-tags=tag:bazhen-host`):

```json
{
  "tagOwners": { "tag:bazhen-host": ["autogroup:admin"] },
  "acls": [{ "action": "accept", "src": ["autogroup:member"], "dst": ["tag:bazhen-host:22"] }]
}
```

If the daemon host isn't on the tailnet and a subnet router reaches it, the destination is the
host's address on that subnet, `<daemon-host-address>:22`, and the route to it must be approved.
Don't open the tailnet to more of the host than SSH, and never put the daemon's port on the public
internet, with Tailscale Funnel or otherwise: a paired browser can do anything you can.

## When it doesn't open

| What you see                                        | Why                                                                                 |
| --------------------------------------------------- | ----------------------------------------------------------------------------------- |
| The daemon answers `host_not_allowed`               | The address in the bar isn't `127.0.0.1` or `localhost`                             |
| The browser can't connect, or the connection resets | The forward isn't running, or the daemon isn't (`bazhen status` on the daemon host) |
| `ssh` says the address is already in use            | Something on your machine holds that port; see the first point above                |
| The page asks to pair                               | This browser isn't paired at this address, or no longer is: pair it as above        |
| The page says this browser keeps nothing            | It is a private window, or set to keep no data: use another window or browser       |
