# Programs you confirm

Bazhen can run a script of yours by name, but only once you have read and confirmed its text on a paired
device. It runs two by itself: `notify`, when something needs you, and `links`, every few minutes.

1. Name the script in [config.toml](configuration.md), and press Reload in Settings:

   ```toml
   [programs.notify]
   file = "~/bin/notify"
   time_limit_seconds = 10
   ```

   It is a UTF-8 text file of at most 64 KiB that starts with `#!` and holds no hidden characters.

2. In a paired browser, open Settings and press **Read and confirm** under Programs. Confirm can be
   pressed once the end of the text has been on screen.
3. Press **Try** to run it once, and see how it ended and what it printed. `notify` gets a sample alert;
   any other program gets no input.

## What a confirmation covers

You confirm the script's text, its path and its time limit. Bazhen keeps a copy and runs that:

- **An edit to the file changes nothing by itself.** Settings shows what changed, and the text you
  confirmed still runs until you confirm the new one.
- **Removing the entry from `config.toml` doesn't stop a confirmed program.** Only **Stop**, in Settings,
  does. A run under way then ends within its time limit.
- **What the script uses isn't covered:** what runs it, such as `python3`, that program's startup files
  and modules, and commands found through `PATH`. They can change without Bazhen asking you again.
- **Files beside the script aren't found.** The copy lies alone in a folder of Bazhen's and starts in `/`.
  Name other files by their full path. What is written beside the copy is removed later.
- **It gets few variables:** `PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`, `LANG`, `TZ`, `TMPDIR`, and what
  starts with `LC_` or `XDG_`. A script behind a proxy must set the proxy itself.

At the time limit, or when the daemon stops, Bazhen ends the script and the processes in its group. One
that left the group, as `setsid` makes it do, goes on. If the daemon crashes, nothing ends a run at its
limit any more.

Each confirmation and stop shows in Needs you with the device it came from, and Settings lists the
latest. If you didn't make one, stop the program, then remove that device under Devices in Settings.

## An alert on your phone

Confirm a program named `notify`, and Bazhen runs it when a request needs you and no Bazhen page is in
sight. The script hands the alert to whatever service you use; Bazhen itself sends nothing.

It gets three lines on its stdin: the project (or `Bazhen`), what is needed, and a link to the request.

```
web
A tool call needs your approval
https://bazhen.example.com/needs-you#attn_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d
```

A script that posts them, to save as `~/bin/notify`. Name the fields as your service does:

```sh
#!/bin/sh
read -r project
read -r what
read -r link
curl --fail --silent --show-error --max-time 8 \
  --form-string "title=$project" --form-string "message=$what" --form-string "url=$link" \
  https://push.example.com/send
```

A script that must log in should read its key from a file only you can read: Settings shows the text you
confirm.

- **The link** starts with the first address in `web.external_origins`, so put the one your phone opens
  first. With none set, the line is empty. The link holds no key: a browser that isn't paired gets the
  pairing form.
- **What it says** is only the project and the kind of request, never an agent's words, since it passes
  through a service and shows on a locked phone.
- **When it runs:** at once if no page is in sight, else as soon as none is, or after the request has
  waited 5 minutes. Runs start at least a minute apart. What comes meanwhile goes in one alert, with the
  number of requests and a link to the list. A request answered before then isn't in it.
- **If it fails,** the request goes with the next run. After three failed runs Bazhen gives that request
  up, and a notice in Needs you says how the last one ended.
- **After a restart** the daemon alerts again for what opened in the last 10 minutes and is still open.

## Labels on a task's links

A task can link to a pull request, a ticket or any address, with up to 5 short labels. You and agents set
them with `bazhen tasks link`. A program named `links` can keep them up to date, for example with "CI
failing". Bazhen only shows them: it reads nothing at an address and tells no agent of a label.

For GitHub pull requests there is a script ready to use, which needs `gh` and `jq`
([links-github.sh](examples/links-github.sh)):

```sh
bazhen tasks links example > ~/bin/links
chmod +x ~/bin/links
```

```toml
[programs.links]
file = "~/bin/links"
time_limit_seconds = 60 # it asks about many links in one run
```

### Write your own

Every 5 minutes, and within a minute of a link being added, the program gets the links on its stdin, one a
line, at most 100 a run. For each it knows, it prints a line with the `id` and what changes:

```text
in:  {"id":"link_…","address":"https://…/pull/431","name":"#431","labels":[{"text":"p1","tone":"neutral"}]}
out: {"id":"link_…","labels":[{"text":"CI failing","tone":"danger"},{"text":"p1"}]}
```

- `labels` are all the link's labels from then on, so print again those you want kept. A name or a label is
  1 to 40 characters. `bazhen tasks --help` lists the tones; `neutral` is the one used if none is given.
- A task's row shows the first label of each of its first 3 links; its page shows them all.
- The last to say something wins, you, an agent or the program. A link it doesn't answer for stays as it
  was. After 15 minutes without an answer for one it knew, the task's page says when it was last read.
- A line that can't be used is skipped, and the daemon's log gives its number. The other lines of a run
  that failed still count.
- Links of a finished task are read for 24 hours more.

JSON Schemas describe a line it gets, [`Link.json`](../packages/protocol/schema/Link.json), and one it
prints, [`LinksScriptAnswer.json`](../packages/protocol/schema/LinksScriptAnswer.json).

**Test it** in a terminal. `check` says why a line can't be used, and needs no running Bazhen. (Try, in
Settings, gives the program no links.)

```sh
echo '{"id":"link_01900000000070008000000000000000","address":"https://…"}' |
  ~/bin/links | bazhen tasks links check
```

**One script can call others,** so yours can answer for tickets and leave pull requests to the example. Name
each by its full path. What it calls isn't part of what you confirm:

```sh
#!/bin/sh
links=$(cat)
printf '%s\n' "$links" | "$HOME/bin/links-github.sh"
printf '%s\n' "$links" | "$HOME/bin/links-tickets"
```
