# Keys and looks

To give Go to the key Mod+J, and to have Shift+Enter send what your terminal program expects, put this
in `~/.config/bazhen/config.toml`:

```toml
[keys.app] # the key an action has in place of its default: one, a list of up to 4, or false for none
goto = "mod+j"
"details.toggle" = ["mod+alt+d", "mod+alt+b"]
"fleet.toggle" = false

[keys.terminal] # what a chord sends to the terminal's program, or false to unbind
"shift+enter" = "\u001b\r"
"meta+." = false
```

Press Reload in Settings, or run `bazhen config apply`. The keys then count on every device, in terminals
already open too. The app's shortcut list shows the keys as they are now, and names each entry it
couldn't use, and why. Such an entry is skipped and never stops a start.

## Writing a chord

Modifiers (`ctrl`, `alt`, `shift`, `meta`), then a key, joined by `+`. The key is one character or a name
such as `enter`, `escape`, `space` or `f5`.

In `[keys.app]` you can also write `mod`: ⌘ on Apple's platforms and Ctrl+Shift elsewhere. It takes no
`ctrl`, `shift` or `meta` beside it. Two actions whose chords are one press on any platform are both
skipped: off Apple, `ctrl+shift+?` is `mod+/`.

A terminal's text is at most 256 bytes. At most 200 actions and 200 terminal chords are read.

## Actions

| Action                                            | Does                                                                      |
| ------------------------------------------------- | ------------------------------------------------------------------------- |
| `goto`, `needs-you`, `settings`                   | Opens Go to, Needs you, Settings                                          |
| `tasks`, `notebook`                               | Opens Tasks or the Notebook with the cursor in its search                 |
| `back`, `forward`                                 | Goes to the page before or after, as in a browser                         |
| `shortcuts`                                       | Shows the shortcut list                                                   |
| `fleet.toggle`, `details.toggle`, `dock.toggle`   | Shows or hides the list of agents, Details, or the shells beside an agent |
| `agent.previous`, `agent.next`, `agent.last`      | Goes to the agent before or after, or back to the last one shown          |
| `"project.all"`                                   | Shows the agents of all projects together. No key on a Mac                |
| `"project.1"` to `"project.9"`                    | Switches to the project at that place in your order                       |
| `shell.new`                                       | Opens a shell beside the agent shown, or a standalone one elsewhere       |
| `shell.standalone`                                | Opens a standalone shell from any page                                    |
| `shell.previous`, `shell.next`, no key by default | Goes to the shell before or after                                         |
| `agent.pin`, no key by default                    | Pins or unpins the agent shown                                            |
| `changes.toggle`, no key by default               | Shows or hides what the agent changed in the code                         |
| `page.focus`, no key by default                   | Leaves a Notebook page alone on the screen, or brings the rest back       |
| `page.reload`, no key by default                  | Loads the page anew, as Reload Page in Go to                              |
| `spending`, no key by default                     | Opens what your agents spent                                              |
| `config.reload`, no key by default                | Reloads config.toml and shows in Settings what came of it                 |
| `agent.start`, `shell.close`                      | In the [desktop app](desktop-app.md) only                                 |
| `page.find`                                       | Finds words in the file that is open. In the desktop app only             |

Back is ⌘[ on a Mac and Ctrl+Shift+[ elsewhere, and Forward has the other bracket. They work on every
page, from a terminal too, and go to the page before: a jump inside a notebook's web page is passed
over.

**Finding words in a page.** In the desktop app ⌘F, or Ctrl+Shift+F on Linux, opens a bar over the file
that is open, in the Notebook or in Details. It searches that file alone. Enter goes to the next match,
Shift+Enter to the one before, and Escape closes the bar. On Linux Ctrl+F opens it too, but in a
terminal, where that key stays the shell's. In a browser the key is the browser's own.

To go from shell to shell by a key, give the two one, as with ⌘⌥ and the arrows on a Mac:

```toml
[keys.app]
shell.previous = "mod+alt+arrowleft"
shell.next = "mod+alt+arrowright"
```

A browser on a Mac keeps those two for its own tabs, so there they work in the desktop app alone.
Elsewhere they are Ctrl+Alt+Shift with the arrow, on which GNOME moves the window to another workspace.

An action you don't name keeps its default keys, but for one you gave to another action.

## The theme

One theme counts for everything: the page on every device, the shells and the agents. Choose System,
Light or Dark in Settings, and Bazhen's colors or Gruvbox's. It changes at once, though a running Codex
keeps some of its colors until it is started again. With System, each device's page follows that device,
and terminals look as the page you last used does.

## What each device keeps

Font, text size and two key settings stay in the browser you set them in. Open Settings from the gear in
the top bar, from a phone's Fleet tab, or from Go to. A change counts at once, also in terminals already
open, and each can go back to its default. A browser that keeps no site data loses them when the page
reloads, and Settings says so.

| Setting       | Stored as             | What it takes                                                                              |
| ------------- | --------------------- | ------------------------------------------------------------------------------------------ |
| Font          | `bazhen.fontFamily`   | A font installed on that device, such as `"Iosevka Term"`                                  |
| Text size     | `bazhen.fontSize`     | 10 to 20; 14 unless set, 12 on a touch device                                              |
| Keys          | `bazhen.keyMap`       | JSON such as `{"shift+enter": "\u001b\r"}`; `null` unbinds. It wins over `[keys.terminal]` |
| Option as Alt | `bazhen.optionIsMeta` | `true` for a Mac's Option key to send Alt+letter, not the characters it types              |

**Fonts.** Terminals use JetBrainsMono Nerd Font Mono, which comes with the page, so its icons work with
nothing installed. It also draws what your own font lacks. Quote a name that isn't only letters, digits,
`-` and `_`, and leave out a generic family such as `monospace`, which would keep the bundled font from
filling in.

A font, size or key map the page can't use is named in a notice, with why, and stays stored until you
replace it.
