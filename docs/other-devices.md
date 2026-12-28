# Opening Bazhen from another device

Bazhen listens on `127.0.0.1` only, over plain HTTP, and never on your network. To reach it from
elsewhere, bring a way of your own to that port:

| From                         | Use                                                                         |
| ---------------------------- | --------------------------------------------------------------------------- |
| A laptop or another computer | A port forwarded over SSH: [Another computer](remote.md). Nothing to set up |
| The same, on another network | The same, through Tailscale or another VPN                                  |
| A phone or tablet            | Caddy, with HTTPS, on Bazhen's own computer: [Caddy](caddy.md)              |

**A paired device can do anything you can.** Never put Bazhen on the public internet, and let the way in
filter who reaches it, as Caddy's `remote_ip` does.

## Pairing

A browser pairs once. On Bazhen's own computer, run:

```sh
bazhen devices pair
```

Enter the code it prints on the page. The code works once, for 5 minutes. The browser then makes a key of
its own, which never leaves it, and stays paired until it goes 30 days unused. One that lost its key, as
when you clear its data, pairs again. Bazhen's own computer tells you each time a device pairs.

To see or remove devices, open Devices in Settings, or run `bazhen devices` and
`bazhen devices revoke <id>`, which also closes the views that device has open.

**Which browsers must pair:**

- one that comes over SSH, or through a proxy, always
- every browser, on Bazhen's own computer too, once `web.external_origins` names an address
- otherwise not one on Bazhen's own computer: any program or user there that reaches the port can drive
  your agents

On a computer other people log in to, have every browser pair:

```toml
[web]
pairing = "always" # or BAZHEN_PAIRING=always
```

Do the same with a forwarder that doesn't say where a request came from, such as `ssh -R` or `socat`:
Bazhen can't notice it. It notices a proxy by its header (`X-Forwarded-For`, `Forwarded` or another).

## Giving Bazhen an address

Through a proxy, name the address exactly as the browser shows it: scheme, host and any port.

```toml
[web]
external_origins = ["https://bazhen.example.com"] # or BAZHEN_EXTERNAL_ORIGINS, comma-separated
```

Bazhen accepts that address and refuses every other that isn't its own computer's. `bazhen doctor` lists
it. It has to be HTTPS: on plain HTTP anyone on the network could read along, and a browser makes no key
for such a page. The first address is where an [alert's link](programs.md#an-alert-on-your-phone) opens.

The proxy must run on Bazhen's own computer, as nothing else reaches `127.0.0.1`. Point it at Bazhen, port
7900, never at the web dev server of `make dev`, port 7901, which serves the repository's source.

## The local network

Bazhen has no listener for it. It refuses to start with `web.listen = "lan"` (or
`BAZHEN_WEB_LISTEN=lan`), `web.lan_port` or `web.lan_allow`, naming the setting: take those lines out.
