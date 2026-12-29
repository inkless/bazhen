# Plugins

**Not finished yet: you can confirm and stop a plugin in Settings, but Bazhen runs no part of one so far:
no `[links]`, no `[alerts]` and no `[page]`.** Until then, [programs](programs.md) do this work.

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
- **Each time, a notice in Needs you** says what was confirmed or stopped, and on which device.

What a script reads or runs outside its folder isn't covered.

A script starts in `/`, with few of your variables and always with `BAZHEN_SOCKET`. It finds its other files
by its own path, and can't write beside them. One part of a plugin runs once at a time, but two scripts of one
plugin can run at once, so they must bear that if they share a file.

An update of Bazhen may take another `api`. A plugin you confirmed for the old number then stops, and a notice
in Needs you says so. It runs again once you change its `plugin.toml` and confirm that.

The copies are in `data/plugins` in Bazhen's folder, in folders that can't be written. If you delete Bazhen's
data by hand, run `chmod -R u+w` on that folder first.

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
  between two slashes and `**` any text at all. So `https://github.com/*/*/pull/*` takes a pull request and no
  issue. What follows `?` or `#` in a link isn't looked at, so a pattern has neither. `every_minutes` says how
  often it reads them: 1 to 1440, 5 if you leave it out.
- **`[alerts]`** and **`[page]`** have no more keys.

A key or a part that Bazhen doesn't know is refused, so a misspelt one doesn't go unnoticed.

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
  characters.

A mistake here doesn't stop Bazhen from starting. `bazhen config check` names it, and Reload refuses the file
until it is mended.

## An example: how Jira tickets stand

`jira-links` puts a ticket's status on each link to it, in Jira's own words: "In progress". It is for Jira in
the cloud, at an address like `https://example.atlassian.net`. A Jira your company hosts itself signs in
another way, and isn't covered. As with any plugin, Bazhen can't run it yet, but you can set it up and test it
in a terminal.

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
