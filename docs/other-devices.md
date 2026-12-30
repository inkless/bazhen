# Opening Bazhen from another device

Bazhen listens on `127.0.0.1` only, over plain HTTP, and never on your network. To open it on a laptop, a
phone or a tablet, forward a port to it over SSH. That needs no setting in Bazhen, and it is the way we
recommend for every device:

1. On the other device, forward its port 7900 to `127.0.0.1`, port 7900, on Bazhen's computer. From a computer:

   ```sh
   ssh -N -L 127.0.0.1:7900:127.0.0.1:7900 <user>@<daemon-host>
   ```

   On a phone or tablet, an SSH app does it: see [below](#a-phone-or-tablet).

2. Open `http://127.0.0.1:7900` in the browser there.
3. [Pair](#pairing) the browser.

`<daemon-host>` is Bazhen's computer, and `<user>` your account there. 7900 is Bazhen's port unless
`bazhen status` says another. On another network, reach the computer's SSH port through Tailscale or another
VPN. [Another computer](remote.md) says more: a port that is taken, what each part of the command is for, and
the desktop app, which does all this by itself.

**A paired device can do anything you can.** Never put Bazhen on the public internet.

## A phone or tablet

Use an SSH app that can forward a local port, with a login on Bazhen's computer. Give it the forward above:
local port 7900, to `127.0.0.1`, port 7900. Keep it connected, and open `http://127.0.0.1:7900` in the browser.

This was tried with Termius, on an iPhone and an iPad. On the iPad it once paused while Safari was in front:
what was typed didn't show until one switched to Termius and back.

On an iPhone or iPad, Add to Home Screen in Safari's Share menu gives Bazhen an icon, which opens it without
Safari's bars. It keeps its own pairing, so it asks for a code even where Safari is paired. If an icon still
shows the bars, delete it and add it again. If a page opens there without a way back, close Bazhen and open it
again.

## Pairing

Every browser pairs once, on Bazhen's own computer too. There, run:

```sh
bazhen devices pair
```

Enter the code it prints on the page. The code works once, for 5 minutes. The browser then makes a key of
its own, which never leaves it, and stays paired until it goes 30 days unused. One that lost its key, as
when you clear its data, pairs again. Bazhen's own computer tells you each time a device pairs.

To see or remove devices, open Devices in Settings, or run `bazhen devices` and
`bazhen devices revoke <id>`, which also closes the views that device has open.

A browser keeps its pairing by address, port included, so always open `http://127.0.0.1:7900`.
`http://localhost:7900` works too, but it is another address, and pairs by itself.
The [desktop app](desktop-app.md) never needs to pair.

**A paired browser's key isn't kept from programs that run as the same user,** your agents included. One
that copies the key from the browser's files can do what that browser can, until you remove the device.

## A domain of your own

> **SSH is safer, and what we recommend.** Over SSH, a stranger has to get past your SSH login and then
> pairing. Through a proxy, whoever it lets in reaches the pairing page, so pairing is the only lock, and a
> mistake in the proxy's setup lets in more people than you meant. So let in only your own devices, as Caddy's
> `remote_ip` does, on your home network or a VPN, and never open it to the internet.

Bazhen can also be opened at an address of your own, through a proxy with HTTPS on Bazhen's own computer:
[Caddy](caddy.md) says how. Name the address exactly as the browser shows it: scheme, host and any port.

```toml
[web]
external_origins = ["https://bazhen.example.com"] # or BAZHEN_EXTERNAL_ORIGINS, comma-separated
```

Bazhen accepts that address and refuses every other that isn't its own computer's. `bazhen doctor` lists
it. It has to be HTTPS: on plain HTTP anyone on the network could read along, and a browser makes no key
for such a page. The first address is where an [alert's link](programs.md#an-alert-on-your-phone) opens.

The proxy must run on Bazhen's own computer, as nothing else reaches `127.0.0.1`. Point it at Bazhen, port
7900 unless `bazhen status` says another, never at the web dev server of `make dev`, port 7901, which serves the repository's source.

## The local network

Bazhen has no listener for it. It refuses to start with `web.listen = "lan"` (or
`BAZHEN_WEB_LISTEN=lan`), `web.lan_port` or `web.lan_allow`, naming the setting: take those lines out.
