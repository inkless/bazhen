# Updating, backing up, going back

## Update

In the folder you built Bazhen in:

```sh
git pull
make build
bazhen stop
bazhen start
```

Agents and shells run on. A Bazhen page left open says that Bazhen was updated: press Reload there. If you
use the desktop app, run `make desktop-app` again, close it and open it anew. Terminals already open keep
the build they started on until they close.

If the new build changes the database, it first saves a copy beside it,
`bazhen-before-upgrade-<UTC time>.db`, readable by you alone. If it can't, as on a full disk, it changes
nothing and refuses to start, saying why. An upgrade that fails is undone whole. With a big database
`bazhen start` may stop waiting after two minutes; `bazhen status` says when the daemon answers.

It keeps the last three copies, each about as big as the database, and an upgrade needs room for one more
and for its own changes. A copy also holds what was since erased from the database, so if something must be
gone, delete the copies too, and `bazhen-before-upgrade.partial` if it is there.

## Back up

The notebook and `~/.config/bazhen` are plain files, which any backup program can copy. **Don't copy the
database as a file while Bazhen runs:** the newest changes are in `bazhen.db-wal`, and a copy without them
looks whole and isn't. Have `sqlite3` do it, which is safe. `umask` keeps the copy readable by you alone:

```sh
(umask 077 && sqlite3 ~/.local/share/bazhen/bazhen.db ".backup '$HOME/bazhen-backup.db'")
```

To restore it, do steps 1 to 3 below with that file, then `bazhen start`. What came after the copy is lost,
and [what to do then](#then) holds here too.

## Go back to an older build

An older build may refuse to open a database that a newer one changed. You then put the copy from before
the upgrade in place, and **lose everything Bazhen recorded since.**

**First,** while the newer build still runs, close the terminals you opened since. For any you leave, note
the pid that `bazhen doctor` prints: the older build may be unable to say it.

1. Stop the daemon: `bazhen stop`.
2. Move `bazhen.db`, and `bazhen.db-wal` and `bazhen.db-shm` if they exist, to another folder. Leave none
   behind.
3. Copy the copy to `bazhen.db`. The older build names the newest one it can open when it refuses to start.
   One too old to name any needs the newest from before the upgrade.
4. Start the older build.

### Then

Bazhen knows nothing of what came after the copy:

- **Revoke again each device you revoked since** (`bazhen devices revoke <id>`). Until you do, it can get
  back in.
- **A terminal opened since runs on, unseen, until you end it.** Check that the pid you noted is still a
  `bazhen-holder` (`ps -p <pid> -o args`), then end it with `kill <pid>`, which hangs the terminal up as
  closing its window does. [What can outlive that](holder.md#what-closing-a-terminal-ends).
- Reload each Bazhen page left open.
