# Opening Bazhen on the LAN

The daemon doesn't serve the LAN itself. It listens on `127.0.0.1` only, over plain HTTP, and has
no certificate of its own. It refuses to start with `web.listen = "lan"` (or
`BAZHEN_WEB_LISTEN=lan`), `web.lan_port` or `web.lan_allow`, naming the key, so a config written
for an earlier Bazhen's LAN listener keeps it from starting until those lines are gone.

To open Bazhen from another device on your network:

- **A phone or tablet:** run Caddy on this machine in front of the daemon, with your own domain or
  Caddy's local authority, and list the address it serves as an external origin
  ([docs/caddy.md](caddy.md)). Every browser then pairs (`bazhen devices pair`) before it reaches
  the API.
- **A laptop:** forward a port to the daemon over SSH ([docs/remote.md](remote.md)). It needs no
  proxy and no external origin.

Never forward a port to the internet, whichever route you use.
