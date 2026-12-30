# The Notebook

Agents write their plans, notes and hand-offs to files, and can make a web page to show you something. The
Notebook is where you read all of it, on any device that reaches Bazhen. For example, ask an agent:

> Put the three designs side by side in a web page in your task's folder, with what each costs.

The page is then in the Notebook, under that task. You read there and don't write: to change a file, ask the
agent, or open [the file itself](data.md#the-notebooks-files) in an editor.

## Find a page

- **Latest or folders.** The first page shows what was written last, by task and day, or the folders.
- **Opened last.** The last five pages you opened stand on top, the same on every device. Clear forgets them.
- **Search** looks for every word in two places, each a list of its own. _Names_ has the tasks, folders and
  files that are called so, at any depth and of any kind: exactly so first, then the newest. _In the text_
  has what notes (`.md`), web pages and `.txt` files say. `"In quotes"`, words are found only as they stand.
  The dashes and spaces of a name don't count: `foobar` finds `foo-bar-notes.md` too, after the names that
  have it as it is typed, and after those `foo/bar-notes.md`, where it runs on from a folder's name into
  the file's. Where nothing has the words, names that are like them stand there, so `mermiad` finds
  `mermaid.html`. Go to finds names in the same way.
  A search reads the files each time, for 3 seconds at most, and says how many it didn't look in, as too
  large or for want of time.
- **Narrow it** to a project, a kind of file or a time.
- **From its task or agent.** A task lists the files in its folder, and an agent's Details list those of its
  task and of [the folder of its own](presets.md#write-your-own), if it has one, each to open beside its
  terminal. Details list the five written last: to keep a page you read all day on top of them, open it
  there and press its pin. It stays there on every device until you press the pin again.

The `notebook` key, Mod+P, opens it with the cursor in the search: ⌘P on a Mac, Ctrl+Shift+P elsewhere
([Keys](keys.md)).

## Read a page

Markdown, web pages, pictures (PNG, JPEG, GIF, WebP) and any other text open in the app, with the files of
the same folder beside them. A link from one file to another works, and one to a site opens in a tab, or
from the desktop app in your browser.

Agents write these pages, so a web page runs no script and loads nothing from the network: it shows its own
styles, and pictures that are files of the notebook. A text of over 1 MiB isn't shown, nor a web page or
picture of over 10 MiB. A web page that can't be shown has a link that opens it in the browser.

Folders that tools fill, `node_modules`, `__pycache__`, `venv` and `target`, are grey under Folders and
don't open. Search and the lists leave them out, though a link to a file in one still opens it. Names that
start with a dot show nowhere.

## Old versions of files

Any agent of a project can change its files. To be able to see a wrong change, have Bazhen keep old
versions. It keeps none unless `config.toml` says so:

```toml
[[keep]]
files = "**/handoff.md"
to = "handoffs/{date}.md"
when = "changed"

[[keep]]
files = "**/standing-decisions.md"
to = "old-decisions/{date}.md"
when = "changed"
```

- `files` is a pattern in the notebook. Its last part is a file's name. Before it, `*` stands for any part
  of a folder's name, and `**` for any folders.
- `to` is a folder beside the file, and a name with `{date}`, the day by this computer's clock. No two rules
  share one.
- `when` is `changed`, which adds each version to its day's file, or `daily`, which keeps only each day's
  last one: what was cut on the day it was written is then lost.

Bazhen looks once a minute, and keeps a version once it is five minutes old, so one written over sooner is
lost. It doesn't keep a file over 1 MiB, or a version that would take its day's file over 16 MiB; the log
says so. Links, folders whose name starts with a dot, and `node_modules`,
`__pycache__`, `venv` and `target` aren't looked in. Nothing is ever deleted from these folders.
Once a rule is gone, its copies show in the Notebook as any other file.
