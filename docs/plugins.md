# Plugins

**Not finished yet: Bazhen reads your plugins and says in its log what it found, but you can't confirm or
run one so far.** Until then, [programs](programs.md) do this work.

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

Bazhen reads the first 16 plugins by name, and its log says how many more there are.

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
