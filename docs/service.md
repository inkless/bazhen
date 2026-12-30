# Start with the computer

On Linux with systemd:

    bazhen service install

It writes one file, `~/.config/systemd/user/bazhen.service`, and needs no password. Systemd then starts
Bazhen with the computer, and again a second after a crash; after four crashes in a minute Bazhen stays
down until you run `bazhen start`. No stop, crash or removal of the service ends an agent or a shell.

- **Before you log in,** it starts only with lingering on, a setting of your whole account: see
  [What a logout ends](terminals.md#what-a-logout-ends). The install asks a person at a terminal about it,
  and never changes it without their yes.
- **`bazhen start` and `bazhen stop`** go through the service. `bazhen service status` and `bazhen doctor`
  say how it stands.
- **Variables:** the service keeps `BAZHEN_HOME`, `BAZHEN_PORT`, `BAZHEN_NOTEBOOK`,
  `BAZHEN_EXTERNAL_ORIGINS`, `BAZHEN_CLAUDE_PERMISSION_MODE` and the `XDG_…_HOME` folders as the install was
  given them. A later install keeps those it isn't given, and names each one it changes. A `bazhen start`
  that is given another value doesn't use the service: that Bazhen has only what this start was given, and
  the start says so. What is in config.toml needs no new install.
- **Before a restart** the install checks your settings, and that systemd can read the file. Where
  something is wrong it says so, changes nothing, and the Bazhen that runs stays up.
- **Your own additions** to the file belong in `systemctl --user edit bazhen`, which Bazhen leaves alone.
- **To take it away:** `bazhen service remove`. Bazhen runs on until you stop it. Don't delete the file by
  hand while Bazhen runs: systemd would then end shells and agents with it, so `bazhen stop` refuses until
  you ran `bazhen service remove`.

There is one service for an account, for one home. On a Mac, Bazhen can't start with the computer yet.
