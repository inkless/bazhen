# Updating, backing up, going back

## Update

`bazhen update` [gets the newest Bazhen, asks, and restarts into it](command-line.md#updating). Agents and
shells run on. If the new version doesn't start, the one you had runs again, with its database. Where a
service keeps starting a new version that ends each time, that takes up to two minutes. While it restarts,
leave Bazhen alone: a `bazhen stop` or `bazhen restart` from elsewhere in the new version's first seconds
counts as if it had crashed, and the update goes back.

If you built Bazhen from its source, do this in that folder instead:

```sh
git pull
make build
bazhen restart
```

It first looks whether your settings hold and the new build can open your database, and [stops
nothing](command-line.md#restarting) if not. Agents and shells run on. A Bazhen page left open says that
Bazhen was updated: press Reload there. If you use the desktop app, run `make desktop-app` again, close
it and open it anew. Terminals already open keep the build they started on until they close.

Where Bazhen is [a service](service.md), these commands go through it, and it
starts the new build from the same folder. If a newer Bazhen needs another file for the service, its first
start writes it and says so. If the program is gone from where the service starts it, as after a
change of Node versions, `bazhen doctor` says so: run `bazhen service install` again.

If the new build changes the database, it first saves a copy beside it,
`bazhen-before-upgrade-<UTC time>.db`, readable by you alone. If it can't, as on a full disk, it changes
nothing and refuses to start, saying why. An upgrade that fails is undone whole. With a big database
`bazhen restart` may stop waiting after two minutes; `bazhen status` says when the daemon answers.

Where `bazhen update` or `bazhen rollback` went back from a version that had changed the database, that
version's database stays beside the one in use, as `bazhen-set-aside-<UTC time>.db`. Bazhen never deletes it.
Delete it once you miss nothing. An agent opened in the seconds before an update went back is ended by the old
version as it starts, as that one doesn't know it; a shell opened then [runs on, unseen](#then).

If the way back fails, as on a full disk, it says why, and Bazhen stays stopped. Nothing is lost: put right
what it names and run `bazhen start`, or `bazhen rollback`. If the computer went off in the middle of it,
`bazhen start` may refuse to open the database: `bazhen update` or `bazhen rollback` then finishes the way
back, also without a network.

`bazhen update` holds off only the Bazhen it installed. Two homes (`BAZHEN_HOME`) on one install change
version together, at the next start of each, and going back looks after the database of the one you updated.
Another install on the same data folder, such as one built from source, isn't held off: don't start it
during an update.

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

## Have the newer database again

After `bazhen rollback`, `bazhen update` brings the newer version alone. It goes on with the database that the
older one used. To have what it had recorded before you went back, and **lose what Bazhen recorded since**:

1. `bazhen update`, until the newer version is the one that is installed. Then `bazhen stop`.
2. Move `bazhen.db`, and `bazhen.db-wal` and `bazhen.db-shm` if they exist, to another folder. Leave none
   behind.
3. Copy the `bazhen-set-aside-<UTC time>.db` that `bazhen rollback` named to `bazhen.db`, and `bazhen start`.

[What to do then](#then) holds here too, for what came after you went back.

## Go back to an older build

`bazhen update` does this by itself where the new version doesn't start. Where it ran and you want the older
one all the same, [`bazhen rollback`](command-line.md#going-back) goes back. It says beforehand what is lost.
A message that wasn't delivered yet when the copy was made may come a second time after it. If you turned
messages off for a computer since, those that waited for it then are sent once you turn them on again.

By hand it is needed only for a build from source, for one that Homebrew, npm or Cargo installed, and for a
version older than the one before. An older build may refuse to open a database that a newer one changed. You
then put the copy from before the upgrade in place, and **lose everything Bazhen recorded since.**

**First,** while the newer build still runs, close the terminals you opened since. For any you leave, note
the pid that `bazhen doctor` prints: the older build may be unable to say it.

1. Stop the daemon: `bazhen stop`.
2. Move `bazhen.db`, and `bazhen.db-wal` and `bazhen.db-shm` if they exist, to another folder. Leave none
   behind.
3. Copy the copy to `bazhen.db`. The older build names the newest one it can open when it refuses to start.
   One too old to name any needs the newest from before the upgrade. If `bazhen rollback` was cut short, that
   copy may hold already what you revoked or stopped since. It is still the right one, and running
   `bazhen rollback` again is right too. Leave alone a `bazhen-untouched-<UTC time>.db`: it is the copy
   without that.
4. Have the older build be the one that is installed. Where `bazhen install`, `bazhen update` or the desktop
   app put it there, turn the link, here to 0.1.0; a start of any version there runs the one it leads to:

   ```sh
   ln -sfn 0.1.0 ~/.local/share/bazhen-versions/current
   ```

   If you built it from source, build the older one; if a package manager installed it, have that install it.

5. Start it: `bazhen start`.

### Then

Bazhen knows nothing of what came after the copy:

- **Revoke again each device you revoked since** (`bazhen devices revoke <id>`). Until you do, it can get
  back in.
- **An agent opened since is ended as the older build starts,** with what runs in it.
- **A shell opened since runs on, unseen, until you end it.** Check that the pid you noted is still a
  `bazhen-holder` (`ps -p <pid> -o args`), then end it with `kill <pid>`, which hangs the terminal up as
  closing its window does. [What can outlive that](holder.md#what-closing-a-terminal-ends).
- Reload each Bazhen page left open.

## The file a release is found by

This is for whoever makes a release. Each installed Bazhen gets this file once a day, from
`https://github.com/inkless/bazhen/releases/latest/download/latest.json`, so the newest release that isn't
marked as a pre-release has it among its files, under the name `latest.json`:

```json
{
  "version": "0.3.0",
  "date": "2027-02-14",
  "news": ["Update Bazhen with one press.", "Agents start twice as fast."],
  "holder": "1.0"
}
```

| Field     | What it says                                  | Its form                                                                                                    |
| --------- | --------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| `version` | the version of the release                    | `0.3.0` or `0.3.0-beta.2`: no `v` before it, no zero before a number, five digits a number at most          |
| `date`    | the day its files were made                   | a day of the calendar, as `2027-02-14`                                                                      |
| `news`    | what is new, for people who use Bazhen        | none to five lines of plain text, 1 to 200 characters each, with no space at an end and no hidden character |
| `holder`  | the oldest holder protocol the version speaks | two numbers, as `1.0`                                                                                       |

The file is UTF-8, 16 KB at most.

**A field never changes its meaning, and none is ever taken away:** every Bazhen that was ever released
reads this file, the oldest too. What is new goes in a field of its own, which older ones pass over.

**One field that isn't of its form makes the whole file count for nothing.** People then hear of no new
version, and only `bazhen doctor` says why. So [a release's run](releasing.md) reads the file with the code
that every Bazhen reads it with, `Latest::read` in `crates/bazhen-protocol/src/latest.rs`, before there is a
draft.

A beta comes before its release: 0.3.0-beta.2 is older than 0.3.0. GitHub passes over what is marked as a
pre-release, so nobody hears of a beta that is marked so.

## The files a release is made of

This too is for whoever makes a release. A Bazhen that gets one makes each address from the version alone,
so the names are always these, here for 0.3.0:

- The tag is `v0.3.0`; a beta's is `v0.3.0-beta.2`.
- `bazhen-0.3.0-<system>.tar.gz` for each system, as `make release-archive` makes it: 200 MB at most. The
  systems are `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` and `aarch64-apple-darwin`.
- `SHA256SUMS`, as `sha256sum` prints it: a line for each file with its hash, two spaces and its name, 16 KB
  at most.

A release also has the desktop app's files, which no installed Bazhen gets by itself.

**What an archive holds is read by an older Bazhen,** so this stays as it is:

- Every release has these six files: the four programs, `licences.txt` and `install.json`.
- It may have more, 32 in all and 1 GB unpacked. Each is a plain file beside the six, its name in small
  letters, digits, `.`, `-` and `_`, beginning with a letter or a digit. One marked as to be run can be run
  in the install too.
- A folder in it, a link or any other name has the older Bazhen refuse the whole archive, and so has
  anything after its one gzip stream.

## What one version asks of another

An update has two versions work together, and either may be the older one. So from 0.1.0 on this stays as it
is, and what is new comes beside it:

- Each version's folder in `~/.local/share/bazhen-versions` has the daemon's program as `bazhen-daemon`, and
  the link `current` leads to the folder of the one in use.
- **A start gives way to the installed version.** Once a daemon in such a folder has its locks, and before it
  opens the database, it looks where the link leads. If that is another version, it becomes that one's
  `bazhen-daemon`, as the same process, with the same arguments and `--instead` after them. One that was
  started with `--instead` never does so again.
- What it hands over: the arguments, `--session` among them, and its environment, with the record of the start
  in `BAZHEN_CAPTURE`.
- `bazhen-daemon fits` prints a line of JSON: its `version`, the `holder` protocols it speaks, and what the
  `database` is to it: `new`, `opens`, `changes` or `tooNew`. With `tooNew` comes `copy`, the newest copy it
  could open, if there is one.
- `bazhen-daemon put-back [<copy>]` puts that copy in the database's place if it can't open the database. It
  prints a line of JSON with `aside`, where the other is then, or `null` where nothing had to move. It ends
  with 75 where another Bazhen has the locks.
