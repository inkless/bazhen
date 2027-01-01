# Plugins

**Not finished yet: Bazhen makes a plugin's page once, as you confirm the plugin. So far nothing in the app
asks for a new one.**

A plugin is a folder with a `plugin.toml` and one or more scripts of yours. It can do three things: say how
the links on tasks stand, pass on an alert when something needs you, or make a page.

## The folder

Put it in `~/.config/bazhen/plugins/` (`$BAZHEN_HOME/config/plugins/` if you set that). Its name is the
plugin's name: 1 to 32 of `a-z`, `0-9` and `-`.

```
~/.config/bazhen/plugins/tickets/
  plugin.toml
  links.sh
```

Bazhen looks there when it starts, and when you press **Reload** in Settings. The log then has a line for
each plugin that is new or has changed, and says in plain words why one can't be used.

You will read all of a plugin before it may run, so it must be something a person can read:

- **Up to 32 files,** in the folder and the folders in it, each at most 64 KiB of UTF-8 text with no hidden
  characters. A file's name may hold none either.
- **No links in it.** The plugin's own folder may be a link to one elsewhere, as when you keep your
  configuration in git.
- **Left out:** what starts with a dot, and `__pycache__`, `node_modules`, `target` and `venv`. They aren't
  part of the plugin and don't count.

Of the plugins that wait for you, Bazhen reads the first 16 by name, and its log says how many more there
are. Each that you confirmed or stopped is read beside them.

## Confirming and stopping

A plugin runs only once you confirmed it, on a [paired device](other-devices.md). An agent can't confirm or stop
one, and neither can a command.

1. Open Settings. Each plugin is under **Plugins**, with its folder, what it does and how it stands. A notice
   about one in Needs you leads there too.
2. Press **Read and confirm**. You see where its folder is and leads, its pages, each part with its script and
   time limit, what was left out, and every file whole under its name.
3. Read to the end of the last file. Only then can **Confirm** be pressed.

When a plugin has changed since, the button says **Read the change**. You then see the lines that changed, the
files that are new or gone, and how many are as you confirmed them. A file that changed too much to compare is
shown whole as it is now, without the lines that went. **Stop** is beside it.

- **You confirm all of it:** its name, every file with its text and whether it is a program, where its folder
  is and leads, and its `pages`. If any of that changes between your look and your press, Bazhen refuses, and
  shows it anew for you to read again.
- **What runs is a copy of its own,** which Bazhen compares with what you confirmed before each run. When you,
  an agent or a `git pull` change the folder, the copy goes on as before until you confirm the change. It goes
  on as well when the folder is deleted, renamed or can't be read.
- **Stop** starts nothing of it again until you confirm it anew. A run under way ends within its time limit. A
  stopped plugin stays in the list until you delete its folder.
- **A renamed folder is a new plugin.** The one with the old name goes on until you stop it.
- **Each time, a notice in Needs you** says what was confirmed or stopped, and on which device. Settings lists
  the latest. If you didn't make one, stop the plugin, then remove that device under Devices in Settings.
- **What a script uses outside its folder isn't covered:** what runs it, such as `python3`, that program's
  startup files and modules, commands found through `PATH`, and files it names by their full path. They can
  change without Bazhen asking you again.

An update of Bazhen may take another `api`. A plugin you confirmed for the old number then stops, and a notice
in Needs you says so. It runs again once you change its `plugin.toml` and confirm that.

The copies are in `data/plugins` in Bazhen's folder, in folders that can't be written. If you delete Bazhen's
data by hand, run `chmod -R u+w` on that folder first.

## How a script runs

- **Where:** it starts in `/`. It finds its other files by its own path, and can't write beside them.
- **With these variables of yours, and no others:** `PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`, `LANG`, `TZ`,
  `TMPDIR`, and what starts with `LC_` or `XDG_`. It always gets `BAZHEN_SOCKET` too, so `bazhen` in a script
  reaches the Bazhen that runs it. A script behind a proxy must set the proxy itself.
- **What it can read of Bazhen:** `bazhen tasks list --all --json`, `tasks show`, `agents list`,
  `projects list` and `inbox list`, each with `--json`: [what each prints](command-line.md#what-a-script-can-read).
  The last is what waits for you in Needs you. An agent is refused it, also when it tries your script by hand.
- **For how long:** at its time limit, or when Bazhen stops, Bazhen ends the script and the processes in its
  group. One that left the group, as `setsid` makes it do, goes on. If Bazhen crashes, nothing ends a run at its
  limit any more.
- **Beside others:** one part of a plugin runs once at a time, but two scripts of one plugin can run at once, so
  they must bear that if they share a file.

## plugin.toml

```toml
api = "0.1"
title = "Tickets"

[links]
run = "links.sh"
time_limit_seconds = 60
every_minutes = 5
patterns = ["https://example.atlassian.net/browse/*"]
```

| Key     | What it is                                                                                                                                              |
| ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `api`   | The number of the rules the plugin is written for, in quotes. This Bazhen takes `"0.1"` and no other. Below 1 the rules may still change with an update |
| `title` | What the plugin is called on screens: 1 to 32 characters                                                                                                |

Then come its parts, one or more. Each is a table with these keys:

| Key                  | What it is                                                                                                 |
| -------------------- | ---------------------------------------------------------------------------------------------------------- |
| `run`                | The script it runs, by its path in the folder. It starts with `#!` and is marked as a program (`chmod +x`) |
| `time_limit_seconds` | How long a run may take: 1 to 120, 10 if you leave it out                                                  |

- **`[links]`** has two more keys. `patterns` says which links it reads: web addresses in which `*` is any text
  between two slashes, and `**`, alone between two slashes or at the end, any number of such parts, none too.
  So `https://github.com/*/*/pull/*` takes a pull request and no issue, and with `/**` behind it the pages
  below a pull request too. What follows `?` or `#` in a link isn't looked at, so a pattern has neither.
  `every_minutes` says how often it reads them: 1 to 1440, 5 if you leave it out. More is under
  [How links stand](#how-links-stand).
- **`[alerts]`** and **`[page]`** have no more keys. More on them is under
  [An alert on your phone](#an-alert-on-your-phone) and [A page in the notebook](#a-page-in-the-notebook).

A key or a part that Bazhen doesn't know is refused, so a misspelt one doesn't go unnoticed.

## How links stand

A task can link to a pull request, a ticket or any address, with up to 10 short labels. You and agents set them
with `bazhen tasks link`. A plugin with `[links]` keeps them up to date, for example with "CI failing". Bazhen
only shows them: it reads nothing at an address itself, and tells no agent of a label.

**Which links a plugin gets.** Each link goes to one plugin: the first by name with a pattern that fits it. Two
plugins never read the same link. Where two can want the same, **Settings** says at the later one which goes
first. A link that no plugin wants keeps its labels.

**When it runs:**

- All its links are read every `every_minutes`, counted from the start of the last such run. They are also read
  within a minute of a start of Bazhen, and of your confirming the plugin or a change of it.
- A new link is read alone, within a minute.
- After a run that failed, the links it gave no answer for are tried again after 5 minutes, or after
  `every_minutes` if that is shorter. The others wait for their time.
- One that fails or takes long holds up no other plugin.

**When it no longer answers,** the labels stay as they were, and the task's page says when the link was last
read: after three times `every_minutes`, so 15 minutes unless you set it. For a link that no plugin wants any
more, as after **Stop**, it is 15 minutes. A link the script prints no line for counts as not read, even when
the run ended well.

### What the script gets and prints

It gets the links on its stdin, one a line, at most 100 a run. For each it knows, it prints a line with the `id`
and what changes:

```text
in:  {"id":"link_…","address":"https://…/pull/431","name":"#431","labels":[{"text":"p1","tone":"neutral"}]}
out: {"id":"link_…","labels":[{"text":"CI failing","tone":"danger"},{"text":"p1"}]}
```

- A line with the `id` alone says that the link was read and nothing is new. Print one for each link you looked
  at, or the task's page will say that it wasn't read.
- `labels` are all the link's labels from then on, so print again those you want kept. A name or a label is 1 to
  40 characters. `bazhen tasks --help` lists the tones; `neutral` is the one used if none is given.
- The last to say something wins, you, an agent or the plugin. What it says of a link it wasn't given is passed
  over.
- A line that can't be used is skipped, and the daemon's log gives its number. The other lines of a run that
  failed still count.
- Links of a finished task are read for 24 hours more.

JSON Schemas describe a line it gets, [`Link.json`](../packages/protocol/schema/Link.json), and one it prints,
[`LinksScriptAnswer.json`](../packages/protocol/schema/LinksScriptAnswer.json).

**Test it** in a terminal. `check` says why a line can't be used, and needs no running Bazhen. It looks at the
number and length of the labels, the name and the tones, but not at whether there is a link with that `id`:

```sh
echo '{"id":"link_01900000000070008000000000000000","address":"https://…"}' |
  ~/.config/bazhen/plugins/tickets/links.sh | bazhen tasks links check
```

## An alert on your phone

A plugin with `[alerts]` is run when a request needs you and no Bazhen page is in sight. Its script hands the
alert to whatever service you use; Bazhen itself sends nothing.

It gets two lines on its stdin: the project (or `Bazhen`), and what is needed.

```
web
A tool call needs your approval
```

A plugin to begin from, in `~/.config/bazhen/plugins/phone/`. Its `plugin.toml`:

```toml
api = "0.1"
title = "Phone"

[alerts]
run = "send.sh"
```

And its `send.sh`. Put your service's address in, and name the fields as it does:

```sh
#!/bin/sh
read -r project
read -r what
curl --fail --silent --show-error --max-time 8 --config "$HOME/.config/phone-key" \
  --form-string "title=$project" --form-string "message=$what" \
  https://push.example.com/send
```

The service's key belongs in no file of the plugin, as Bazhen will show you those. Put it in a file only you
can read. Make the file first, so that nobody can read it at any moment:

```sh
mkdir -p ~/.config
touch ~/.config/phone-key
chmod 600 ~/.config/phone-key
```

Then open it in an editor and write one line, with your key and the header your service wants:

```
header = "Authorization: Bearer your-key"
```

Mark the script as a program:

```sh
chmod +x ~/.config/bazhen/plugins/phone/send.sh
```

**Test it** in a terminal. This sends a real message:

```sh
printf 'Bazhen\nThis is a test alert\n' | ~/.config/bazhen/plugins/phone/send.sh
echo $?
```

1. `printf` gives the script the two lines Bazhen would give it: `Bazhen`, which it reads as the project, and
   `This is a test alert`, which it reads as what is needed.
2. The script prints what your service answers, which may be nothing.
3. `echo $?` prints `0`. Any other number is a failed run, and above it `curl` says why, such as
   `The requested URL returned error: 401` for a key that isn't right.
4. Your phone shows a message with the title `Bazhen` and the text `This is a test alert`.

Then press **Reload** in Settings, read the plugin there and confirm it. The next alert goes through it.

- **One plugin sends:** the first by name of those you confirmed with `[alerts]`. At each later one, **Settings**
  says which that is. Confirming or stopping a plugin counts from the next alert on.
- **Where there is none,** nothing is sent. What opens then isn't kept for a plugin you confirm later.
- **What it says** is only the project and the kind of request, never an agent's words, since it passes
  through a service and shows on a locked phone.
- **When it runs:** at once if no page is in sight, else as soon as none is, or after the request has
  waited 5 minutes. Runs start at least a minute apart. What comes meanwhile goes in one alert, with the
  number of requests. A request answered before then isn't in it.
- **If it fails,** the request goes with the next run, by whoever sends then. After three failed runs Bazhen
  gives that request up, and a notice in Needs you names the plugin and says how the last run ended.
- **After a restart** the daemon alerts again for what opened in the last 10 minutes and is still open. A
  Reload alerts nobody again.

## A page in the notebook

A plugin with `[page]` makes a web page of the [notebook](notebook.md), such as an overview of a project. Its
script prints the page, and Bazhen puts it in the file.

**Say where** in `config.toml`, press **Reload**, then confirm the plugin:

```toml
[plugins.status]
pages = ["website/status.html"]
```

- Each page is a project, by its name, and a file in that project's folder of the notebook. It can be in a
  folder there, such as a task's: `website/tasks/WEB-12/status.html`. That folder must be there already.
- Its name ends in `.html`, in at most 250 bytes. No name on the way starts with a dot or has a `\` in it, and
  none is a link.
- A plugin makes at most 16 pages. Where one can't be made as it is written, as when there is no such project,
  Settings says why, and the plugin can't be confirmed. Mend it, then press **Reload**.
- `pages` are part of what you confirm, each with where it is in the notebook. After a change in `config.toml`
  the old ones count until you confirm the new.
- Where two plugins name the same file, the first by name makes it, and Settings says so at the later one.

**When it is made:** as you confirm the plugin or a change of it, Bazhen makes each of its pages whose file isn't
there yet, once. One that is there stays as it is, also one that comes before the script has ended.

**The whole file is replaced at each run.** What you or an agent wrote in it is gone then, also when that file
was there before the plugin was. Keep notes of your own in a second file, outside the plugin's folder and beside
the page, and have the script read it, as the one below does.

**Every agent can read the page,** as any file of the notebook. That goes too for what the script put in it from
`bazhen inbox list`, which no agent can read by itself.

### What the script gets and prints

It gets one line of JSON on its stdin:

```text
{"project":"website","page":"/home/ann/.local/share/bazhen/notebook/projects/website/status.html"}
```

- `project` is the project's name, and `page` the whole path of the file, with links on the way resolved.
- It prints the whole page, as HTML in UTF-8, of up to 10 MiB. It doesn't write the file itself.
- A page runs no scripts of its own.
- A plugin with more pages runs once for each, one after the other.

**A run fails** when the script exits with another code than 0, takes longer than its time limit, or prints
nothing, more than 10 MiB or what isn't UTF-8. The page from before then stays as it was. Settings says how the
run ended, with what the script printed on stderr. It isn't tried again by itself.

### A script to copy

It shows a project's agents and what waits for you in it, below what is in `status-notes.txt` beside the page. It
needs Python 3.

`~/.config/bazhen/plugins/status/plugin.toml`:

```toml
api = "0.1"
title = "Status"

[page]
run = "status.py"
```

`~/.config/bazhen/plugins/status/status.py`, marked as a program with `chmod +x`:

```python
#!/usr/bin/env python3
import html
import json
import pathlib
import subprocess
import sys

asked = json.loads(sys.stdin.readline())
project, page = asked["project"], pathlib.Path(asked["page"])


def bazhen(*words):
    # Ends this script with an error where the command does.
    ran = subprocess.run(["bazhen", *words, "--json"], check=True, stdout=subprocess.PIPE)
    return json.loads(ran.stdout)


def rows(lines):
    return "".join(f"<li>{html.escape(line)}</li>" for line in lines) or "<li>None</li>"


agents = [
    f"{agent['name'] or 'No name'}: {agent['activity'] or agent['state']}"
    for agent in bazhen("agents", "list")["agents"]
    if agent["project"] == project
]
waiting = [
    need["question"] for need in bazhen("inbox", "list")["open"] if need["project"] == project
]
notes = page.with_name("status-notes.txt")
kept = notes.read_text(encoding="utf-8") if notes.exists() else ""

sys.stdout.reconfigure(encoding="utf-8")
print(f"""<!doctype html>
<meta charset="utf-8">
<title>{html.escape(project)}</title>
<h1>{html.escape(project)}</h1>
<p style="white-space: pre-wrap">{html.escape(kept)}</p>
<h2>Needs you</h2>
<ul>{rows(waiting)}</ul>
<h2>Agents</h2>
<ul>{rows(agents)}</ul>""")
```

**Test it** in a terminal, with a path in a folder that is there:

```sh
echo '{"project":"website","page":"/tmp/status.html"}' | ~/.config/bazhen/plugins/status/status.py
```

## In config.toml

A plugin needs nothing in [config.toml](configuration.md). Add an entry only for what differs:

```toml
[plugins.status]
folder = "~/work/status"
pages = ["website/status.html"]
```

- `folder` is where the plugin is, if it isn't in `plugins/`: a full path, or one under your home as `~/`. If
  `plugins/` has one of that name too, the one in `config.toml` counts.
- `pages` are the files a plugin with `[page]` makes, each a project and a path in it, of up to 200
  characters. More is under [A page in the notebook](#a-page-in-the-notebook).

A mistake here doesn't stop Bazhen from starting. `bazhen config check` names it, and Reload refuses the file
until it is mended.

## An example: how GitHub's pull requests stand

`github-links` puts a label on each link to a pull request: "CI failing", "waits for review", "ready to merge"
and so on. It needs `jq`, and `gh`, signed in.

1. **Write it into your plugins:**

   ```sh
   bazhen plugins example github-links
   ```

   It says where the folder is, and never writes over one that is there. The files are
   [plugin.toml](examples/plugins/github-links/plugin.toml) and
   [links.sh](examples/plugins/github-links/links.sh).

   To read an example without touching your plugins, have it written elsewhere. This one is then in
   `/tmp/look/config/plugins/github-links`:

   ```sh
   bazhen plugins example github-links --home /tmp/look
   ```

2. **See that `gh` is signed in:** `gh auth status`. The script asks GitHub as you, once for each link
   that isn't labelled "merged".
3. **Press Reload in Settings,** then read the plugin there and confirm it.

It replaces only labels of its own and leaves any other. A link without a name gets the number, as `#431`. If
`gh` can't read one pull request, as when it was in a repository that is gone, the run counts as failed:
Settings says so, the others get their labels, and that one is tried again every 5 minutes.

A merged pull request isn't asked about again, as that is final. If one is labelled "merged" and isn't, take
that label off and it is asked about at the next run: `bazhen tasks link <task> <address> --labels none`, or
with the labels to keep in place of `none`.

It asks about one link after another, which takes about half a second each. So about 100 links that aren't
labelled "merged" don't fit in the 60 seconds its `plugin.toml` allows: those it didn't reach are tried again
after 5 minutes. With that many, raise `time_limit_seconds`, up to 120.

## An example: how Jira tickets stand

`jira-links` puts a ticket's status on each link to it, in Jira's own words: "In progress". It is for Jira in
the cloud, at an address like `https://example.atlassian.net`. A Jira your company hosts itself signs in
another way, and isn't covered.

It needs `curl` and `jq`. If one isn't installed, the script says which.

1. **Write it into your plugins:**

   ```sh
   bazhen plugins example jira-links
   ```

   It says where the folder is, and never writes over one that is there. The files are
   [plugin.toml](examples/plugins/jira-links/plugin.toml) and
   [links.sh](examples/plugins/jira-links/links.sh).

2. **Put your site's address in both files,** in place of `https://example.atlassian.net`: in `plugin.toml`
   under `patterns`, where `/browse/*` stays behind it, and in `links.sh` after `site=`. Until you change
   `links.sh`, the script asks nothing and says so. With only `links.sh` changed, no ticket gets a label.

3. **Make a token** at <https://id.atlassian.com/manage-profile/security/api-tokens>, with **Create API
   token**. Take one without scopes: one with scopes needs another address, and doesn't work here. It lasts a
   year unless you choose less, and never more than 365 days. Copy it at once, as Atlassian shows it only
   then.

4. **Put it in a file only you can read.** Make the file first, so that nobody can read it at any moment:

   ```sh
   mkdir -p ~/.config
   touch ~/.config/jira-links
   chmod 600 ~/.config/jira-links
   ```

   Then open it in an editor and write one line, with the email you sign in to Jira with, a colon and the
   token:

   ```
   user = "you@example.com:your-api-token"
   ```

   The token belongs in no file of the plugin: Bazhen will show you those. If the file is missing, holds
   anything else or can be read by others, the script asks Jira nothing and says what to do.

5. **Test it** with the address of a ticket of yours in place of the one here. This asks your Jira:

   ```sh
   echo '{"id":"link_01900000000070008000000000000000","address":"https://example.atlassian.net/browse/LK-1"}' |
     ~/.config/bazhen/plugins/jira-links/links.sh
   ```

   It prints a line with the label. If it prints nothing, the address in `links.sh` isn't the one in your
   link, or Jira doesn't show you that ticket. Put `| bazhen tasks links check` behind it, and Bazhen says
   whether it can use the line.

6. **Press Reload in Settings,** then read the plugin there and confirm it. Its tickets get their labels within
   a minute.

The token goes to the site in `links.sh` and nowhere else, whatever address is on a task. The script asks
only for the tickets' status, up to 100 of them in one call.

What you may see later:

- **The colour** comes from the category Jira puts each status in: to do is grey, in progress blue, done
  green. Atlassian's published description doesn't list the names a script gets for these, so a grey label
  can also mean one that this script doesn't know.
- **Labels that no longer change** can mean that the token has ended. Jira then either refuses it, and the
  script says so with error 401, or answers as to a stranger, without your tickets, and the script says
  nothing. Make a new token and put it in the file.
- **A single ticket without a label** is gone, or your account may not see it, or it moved to another project
  and has a new key there. Link its new address then.
- **A label you set by hand** on such a link is replaced by the status. The link's name stays.
