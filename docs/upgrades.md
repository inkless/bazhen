# Updating, backing up, going back

## Update

In the folder you built Bazhen in:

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
| `date`    | the day it was released                       | a day of the calendar, as `2027-02-14`                                                                      |
| `news`    | what is new, for people who use Bazhen        | none to five lines of plain text, 1 to 200 characters each, with no space at an end and no hidden character |
| `holder`  | the oldest holder protocol the version speaks | two numbers, as `1.0`                                                                                       |

The file is UTF-8, 16 KB at most.

**A field never changes its meaning, and none is ever taken away:** every Bazhen that was ever released
reads this file, the oldest too. What is new goes in a field of its own, which older ones pass over.

**One field that isn't of its form makes the whole file count for nothing.** People then hear of no new
version, and only `bazhen doctor` says why. So check the file before it is published, with the code that
reads it: `Latest::read` in `crates/bazhen-protocol/src/latest.rs`.

A beta comes before its release: 0.3.0-beta.2 is older than 0.3.0. GitHub passes over what is marked as a
pre-release, so nobody hears of a beta that is marked so.

## The files a release is made of

This too is for whoever makes a release. A Bazhen that gets one makes each address from the version alone,
so the names are always these, here for 0.3.0:

- The tag is `v0.3.0`; a beta's is `v0.3.0-beta.2`.
- `bazhen-0.3.0-<system>.tar.gz` for each system, as `make release-archive` makes it: 200 MB at most. The
  systems are `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` and `aarch64-apple-darwin`.
- `SHA256SUMS`, as `sha256sum bazhen-*.tar.gz` prints it: a line for each archive with its hash, two spaces
  and its name, 16 KB at most.

**What an archive holds is read by an older Bazhen,** so this stays as it is:

- Every release has these six files: the four programs, `licences.txt` and `install.json`.
- It may have more, 32 in all and 1 GB unpacked. Each is a plain file beside the six, its name in small
  letters, digits, `.`, `-` and `_`, beginning with a letter or a digit. One marked as to be run can be run
  in the install too.
- A folder in it, a link or any other name has the older Bazhen refuse the whole archive, and so has
  anything after its one gzip stream.
