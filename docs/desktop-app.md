# The desktop app

```sh
make desktop-app
```

This builds a window for Bazhen on the Linux or Mac computer you run it on, and installs it for you
alone, with no `sudo`: in `~/.local/share` with an entry in your app launcher, or in `~/Applications` on
a Mac. Run it again after an update. `make desktop-app-remove` takes the app away.

It shows the Bazhen that runs on the same computer, which it finds by itself, whoever installed it.
It never asks for a pairing code: Bazhen lets it in over the local socket, one app at a time, so it
isn't among your paired devices.

It can show the Bazhen of your other computers too, over your own `ssh`. Add one in Settings, under
Computers, and a strip at the left switches between them. They are edited, put in order and
removed in the same place:
[The desktop app on another computer](remote.md#the-desktop-app-on-another-computer).

## Setting Bazhen up and starting it

An app that brings Bazhen's programs along starts the Bazhen this computer has, or offers to set one up. One
you built with `make desktop-app` brings none: start Bazhen in a terminal, with `bazhen start`.

- **Set up** puts the programs in `~/.local/share/bazhen-versions`, a folder for each version, and starts
  Bazhen. It needs no password. With its box ticked you also have `bazhen` in your terminals, as
  `~/.local/bin/bazhen`. Another program or link of that name there stays as it is. From then on Bazhen
  [looks for updates](configuration.md#updates) once a day, until you turn that off in Settings.
- **Each time you open the app** it starts the Bazhen it set up, if none runs. Without one of its own it
  asks your login shell for a `bazhen`, as Homebrew, npm or you may have put there, and starts that one.
  Nothing is copied then. A shell that gives no answer within 10 seconds is said on the page that offers
  to set Bazhen up, as there may be one all the same.
- **Once it is open** it starts none by itself, so `bazhen stop` holds. The window then says that Bazhen
  isn't running, with a button that starts it, found in the same way.
- **Closing or removing the app** ends nothing: Bazhen, its agents and terminals run on.

Settings says under This Bazhen which one runs, who installed it and where it is.

The app starts Bazhen as your login shell would:
[Started by the desktop app](configuration.md#started-by-the-desktop-app).

## The app as one file

There is nothing to download yet. `make release-archive` and then `make desktop-files` pack the app with
Bazhen's programs in it into `target/desktop/`: on Linux as a .deb and an AppImage, on a Mac with Apple's
own processor as a .dmg and a .zip. Built on the oldest Linux it is for, Ubuntu 22.04, it runs on newer
ones too; the Mac's is for macOS 13 and later.

- **The .deb** puts the app in `/opt/Bazhen`, with an entry in the launcher. On Ubuntu 24.04 and later it
  also brings the AppArmor profile that the app's sandbox needs.
- **The AppImage** needs `fusermount3`, from the package `fuse3`, which Ubuntu's desktop has; without it
  only a terminal says so. It adds no entry to the launcher. Where the system refuses its sandbox, as
  Ubuntu 24.04 does, a window says that this computer needs the .deb.
- **Removing the package** takes away the app, its entry and its profile. What is yours stays, and Bazhen
  runs on: the programs in `~/.local/share/bazhen-versions`, the link `~/.local/bin/bazhen`, Bazhen's own data,
  and the app's in `~/.config/Bazhen`.
- **The .dmg** opens a window with Bazhen and a link to Applications, to drag it to. The .zip holds the
  same app. A release's are signed, and checked by Apple. Those you build yourself aren't, so a Mac that
  downloaded one refuses to open it. Deleting the app leaves the same as removing the package, with the
  app's own data in `~/Library/Application Support/Bazhen`.
- **The microphone on a Mac:** the first time a program in a terminal wants it, such as Claude Code's
  `/voice`, the Mac asks whether Bazhen may use it. Bazhen's own page never does.
- **Beside an app of `make desktop-app`** on Linux you see one Bazhen in the launcher, the one you
  built, until `make desktop-app-remove`. Both have the same data, and only one runs at a time.

The licences are in the app's folder: Bazhen's own and the font's in `resources/`, those of Bazhen's
programs in `resources/bazhen/licences.txt`, and Electron's and Chromium's beside the program as
`LICENSE.electron.txt` and `LICENSES.chromium.html`. On a Mac all are in `Contents/Resources`. In an
AppImage, `--appimage-extract` unpacks them, with those of its own runtime in `licences-appimage/`.

## Keys a browser tab can't have

|                             | Linux                    | Mac                |
| --------------------------- | ------------------------ | ------------------ |
| Start an agent              | Ctrl+Shift+N             | ⌘N                 |
| New shell                   | Ctrl+Shift+T             | ⌘T                 |
| Close the shell you're in   | Ctrl+Shift+W             | ⌘W                 |
| The computer at that place  | Ctrl+Alt+1 to 9          | ⌘⌥1 to 9           |
| Find words in this page     | Ctrl+Shift+F             | ⌘F                 |
| Zoom in, out, back to plain | Ctrl with +, - or 0      | ⌘ with +, - or 0   |
| Closing the window          | Quits; what runs goes on | Hides it; ⌘Q quits |

- **New shell** opens one beside the agent shown, and on any other page a standalone one. In a tab it is
  Ctrl+Shift+\ or ⌘\. Ctrl+Alt+Shift+T or ⌘⌥T opens a standalone one from any page, in a tab too.
- **Back and forward** are Ctrl+Shift+[ and ], or ⌘[ and ⌘], in a tab as here. On Linux Alt+Left and
  Right do the same, outside a terminal or a text field.
- **In a notebook's web page** the app's keys go on working once you clicked in it. In a tab the browser
  has your keys there, and its own go back: ⌘[ or Alt+Left.
- **Finding words** works in a file that is open, in the Notebook or in Details. On Linux Ctrl+F does it
  too, outside a terminal. In a tab the browser finds them.
- **The computers' keys** go by the strip's order, which you change by dragging. They count once you
  added one; until then a terminal's program gets them. Settings has buttons that move and remove one without a mouse.
- **Closing a shell** asks first while a program runs in it, and never closes an agent.
- **On Linux**, Alt+K also opens Go to, and Alt+1 to 9 switch to the project at that place and
  Alt+0 to all projects, so a terminal's program no longer gets them. In a vi mode, where Alt+K is Esc then k, press the two one
  after the other, or give `goto` another key.
- **A zoom key you give to an action** no longer zooms. On a Mac, `"project.all" = ["meta+0"]` under
  `[keys.app]` has ⌘0 show all projects. Each computer in the window goes by its own `config.toml`.
- Ctrl+N, Ctrl+T and Ctrl+W reach the terminal.

To change the first three, see `agent.start`, `shell.new` and `shell.close` in [Keys](keys.md).

## The menu on a Mac

| Item               | In     | Does                                                                   |
| ------------------ | ------ | ---------------------------------------------------------------------- |
| Settings…          | Bazhen | Opens the Settings of the computer shown                               |
| Manage Computers…  | Bazhen | Opens the list of your computers, in the Settings of this one          |
| Reload config.toml | Bazhen | Reloads the file on the computer shown, and says what came of it there |
| Reload Page        | View   | Loads the page of the computer shown anew. Agents and terminals run on |

None has a key, so a terminal loses none. On Linux there is no menu: Settings and both reloads are in
Go to, as they are in a browser. A phone has no button for Go to: there use the browser's own reload, and
Reload in Settings.

## Notifications

The app tells you of a request that needs you while its window is out of sight, and a click on the
notification opens Needs you. On a Mac that goes on after you close the window, which only hides it, and
ends when you quit with ⌘Q. If none show there, allow them for Bazhen in System Settings → Notifications.

On Linux Bazhen shows its own too, also with the app closed: see
[Desktop notifications](configuration.md#desktop-notifications).

## When something is off

**A page of the notebook opens in your browser.** The app does that with a web page it can't show. That
browser needs no pairing for it: the link lets it read that one file, for a minute.

**Your Linux dock still shows the app's old icon after an update.** Sign out and in: a dock may keep the
icon it has drawn until then.

**The window says Bazhen is too old.** Bazhen has to be as new as the window:
[update it](upgrades.md) too.

**The page hangs.** Close the app and open it again: ⌘Q on a Mac, where closing the window only hides it.
Agents and terminals run on. Reload Page, in the View menu on a Mac, brings back a page that is slow, but not
one that hangs for good.

**On Ubuntu 24.04 the app stops before its window opens.** It never runs without Chromium's sandbox, and
stock Ubuntu refuses that to a program without an AppArmor profile (where
`/proc/sys/kernel/apparmor_restrict_unprivileged_userns` holds 1). Put this in
`/etc/apparmor.d/bazhen-desktop`, with your own home folder in the path:

```
abi <abi/4.0>,
include <tunables/global>
profile bazhen-desktop /home/you/.local/share/bazhen-desktop/bazhen-desktop flags=(unconfined) {
  userns,
}
```

Then run `sudo apparmor_parser --replace /etc/apparmor.d/bazhen-desktop`.

The Mac app is signed by no one, which macOS accepts from an app built on the same Mac. On Wayland the
desktop, not the app, chooses where the window opens.

## Or install the page from Chrome

In a tab on Linux, Windows or ChromeOS, Ctrl+W, Ctrl+T, Ctrl+N and Ctrl+Tab belong to the browser: they
never reach the terminal, and Ctrl+W closes the tab. Installed as an app, the page passes them on.

Open Bazhen in Chrome or Chromium, click the install icon in the address bar, and open it from your app
launcher from then on. At the same address it keeps the browser's pairing. Ctrl+Shift+W still closes the
window, and Ctrl+Shift+N opens a browser window.

While Ctrl is down in a terminal, closing the tab or the app's window asks first. Firefox can't install
the page, so there that question is all there is. A Mac doesn't lose Ctrl+W, and a phone or tablet is
used by touch, so Bazhen doesn't offer it there.
