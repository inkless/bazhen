# Terminals

An agent's terminal in Bazhen is a real one, so most keys do what they do anywhere. This page is for
what differs: copying, pasting pictures, sizes and history.

## Copy text

**Drag over it.** In Claude Code and Codex, which take the mouse, the program itself copies what you
drag over, to the clipboard of the device you are at.

**Or select it in the page:** hold Shift as you drag, or Option on a Mac. Then copy with Cmd+C on a
Mac and Ctrl+Insert elsewhere, as Ctrl+C goes to the program. Select once the program has stopped
printing: the selection stays where it is on the screen while the text moves under it.

**On a phone or a tablet,** hold a finger on the text. The terminal's text opens with that word
selected. Copy selected copies it, or what you select with the device's handles; with nothing selected
the button is Copy all. Copy text in the key bar opens
it too; while the keyboard is up it is the last key, so swipe the keys to the left. On the line you type
in, a long press pastes instead.

A program's copy has limits:

- It works right after a key or a press in its terminal, one copy for each. Where the browser refuses,
  as it does some seconds after the press, the terminal says so and offers Copy. A page served over
  plain HTTP from another machine has no clipboard, so there it offers none.
- A text over 1 MB isn't copied, and a program can't read your clipboard.

## Paste a picture

Ctrl+V in Claude Code or Codex pastes the picture in the clipboard of the computer the agent runs on.
It is Ctrl on a Mac too, not Cmd. On Linux, Claude Code needs `wl-clipboard`, or `xclip` on X11.

If the agent finds no picture though you copied one there, run `bazhen env refresh` in a terminal on
that desktop, then stop the agent and respawn it.

## Sizes

A terminal can be open in several places at once, and has one size. The first view to open it sets the
size. After that it takes the size of the view you last typed in, clicked or focused. Closing a view
changes nothing.

`bazhen terminals attach <agent>` opens one in the terminal you are in. While another view of a
different size is in use, lines there can wrap and scroll differently.

## History

A terminal keeps 10,000 lines, or what `history_lines` under `[terminals]` in
[config.toml](configuration.md) says, up to 100,000. Each line costs memory in every view: 100,000
lines of 200 columns are roughly 240 MB a view.

`bazhen terminals screen <agent> --history 200` prints the screen and the 200 lines before it. Codex
draws full screen, so its conversation isn't in the history:
[how to change that](harnesses.md#codex).

## What a logout ends

On Linux, logging out of your desktop ends Bazhen about 10 seconds later, and every agent and shell
with it. Closing the window or locking the screen ends nothing. To keep them running while you are
logged out:

    loginctl enable-linger

This is a setting of your account: other services of yours keep running too, and start with the
computer. To turn it off:

    loginctl disable-linger

Do that while you are logged in: while you are logged out, it ends them at once.

If you started Bazhen over ssh, it runs on after you log out. But if you then stop it and log out, its
agents end. As a service Bazhen doesn't depend on the login it was started from:
[Start with the computer](configuration.md#start-with-the-computer).

A shutdown or a restart of the computer always ends them. Afterwards, start Bazhen, unless the service
did, and relaunch each agent that shows as lost: it goes on in its conversation. What ran in its terminal
is gone.

## Shells

Open a shell and type at once: what you type from the press on waits for the shell, and reaches it in
order. None of it reaches the agent or shell you were in. If the shell takes more than 3 seconds, or
you go elsewhere first, all of it is dropped. An agent's terminal takes keys only once you can see its
screen, as a key could answer a question you haven't seen.

A shell can stand beside an agent, in its folder, or by itself. A lost shell starts again in the same
directory. To have a shell offer its last command after a restart, see
[Shell integration](shell-integration.md). What closing a terminal ends, and what it leaves running, is
in [The terminal holder](holder.md#what-closing-a-terminal-ends).
