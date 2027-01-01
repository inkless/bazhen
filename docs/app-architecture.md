# The app's architecture

How Bazhen's app is built: where it runs, its layers, how it holds the daemon's data, what
differs between a browser tab and the desktop app, and the rules that keep it that way. The look
and the widgets are `docs/standards/ui.md`.

**This is the target design, and not all of it is built.** `apps/web` holds its folder rules (§9), its client, store and
host, `createApp`, its first subject, `useNeedsYou()` (§3–§5), and its first screen, Needs you
(`screens/needs-you/`), with its badge and notifier (`NeedsYouSignals`), which `app.tsx` mounts
once, beside the shell (`shell/`), whose routes (§7) show the screen at `/needs-you`, and whose
rail lists the agents of the current project, or of all (`screens/fleet/RailFleet.tsx`) over the open shells
(`screens/shells/RailShells.tsx`), each shell shown at `/shells/:id`
(`ShellPage.tsx`), with its name, facts and Close in Details (`ShellPageDetails.tsx`). An agent is
shown at `/agents/:id`, its terminal in the centre and its facts, commands and messages in Details
(`screens/agent/`), and started from a dialog (`screens/start-agent/`) that `app.tsx` hands the
shell, which opens it from the rail's + Agent and from Go to. A project is made in a form of its own
(`screens/new-project/`), handed over the same way and opened from the project switcher.
It starts one in a project or none, from a preset the daemon defines or none
(`subjects/launch.ts`), afresh or on a copy of the folder's last conversation that no agent is on
(`subjects/conversations.ts`), and on a model its harness lists (`subjects/models.ts`).
`apps/electron` is a small window onto a running daemon's page (§6, _Today_), and every piece not
on main yet is marked _(planned)_ where it appears, with what stands today.

The **desktop app** is the Electron app in `apps/electron`; this doc says "desktop app" for the
product and `apps/electron` for the folder.

### Terms

- **Driver:** the view whose input a terminal open in several views takes; it holds the **lease**,
  the right for its keys to reach the program (§7).
- **Rail, centre, Details, dock:** the shell's regions: the list down the side, the main pane, the
  panel of the selected item's details, and the strip of an agent's terminals.
- **Go to:** the command palette, which finds agents, tasks, shells, actions, and the notebook's
  folders and files, by name. The Notebook's own search finds what is written in them too.
- **`Problem`:** the app's error value (`apps/web/src/client/problem.ts`): what failed, in plain
  words, from the daemon's error, and whether Retry can help.
- **zod:** the schema library that parses every frame and response at the network boundary.

## 1. What the app is

One web app, one codebase, in three places:

| Where                                           | What it is                                                                                                                                                                                 | Who uses it                                                                                                                     |
| ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------- |
| **The desktop app** (Electron, `apps/electron`) | A thin native shell that opens the daemon's own page in a window, with what a page can't have: every key, a tray and badge, notifications that click back, deep links, starting the daemon | A desk. The primary target, and the one keys are designed for                                                                   |
| **A browser tab**                               | The same page, at the daemon's address                                                                                                                                                     | A phone or tablet until the native apps exist; another machine over an SSH forward (`docs/remote.md`); any desk without the app |
| **The test surface**                            | The same page in Playwright's Chromium, and the gallery's stories                                                                                                                          | The e2e suites and screenshot checks                                                                                            |

The native phone and tablet apps come later, with a native terminal view, never xterm.js in a
webview. They share no UI code with this app; what they share is below the UI: the generated
protocol types, the view applier's fixtures, and the rule that the daemon builds every screen's
data, so an app only draws.

**Transports.** The page reaches the daemon over its loopback TCP port: HTTP for reads and
actions, WebSockets for views and each terminal's stream. The daemon serves the same `/v1` API on
its owner-only Unix socket, which the CLI and the hook use. Chromium can't load a page over a
Unix socket, so the page stays on TCP; the desktop app's main process uses the socket only to
prove the daemon and to pair its window (§6).

## 2. The layers

`apps/web`'s folders, each importing only those below it, on the shared `packages/web-ui`:

```
screens/        Needs you, Fleet, Agent, Shells, Tasks, … : what each screen draws
   │ reads subjects, uses web-ui, asks the host through hooks
shell/          the frame: layout by size class, routes, focus regions, overlays, app keys
   │
subjects/       one hook per thing a screen shows: useFleet(), useAgent(id), useNeedsYou(), …
   │ selects from
store/          the live mirror of the views the daemon serves; reconnect; pending actions
   │ fed by
client/         HTTP, the views socket, a terminal's stream; knows the protocol
host/           the browser or Electron behind one interface (beside client/, below shell/)
terminal/       xterm.js and its stream: a widget the Agent and Shell screens embed
@bazhen/web-ui  the design system, a package of its own (packages/web-ui): imports no app
```

- **`client/`** knows URLs, frames and zod, and nothing of React.
- **`store/`** holds server state, and what this device keeps of its layout (§3).
- **`subjects/`** is the only way a screen reads the daemon (§4).
- **`shell/`** owns where things are: which panes show at this size, which route is open, where
  focus can go, where a dialog or toast mounts, and the app's key registry (§7).
- **`screens/`** draw. A screen never imports `client/` or `store/`, never reads the window's
  size, and never mounts its own overlay root.
- **`terminal/`** is a widget with its own socket, so it is the one module besides `store/` that
  imports `client/`, and only its terminal-stream part. Screens use its interface and never import
  xterm.js, so the engine can be swapped without touching them. `<Terminal>` fills its parent, and
  hands its screen who drives through `head`, as a node to place. Only a terminal on the page holds
  a WebGL context, so Chromium's cap of about 16 doesn't matter. The last 3 hidden keep their stream
  and their buffer for up to 5 minutes, and are shown again as they were left; older ones are
  closed, and drawn from the holder's snapshot when shown (`terminal/recent.ts`). The shell's banner
  takes room from it exactly while the daemon can't be reached (§8), so a size is passed on only
  while attached, once it has held: a restart resizes no program.
- **`@bazhen/web-ui`** is the only importer of React Aria and React Stately, and imports nothing
  of an app: the theme's storage is passed in.
- **`src/app.tsx`**, beside the folders, builds the app from a client, a host and what its
  terminals open their streams with (`createApp`).
  Only the entry, `src/main.tsx`, and tests import it; the rest take what it builds through their
  layer's hooks.

## 3. State

Three kinds, kept apart:

| Kind                | Examples                                                                                                                                                                                                             | Where it lives                                                                               | Survives                                          |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- | ------------------------------------------------- |
| **Server state**    | Agents, shells, Needs-you items, tasks                                                                                                                                                                               | `store/`: one store per open view                                                            | Nothing: rebuilt from the daemon on every connect |
| **UI state**        | Which row is selected, a menu open, a form's draft                                                                                                                                                                   | The component that owns it, or `shell/` when two screens share it                            | Nothing                                           |
| **Persisted state** | Theme, current project, what is open beside a terminal, where and how large, the notebook's open folders and how wide its files and the answers to it are beside a page, the terminal's key map, notification choice | Per device: device storage. Per person: the daemon's settings, which come in as server state | Reloads                                           |

**The store is ours.** Each open view's store holds the applied body, an id-to-row map and the id
order beside it, and a listener set per key, read through `useSyncExternalStore` with selectors.
It also does what no library does for us: one subscription per (view, args), counted as
components come and go; bodies kept and marked stale on a drop; frames of an earlier generation
dropped; pending overlays _(planned)_. That is a few hundred lines, so a state library buys little
here.

- A change to one row re-renders one row: the applier keeps unchanged rows the same objects, rows
  are memoized, and a row is found through the id map, never by searching the list (a search
  costs rows × rows per change).
- A derived value, such as the fleet's groupings, is computed once per body in the subject and
  memoized by the body's identity, so a selector never hands a component a new array for
  unchanged data.
- React Compiler is on _(planned)_: `@vitejs/plugin-react`'s `compiler: true` option, which runs
  `oxc-transform-react`, the compiler's Rust port, installed as an optional peer dependency. It is
  marked experimental. It makes memoized rows the default; it doesn't replace identity-keeping
  apply or the id map.
- The presets have no view, so one store reads them for the whole page (`store/presets.ts`): as the
  daemon is reached, each time the page comes in sight, and as a form that offers them opens. A
  read that fails keeps those read before. The fleet's order is the daemon's, those
  pinned before the rest and each part sorted by the priority of each agent's preset, and nothing
  goes by a preset's name. With all projects shown, those pinned in any of them come first, in the
  projects' order, then the rest: `shell/project.tsx` makes that one order, which the list draws and
  the keys for the previous and next agent go by.
- The entry builds the client and the host, and `createApp(client, host)` (`src/app.tsx`) builds
  the stores over the client and hands them and the host down from one `Root`, so a test, a story
  or a second window gets its own, fed from fixtures, with no daemon; its `dispose()` closes the
  app's views. Nothing holds server state at module level.

**Words half typed to an agent** are UI state that outlives its screen: `store/drafts.ts` keeps them
by item, in the page's memory alone, so no storage and no log sees them, until they are sent or
discarded, the daemon refuses this browser, or ten minutes after the item is dismissed. A card in Needs
you that closes under them stays until the person is done, as focus passing to the next card would
let the letters still being typed answer it. A card with an answer only picked goes as its question
closes, and the pick with it, unless it was sent and isn't known to have arrived.

**Answers to what an agent's page asks** are kept longer, as a page takes time to read:
`store/page-answers.ts` keeps them in the browser's storage until they are sent, each with the hash
of the decision it was given to. One whose decision changed since isn't sent before the person says
so again. Of a sent answer it keeps the pick and the first 400 characters, to show what was said.

**Changes go through actions, not optimism.** A control calls an action; the action posts through
`client/` with an idempotency key; the control shows pending until the change arrives in its view.
A refusal comes back as a toast. Only an inline rename or a drag writes a pending overlay, dropped
when the view carries the answer or rolled back with a toast on refusal.

**Reconnect and sleep.** The store keeps the last bodies when the socket drops and marks them
stale; screens show them under the offline banner (§8), never a blank. On reconnect the client checks
the build, reopens every view with a new generation, and each whole body replaces what was held.
The views socket and each terminal's stream follow the same rules:

- **Whether it lives** (`client/reach.ts`). As the page is shown again, on `online`, and when the
  machine slept, an open socket is asked at once and replaced unless something comes within a
  second. In sight, one that is quiet for 5 s is asked too, and gets 4 s; one that doesn't answer
  has the others asked. A line found to be slow gets twice the time an answer last took. A hidden page
  asks nothing. A daemon that doesn't know the question is only asked on a return.
- **When it is tried again** (`client/retry.ts`). In sight every second for half a minute, every 4 s
  until the daemon is gone for 5 minutes, then up to every 30 s; each socket that opens starts this
  anew. A hidden page, an unpaired browser and a socket closed on purpose double their waits from
  the first up to 30 s.
- **Opening one** gets 1, 2, 4, then 8 s, and more after six tries in a row or on a line known to be
  slow, up to 30 s: over TLS it takes several times what an answer does.
- **A new pass** (`client/pass.ts`) is asked for once for all of them, with the same limits.
- **Requests** go on another connection once one is found dead or a pass gets no answer: over HTTP/2 a
  browser goes on sending them down the dead one. It keeps one of its own for requests without
  credentials, so they are sent with and without in turn. The daemon takes no cookie. A read that
  waits moves along, and back if nothing answers for 10 s. As a browser finds a dead connection only
  by a request, one goes to the one it leaves and six to those it goes to, given up once one answers.

## 4. Subjects and views

A **subject hook** is what a screen reads: `useFleet()`, `useAgent(id)`, `useNeedsYou()`,
`useShells()`, `useShell(id)`, `useTasks()`, `useTask(id)`, `useAgentTasks(beside)`,
`useTasksHeld(by)` and `useKeys()`, the person's app keys. Each returns an `Async` (§8) of a
view-shaped value, with selectors for one row (`useNeedRow(id, closed)`); `useAgentTasks(beside)`
and `useTasksHeld(by)` alone return a plain map and list, empty until the tasks are known, as a
missing one is no error to show. A subject picks its view and args, adds the actions (send,
interrupt, answer), joins two views where a screen shows both, and is what a story or a test fakes.

**Names.** An agent is always shown by its own name and state, and a task by its short id and where
it stands; where one says the other it says which it is, though the two may have one name, and links
to it, save in a row that is a link itself. An `@` before the name tells an agent (`@LK-203`) from a
task (`LK-203`): the daemon's labels have it, `atName()` and `<AgentLabel>` in
`subjects/agent-name.tsx` draw it, and a screen reader hears "agent LK-203". It is drawn only: a
name is typed, sent and stored without it.

**Views only.** The app reads the daemon's views and never `/v1/state`, the whole snapshot. A
screen lands once its view does. What no view holds is read beside them: the messages an agent sent
or was sent through Bazhen are its mailbox's, which `useAgentMail()` joins to those its view lists,
and reads again every 10 seconds while Details is open and the page is in sight. It returns what it
has so far, with whether it is still reading and why a read failed, as either half can be shown alone.

**A layer's views.** A layer may serve views beside the core's, named for it (`work.assignments`),
so no two clash: a name that isn't the layer's, or one it serves twice, refuses the daemon's start.
The core's views keep bare names. A layer's view reads only what the layer owns, through its gate,
so its rows carry ids, and a subject joins them to a core view's rows, as an agent's id joins an
assignment to the fleet's agent. The fleet has the live agents alone: `useAgentNames(ids)` names
those that have ended too, and says which ids Bazhen has no agent for. A project's row carries the id its agents' group has in the
`agents` view, which cuts a long name. A pass reads it in a snapshot of its own, so it may be a commit
apart from a core view the same pass builds. A pass runs when an event commits, so a write a
layer's view reads records an event, or the view waits for the pass's tick. Its body's types live
in the layer's crate, and the schema xtask publishes them with the protocol's, refusing a name both
define. A layer fills the sections of `/v1/state` it declares, as the work layer fills the tasks
and the assignments: it reads their rows through its gate in the snapshot's own transaction, so
they are as of the snapshot's `event_id`, which a client's stream resumes from, and the core
places them. It sees and changes none of the core's sections, and a section is filled by one
layer at most, or the daemon refuses to start. A layer whose rows fail fails `/v1/state`, and
every wait whose condition reads it.

**The views connection.**

- One WebSocket per page to `/v1/views`, multiplexing subscriptions: `open`, `close` and
  `visibility`, and `ping`, which the daemon answers with `pong`.
- The store keys each open view by name and args; subscribers share one subscription, counted;
  the last to leave closes it, but for an agent's: the last 10 left stay open for up to 5 minutes,
  so that going back to one draws it at once, as it is now. It opens at most `VIEW_SUBS_PER_SOCKET` (64) views on the
  socket, as the daemon closes a socket that opens more; a view past them answers an error until
  another closes, then opens.
- The daemon sends whole views a cap at a time as the socket drains, so a page that opens, or
  reopens after a reconnect, many large views at once isn't closed for holding too much unsent.
  A view whose changes come while the socket is at its cap is sent whole again once it drains,
  and only that view: the socket's other views keep their changes, up to half the cap of them
  while it owes a view, so they can't keep it from draining to the views it owes.
- Each `open` carries a generation the client picks, and every frame for it echoes it, so the
  client drops every frame for any open but its latest.
- `useView(ref, select)` is the store's hook, over a `viewRef(name, args)`; subject hooks wrap it;
  screens never call it.
- Each frame is parsed with zod.

**Applying a view's changes.** The daemon sends a view whole, then the ops that turn the body it
last sent into the newest (`crates/bazhen-protocol/src/views.rs`): ops name a row by its id, never
its place in a list, so the store wakes only that row's readers. The store applies them keeping
untouched rows the same objects. An apply error is logged and reopens the view with a new
generation, which brings it back whole, after a wait that doubles while its changes keep failing. The e2e suite and dev builds check the applied body against
`GET /v1/views/{name}` _(planned)_; production never resends whole views on a timer, which would
hide an applier bug.

## 5. The host

One build runs in a tab and in Electron. Everything that differs sits behind one interface,
`Host`, made at startup and handed down with the stores. The browser's column is
`browserHost()`, but for key bindings and deep links, which wait for the shell's router; the
Electron column is _(planned)_: today's window has a bridge for the list of computers alone
(`host.computers`), so for all else the page in it runs on `browserHost()` too, and main does what it
can from outside (§6, _Today_). A page of another computer never gets one:

| Capability              | Browser                                               | Electron                                                  |
| ----------------------- | ----------------------------------------------------- | --------------------------------------------------------- |
| Which it is, and the OS | `navigator`                                           | The bridge's version and capabilities                     |
| Default key bindings    | Avoid what a tab keeps for itself; reachable by Go to | May bind them: with no menu, every chord reaches the page |
| Notifications           | The Notification API                                  | Main's `Notification`, which clicks back to the route     |
| Whether it's in sight   | `document.visibilityState`                            | The window's visibility                                   |
| Badge, tray             | The title's count                                     | Dock badge (Mac), tray with the Needs-you count           |
| Deep links              | Path URLs                                             | `bazhen://…` from the OS, routed to the same path         |
| Open a link outside     | `window.open`                                         | `shell.openExternal`, http(s) only                        |
| Files                   | Download                                              | Save dialog, reveal in folder                             |

Screens ask through hooks (`useHost().notify(…)`), never by testing `window.bazhen`. The shell and
the page update apart (the page with the daemon, the shell with its own release), so the Electron
half reads the bridge's version and capabilities, and anything the shell lacks falls back to the
browser's way.

On Linux the daemon also notifies the host itself, holding items back while a dashboard is in sight.
The desktop app's notifications follow the same rule, and only one of the two notifies. On a Mac the
daemon shows none: the desktop app alone does.

## 6. The desktop app

**Today** `apps/electron` is a window onto the daemon, which it can put on the computer and start, on
Linux and on a Mac, and what this section says beyond that is _(planned)_ where it is marked so. It is
a main process, and a preload for this computer's page alone, which takes and gives nothing but the
list of computers:

- It finds the daemon by its Unix socket, at the default place or where a start of its own said, and
  only a socket that is the person's own. `/v1/health` over it names the page (`page`), whatever its port, and says the version
  of what the app needs of a daemon (`v`). The two may be one version apart; further apart, the window
  says which is older, by the rule for other computers too
  ([remote.md](remote.md#the-desktop-app-on-another-computer)). The app tries no
  port, and neither shows nor keeps an address. It asks every two seconds, so it opens Bazhen once
  it runs, and goes along to another port, where it opens the same route.
- When nothing answers on the socket as the app is opened, it starts the install of its own. Without
  one it offers to set Bazhen up, where it carries the programs, and else says how to start it. Once
  open it starts nothing by itself: people and scripts stop and start Bazhen meanwhile. It then says
  that Bazhen isn't running, with a button that starts it (`opening.ts`). A page that was open stays
  for ten seconds first, longer than a restart takes. It doesn't ask the port to prove itself.
- A start that fails is tried once more by itself, since of two starts at once the daemon lets one
  win, and the second try finds the winner. The window shows what a start says as it says it. It goes
  on looking on the socket behind a failure, so a daemon that comes up late is opened too.
- What these pages offer is a link of theirs, taken only while the view holds a page of the app's own,
  and only if that page offers it (`own-page.ts`, `setup-page.ts`). Bazhen's page can press none.
- When the page's process ends, the window says so and opens the page once more; if that one soon
  ends too, the notice stands. On stock Ubuntu a page that crashes likely stays on screen, frozen,
  for some seconds first, while the system's crash handler has it: seen in CI, the reason not proven.
- Its window needs no pairing by its person. Before main opens the page, before the pass runs out, and
  when the page is refused, it posts to `/v1/pass/desktop` on the socket and gets a pass, which it
  adds to the API requests of the window's own page. The page reaches neither the socket nor the
  pass. The route is the socket's alone and refuses agents as `/v1/pairing/codes` does. No list shows
  the window as a device, and none removes it.
- It opens the Bazhen of the person's other computers too, each a page of its own in a view of its
  own, one in sight at a time, over their own `ssh` ([remote.md](remote.md#the-desktop-app-on-another-computer)).
  Such a page has a partition of its own (`persist:<daemon id>`), no preload and no bridge, reaches its
  own address alone, and can ask main for nothing. Main lets a request of its go only to that
  address, with a proxy that leads nowhere behind that check, adds the pass to it only while main
  itself holds the listener there, and opens a link of its in the browser only while it is in sight.
  Main adds a sandbox policy to its page's headers (`page-rules.ts`), gives the keyboard only to the
  page shown, never from another program unless the person asked, and takes its title and colour ten
  times a second at most.
- Main reads how many things need the person from the start of each page's title, 999 at most. The
  strip shows each number, and the badge their sum, without those of a computer that can't be
  reached. Of a click on a notification main sees only that the page goes to `/needs-you`, other
  than from `/`, where each page begins. It then shows that computer, but the keyboard stays with
  the strip until the person presses in either or uses the place's key, as a page can go there by
  itself. One left within 10 seconds of that can't come up again for a minute (`pushes.ts`). Main
  takes Ctrl+Alt+1 to 9, or ⌘⌥1 to 9, before any page gets them (`places.ts`).
- A page the window doesn't show is out of sight for Chromium, and its daemon would alert the person
  elsewhere at once. So while the app is before them, main has each such page hear so by a DOM event,
  every 25 seconds and at each change (`sight.ts`), and the page tells its daemon that it is in sight
  (`client.ts`). All else in the page goes on as out of sight. Main asks the strip, its own page,
  whether it is visible, and never a page of another computer, which could hold back the others'
  alerts.
- The strip that switches between them and the notices are pages of main's own, with no preload, no
  script and nothing to load. What a person presses there is a link of the scheme `bazhen-app:`, which
  main follows and lets no page go to.
- The computers are added, edited, ordered and removed in this computer's Settings. For that its page
  alone gets `window.bazhenDesktop` (`preload.cts`), a function for each thing it may ask. Main tells
  it the list and which dialog the strip asked for, and hears it on that view's own `ipc`, never on
  `ipcMain`, which hears every page (`bridge.ts`). At each call it checks that the top frame asks, at
  the address main opened, and that what is asked can be read. What is typed after ssh is checked in
  main, whatever the page says. No other computer's page, no frame and no notice gets or hears any of
  it. An app from before this opened pages of its own, and says so by a mark in its user agent,
  `BazhenComputers/1`: there Settings asks for a newer app. The page joins that list with the daemon's
  `computers` view by the Bazhen's own id, and the switch for messages is the daemon's, not main's; as
  it removes a computer, main has the daemon here turn them off. A page from before this never listens, and
  then the app asks for a newer Bazhen.
- Over the same bridge the page learns the app's version (`appVersion`). The app and Bazhen are updated
  apart, so where a newer Bazhen runs than the app is, the page's banner says so, with the address of
  that release. Main looks for no newer app itself, and asks nobody.
- The page runs in Chromium's sandbox, in an isolated context, held to that origin. Links and pages
  elsewhere go to the browser, http(s) only, and a redirect elsewhere is refused. A file of the
  notebook at its own address goes to the browser too, as it would take Bazhen's place. The page may
  notify and write to the clipboard, and is refused every other permission.
- Main reads two things of the page: the count in its title, which it puts on the icon where the
  desktop shows one, and its address, since a clicked notification takes the page to `/needs-you`
  and Electron brings no window up for it by itself.
  Chromium keeps a title for each entry of the history and shows it again after a step back or
  forward, with the count from then, so the page says its title anew after each step.
- The menu's Settings and its two reloads are the web app's own actions, those of Go to. Main asks for
  one of the page shown, whichever computer's, by a DOM event that goes one way (`menu-asks.ts`): the
  page learns which item was picked and nothing of the app. A page that does it cancels the event, so
  main knows an older one, and one that hasn't answered in 3 seconds. Main loads such a page anew
  itself, which doesn't bring back one in an endless loop: only closing the app does. For the rest it
  says in a box why it isn't done. Where a notice is shown, Reload Page looks
  for that Bazhen at once. Manage Computers goes over the bridge, as `+` in the strip does.
- On Linux there is no menu, and closing the window quits. On a Mac the menu holds what a Mac app
  can't do without and four items of the app's own, with no key. Closing hides the window, and the Dock brings it back. Starting the app again
  brings up the window that is open.
- The page knows the window by the engine's name in its user agent, and binds four keys there that
  a tab keeps for itself: start an agent, open a shell, close the shell the focus is in, and find words in
  the file that is open, Ctrl+Shift with N, T, W and F on Linux and ⌘ with them on a Mac. The plain Ctrl
  chords go to the terminal. Off a Mac plain Ctrl+F finds too where no terminal has the focus.
- Main takes the zoom keys ahead of the page, Ctrl or ⌘ with +, - and 0, and Chromium keeps the
  level for the next start. One that `config.toml` gives to an action is the page's: main asks the
  page's own Bazhen for `/v1/keys` as the page comes and as Ctrl or ⌘ goes down (`keys.ts`), and
  zooms where it gets no answer.
- **Finding words in a page** is Chromium's own search (`findInPage`), as it alone reads the closed
  frame a web page of the notebook is in. The order of its steps is `finding.ts`, what is drawn
  `find-bar.ts`, and `find-in-page.ts` joins them to a page. Four things were tried and can't be seen
  from the code:
  - The bar is a view of the app's own over the page's. In a field of the page letters were lost, as
    each search moves the focus there.
  - It is no child of the page's `WebContentsView`: Electron puts that under the page, where it finds and
    has the keyboard, and nobody sees it. Both are children of a plain view, the page's pane (`pane.ts`).
    So a test of the bar looks at the screen (`barInSight` in `tests/desktop/desktop.ts`).
  - Chromium counts the whole window, the list of agents too. For the moment of a search the page has
    all but the document `inert`, which is a few milliseconds. The page takes that off by itself too, after
    2.5 s, should the app never say that it is done.
  - Chromium waits 0.4 s before it looks for one to three letters, and nothing beside the document can
    be pressed until then. So the typing rests before a search, longer after so few letters: a word typed
    in one go never has that wait, and a word of three letters or less has it once.
- The page gets no way to the app for it. Main leaves a promise in the page, by the event `bazhen-find`,
  that the page answers once with where the bar goes, and then leaves the next. The bar stays within the
  page's own view, and opens and takes the keyboard only where the person is in that page. Where it
  doesn't open, the app says why on its standard error, once for each page. Keys without Ctrl, Alt or ⌘
  stay the bar's. The page's half is `shell/find-in-page.ts`; a screen that shows a document calls
  `useFindable`. Asked for while the document is still read, the bar opens as that comes, where the
  person hasn't gone elsewhere.
- **Who has the keyboard** while the bar is open is one place's to know on each side, and the rest asks
  there: `bar-keyboard.ts` in the app, which also keeps a key the bar took from the page until it is let
  go, and `shell/find-focus.ts` in the page, which gives the focus back to what had it.
- Electron itself keeps the window's size, its place, and whether it was maximized or full screen
  (`windowStatePersistence`, which it still calls experimental), and fits them to the screens there
  are at the next start. On Wayland no app knows its window's place, so the desktop chooses it. On a
  Mac, closing a full screen window takes it out of full screen before it hides.
- The window's ground, seen before the page and where it is made larger, is the one the page says it
  has in its `theme-color`, so a theme's colours reach it. `ground.json` in the app's data folder
  keeps the last for the next start, one for a light system and one for a dark one.
- `make desktop-app` installs it for one user by copying Electron's own folder with the app put
  in it: on Linux into the data folder, with a launcher entry and an icon, on a Mac as a bundle in
  `~/Applications`, signed ad hoc. `make desktop-app-remove` takes away what it put there and leaves
  its data. It has no fuses set, no updater and no AppArmor profile.
- `make desktop-files` packs it for others, for Linux so far, and nothing is published yet
  (_Packaging and updates_).

Its suite, `tests/desktop`, runs it on X11 and on Wayland (`make test-real ARGS=desktop`). Once,
by hand, the installed app ran on a Mac that no one sat at (macOS 26, Apple silicon): its signature
held, its notice showed, a stand-in for the daemon was opened from its socket, the page got ⌘N, ⌘T
and ⌘W, and ⌘ with = and 0 zoomed. Not seen yet, and known only from Electron's source and
documentation: on a Mac, notifications, the count drawn on the Dock and a click there; on Wayland,
where the suite's desktop has no keyboard, whether the page has the keys as the window opens, and
whether the desktop gives the window the focus when the app is started again.

**The desktop app is the install.** One file per platform carries Electron and the four
programs: `bazhen-daemon`, `bazhen-holder`, `bazhen` and `bazhen-hook` (`make desktop-files`; there is
nothing to download yet, and an app built by `make desktop-app` carries none, and so offers no
set-up). It looks for them in `bazhen/` in its
resources, with `install.json` and `licences.txt`, and Bazhen never runs from there: an AppImage's
mount goes as the app ends. Once the person asks for it, the app runs its own `bazhen install --json`.

**`bazhen install`** (`crates/bazhen-install`) puts the folder its own program is in on the computer, for
the app, a script or a person who unpacked an archive alike:

- The files are copied to `~/.local/share/bazhen-versions/<version>.new`, read back and compared, and
  renamed to `<version>`, so a version is there whole or not at all. The place is the same whatever
  `XDG_DATA_HOME` says, which the app may not know. Where the version is there with other files, the two
  folders change places in one step. Its `install.json` keeps the SHA-256 of each file, so a file that was
  damaged since is noticed, and the next install puts it right.
- A lock in that folder lets one change it at a time.
- `current` beside the versions is a link to the one in use, turned in one step. The version before it
  stays, named in `turned.json`, and older ones go. A released version never takes the place of a newer
  one that is whole. A start of the app's goes by the
  version's own folder, never by that link: the daemon finds its holder and hook beside the program that
  was started, and the link may lead elsewhere by then.
- `~/.local/bin/bazhen` leads through `current`, unless the person unticks its box (`--no-command`).
  Anything else of that name stays. `bazhen-hook` stays off PATH, since the daemon hands hooks its own copy.
- What an install that was cut short leaves is cleared away by the next, which mends it.
- An agent is refused: by what its harness sets in its environment, and by the Bazhen that runs, if one
  does. It stops nothing, and what runs goes on from the files it was started from.

**An install of the app's own that is damaged** is put right by the app (`opening.ts`). Where its start
failed twice, the app holds each file against the SHA-256 in `install.json` (`isDamaged`), and where one
is missing or differs, its page offers "Set up again", which is `bazhen install --json --no-command`. An
app that brings an older version than the damaged one offers no such thing, as the older one may not open
the database: it gives the address of the newer release, whose app can put it right.

**A restart from the page** (`POST /v1/updates/restart`, for a paired device alone) is `bazhen restart`
itself, started by the daemon from the path that lasts past an update (`crates/bazhen-install/src/runs.rs`).
There is no second way to stop and start Bazhen.

- The command stops the daemon that started it, so it leads a session of its own, and what it says goes to
  `last-update.log` in the state folder, since a pipe would break. One goes on at a time.
- It isn't taken for an agent's, also where an agent started Bazhen: it has the daemon's environment, and
  `bazhen start` leaves out of that what a harness sets for its commands and Bazhen for its agents.
- The `updates` view says what goes on, and how the last one failed. That it goes on is in the daemon's memory
  and goes with it: a page that saw it begin hears no more until the next daemon answers.
- After an update that next daemon starts while the command is still at it, and `turned.json` doesn't say yet
  how it ended. So it waits for the lock on the install, in a thread that keeps nobody from stopping it, and
  says until then that the update goes on. A command that was ended from outside lets go of the lock too, and
  the update counts as cut short.
- The view also names the version that is installed where that is another than runs (`there.rs`), as after a
  `brew upgrade`. The daemon looks as it starts, as a page comes in sight and at its daily look; for what a
  package manager installed it asks the `bazhen` there, once for each file it finds there. A look waits five
  seconds for that answer; one that comes later is found by the next look.

**A Bazhen that somebody else put there** is started in place of a set-up (`opening.ts`). An app that
carries programs and has no install of its own runs its own `bazhen find --login-env`, where nothing
answers and it was just opened, or the person pressed Start Bazhen; never by its look every two seconds.

- `bazhen` leaves out what the app added, as for a start. The daemon's program asks the login shell in the
  same way (`crates/bazhen-config/src/find.rs`) and prints one line of JSON (`AppFind`): the `PATH` a
  terminal has, the first `bazhen` on it, or why the shell gave no answer. It runs none of them.
- That `bazhen` is named as the shell finds it, its links not followed: a version manager's link leads to
  a program that goes by the name it was called by.
- It is started by that path and with that `PATH`, since npm's is a script that needs `node`. One that
  leads into the app's own folder doesn't count: its install is broken, which a set-up mends.
- A Bazhen that answers meanwhile is opened, and what the look comes to is dropped.

**One home.** An app opened from the Dock or a launcher has the GUI's environment, not the
login shell's, and where Bazhen lives comes from the environment (`BAZHEN_HOME`, the XDG
directories, `XDG_RUNTIME_DIR`, macOS's `TMPDIR`). So the app starts Bazhen with
`bazhen start --login-env` (`apps/electron/src/starting.ts`):

- `bazhen` first takes out what the app and its package added (`crates/bazhen/src/app_env.rs`):
  `ELECTRON_*`, `CHROME_DESKTOP`, an AppImage's `APPDIR`, `APPIMAGE`, `ARGV0` and `OWD`, its folders
  in `PATH`, `XDG_DATA_DIRS`, `LD_LIBRARY_PATH` and `GSETTINGS_SCHEMA_DIR`, five more where they hold
  what Electron sets, and a Mac's `__CFBundleIdentifier` and `XPC_SERVICE_NAME` where they name our
  app. `NODE_OPTIONS` and the other `CHROME_*` are the person's, and stay. All that starts afterwards
  starts from there.
- It hands on none of the files the app has open, which Electron leaves to its children: its connection
  to the screen, its caches and their locks (`bazhen_pid::keeps_only_its_own`). The daemon would hold
  them long after the app is gone. `bazhen` itself has them for as long as the start takes.
- The app's AppArmor profile is for the app alone, so on Linux the daemon is started outside it
  (`bazhen_pid::next_leaves_lax_profile`).
- The daemon's program asks the login shell (`crates/bazhen-config/src/env/login.rs`), and takes from
  its answer where Bazhen's home is and the daemon's own `BAZHEN_*` settings. A value that isn't a
  full path is refused, as in a terminal. The start leaves its terminal first, if it has one: a
  shell with job control would stop itself there. The shell runs in a process group of its own, for
  10 s at most; then the group is ended through `bazhen-host-guard`, the one chokepoint allowed to
  signal it (`standards/signals.toml`).
- A shell that gives no answer doesn't keep Bazhen from starting. It starts on the environment the
  app has, and the daemon doesn't wait for the shell again. If the shell's files name another home,
  that is a second one, so the warning names the data folder in use and says so.
- The app reads one line of JSON (`AppStart` in `crates/bazhen-protocol/src/daemon.rs`): the socket,
  which a `BAZHEN_HOME` moves, the page's address, the data folder, whether Bazhen ran already, and
  why the shell gave no answer. Of a Bazhen that ran already it names no data folder, as two homes
  may share a socket.
- The app goes by the exit code and that line, and shows what was said on stderr word for word. It sets
  no time limit, and nothing in it can end the start, which goes on if the app is quit.

"Look again" is `POST /v1/daemon/env/ask`, for a paired page and never an agent: the daemon asks the
login shell again over what it was started in. Agents and shells started from then on have the
answer, and so do the commands Bazhen runs for itself: Codex's server, the lists of models and the
approver. The daemon's home stays where it is until it is started again. The welcome page has the
button where none of Claude Code, Codex and opencode is found and `config.toml` names no launcher
(`noneFound` in `GET /v1/launchers`), and reads that again after each press.

**Where the page comes from.** An installed daemon carries the built page in its own program and
serves it from there (`crates/bazhen-daemon/src/web.rs`); the desktop app opens
`http://127.0.0.1:<port>/`. The page's version is the daemon's, there is nothing on disk to tamper
with, whoever owns the folder the program is in, and the page is same-origin with the API, as a tab
is. `make web-build` packs its build into one file, `apps/web/dist.pack`, each file gzipped.
`make build-daemon-packed` runs the kill check on that file (`scripts/page-check.ts`): it reads
every script in the page for a signal sent, a kill typed into a shell or a program started, refuses
`eval` and `new Function`, and searches every file for the names of Node's ways to do either. It
stops at what it finds, and at a file it can't read or doesn't know. The one kind of picture it knows
beside an SVG is a PNG, which has to begin as one. Three word lists the code view
colours languages by hold the word `kill`, and pass by their exact text. The bytes it checked are
what the daemon's `packed-page` feature then takes in, and once the daemon is built the page in it is
held against their hash (`scripts/page-in-program.ts`). CI runs the check on every change that
reaches the client, too. A daemon built in a checkout any other way serves the checkout's
`apps/web/dist`, for as long as nobody else can change it.

**Where the programs are.** An install is one flat folder, anywhere, the person's own or root's:
`bazhen`, `bazhen-daemon`, `bazhen-holder`, `bazhen-hook` and `install.json`. A checkout has the holder
in a profile of its own, `target/release-holder`. One rule tells them apart, for the daemon and the CLI
(`crates/bazhen-client/src/layout.rs`), from the program's own path with its links resolved, so a
link on the `PATH` leads there too:

1. A folder with an `install.json` is an install.
2. Else one in a folder named `target`, or with `release-holder` beside it, is a checkout's build.
3. Any other is an install.

A checkout is told to build what isn't there. An install is told which file isn't there and to install
again. It never looks at a folder for its page: a daemon that carries none says it is broken.

`install.json` says who put it there: `{"by": "bazhen"}` for `bazhen install`, or `homebrew`, `npm`,
`cargo` or `archive`. The daemon reads it once, at its start, and `bazhen doctor` and Settings show
it. A file that is missing, broken or says something else never keeps Bazhen from starting: who
installed it is then not known. Cargo's own `bin`, which holds other programs too, has no such file;
there Cargo's list of what it installed (`.crates.toml`) says it.

All that agents, terminals and the daemon itself run of Bazhen are copies in the state folder, made at
each start under the hash of what was copied: the holder, the hook, `bazhen` for opencode agents and
Codex's tools, and the daemon's own program, which the login shell runs for `bazhen env refresh` and Look
again. All but the holder are run by a link that names the copy of the daemon that started last, in a
checkout as well. So root's files do as well as the person's own, and once the folder is replaced or
taken away, everything goes on as the build that runs, until Bazhen is started from the new one. An agent
that lives through that start keeps the program it runs, and gets the new one when it is started again: so
the arguments of `bazhen mcp` go on being taken from one version to the next. The build a link no longer
names goes at the next start, once it is ten minutes old. What an agent types is the `bazhen` on its
`PATH`, which none of this touches: `doctor` says to restart where that is another build than the daemon.
Nobody checks who can write the folder: whoever can may replace the daemon itself.

**The version** is `version` in the root `Cargo.toml`. Between releases it ends in `-dev`, and
`make build-daemon-packed` adds the commit, `0.1.0-dev+52b92b426`, with `-dirty` where files were
changed. A checkout's own builds leave it out, as each commit would link the programs again.
`bazhen --version` says the command's, `bazhen status` and `doctor` the daemon's. It is for people:
programs compare the protocol's id.

A release's tag is `v` and its version, `v0.1.0`. A beta's is `v0.1.0-beta.1`, then `-beta.2`: it is a
release like any other, and comes before the one it is a beta of. No other ending names a release.

**What a release is.** `make release-archive` writes
`target/archive/bazhen-<version>-<system>.tar.gz` for the system it runs on: one folder with the four
programs, `install.json` (`{"by": "archive"}`) and `licences.txt`. Three of the programs are built with
the `dist` profile, the holder with `release-holder`. It stops where one of these fails:

- **The page** is checked right before cargo takes it in, also when it was built elsewhere, and
  looked for in the finished daemon.
- **The holder's protocol** keeps the major number it had in the last release, a beta too
  (`scripts/holder-major.ts`, which each pull request runs too). With another major, every terminal
  open during the update would be lost, so ask the repository's owner first. Before the first
  release there is nothing to hold it to.
- **The oldest Linux.** A release for Linux is built on Ubuntu 22.04. `scripts/program-needs.ts`
  refuses a program that asks for a glibc above 2.34, or for a library a bare system may lack.
- **The licences.** `scripts/licences.ts` lists those of every crate in the four programs, by the
  lockfile, of Rust's standard library and of the page. A crate that brings no licence text stops it,
  unless its maker's text is kept in `licences/`. `make deny` judges the crates' licences, and the web
  build those of the page's packages, colour grammars, icons and themes, by the same list in
  `deny.toml`. Neither sees C code inside a crate, which is SQLite alone, in the public domain, nor code
  copied into ours by hand.
- **The name** is what the `bazhen` in it says to `--version`. Between releases that names the commit;
  a release's own number is refused where files were changed.

Order, times, owners and rights in the archive are fixed, and the builder's folders are left out of the
programs, so the same commit gives the same archive wherever the same Rust, C compiler, linker and node
build it. Between two computers nobody checks that.

`make test-archive ARGS=<archive>` tries one as a person would (docs/standards/testing.md).
`.github/workflows/release.yml` builds and tries one on Linux, x86-64 and Arm, and on a Mac: for a change
to the packaging and when started by hand, where it keeps only a list of the files, and for
[a release](releasing.md).

**Proving the daemon** _(planned; today `/v1/health` names the page's address but
carries no instance id)_. The app asks the daemon over its owner-only Unix socket for
its port and an instance id, and loads the page only when `/v1/health` over TCP answers the same
id, before every load, reload and navigation: while the daemon is down any process can listen on
its port, and this keeps a stranger's page from the bridge and every key.

**The daemon outlives the app.** The app starts it detached and under the captured environment. One
that runs already, whoever installed it, is attached to, never restarted. Quitting the app stops
nothing.

**The port** stays put, since the address keys the page's storage, pairing and links
(`crates/bazhen-config/src/port.rs`). It is `BAZHEN_PORT`, else `daemon.port`, else the one kept in the
state folder, else 6226, and one of those in use refuses the start. Only a first start, one that finds no
database and so no paired browser, picks another when 6226 is in use: one from 6229 to 6240, which it keeps
for every later start, and says so. The port is taken before the database is made, so a first start cut
short is still one the next time. The app never guesses the port; it asks over the socket.

**Who the app is to the daemon.** The app gets its pass over the daemon's socket, where the caller is
named by its process, so the app launched normally is the human. Launched from inside an agent's
terminal it would be that agent, which gets no pass, and so can open no stream.

**Processes and baseline.** Main (windows, the Mac's menu, tray, notifications, deep links,
proving and starting the daemon), one sandboxed renderer per page, a preload bridge of a few
typed calls for this computer's page alone. No Node in the renderer and no PTY in Electron. Context isolation, sandbox,
navigation and redirects pinned to the daemon's origin, new windows denied, http(s) links to the
OS browser, a permission handler allowing notifications and clipboard writes, every IPC message's
sender frame checked, and fuses in release builds. Starting the daemon is main's alone, never the
page's.

**Keys and menus.** On Linux and Windows the app sets no menu, so every chord reaches the page and
the page owns every key. A menu there would run an accelerator as well as the page's handler for a
key the page doesn't consume, so a menu item that shows an app key displays the chord without
binding it (`registerAccelerator: false`) and its click runs the page's action. A Mac needs a menu,
and ⌘ chords go through the menu bar first; until that is measured on a Mac, no Mac menu item
binds an app key.

**Packaging and updates.** `make desktop-files` packs the app for the system it runs on, around the
programs in the archive of `make release-archive`, into `target/desktop/`
(`scripts/desktop-files.ts`). For Linux that is a .deb and an AppImage, x86-64 or Arm; for a Mac with
Apple's own processor, a .dmg and a .zip of the same app, for macOS 13 and later. It stops where the
app's version (`apps/electron/package.json`) isn't Bazhen's. electron-builder does the packing, but
these are ours:

- **The AppImage's last step** (`scripts/app-image.ts`). electron-builder's start script gives up
  Chromium's sandbox where the system refuses it. Ours (`apps/electron/pack/app-run.sh`) sets no
  variable and never does: where the app can't open for want of a sandbox, it says in a window that
  this computer needs the .deb, and ends. The AppImage begins with the AppImage project's static
  runtime, which needs `fusermount3` and not libfuse2. The licences of what is in it are in
  `licences/appimage-runtime/`.
- **The .deb's two scripts**, which run as root. The first puts an AppArmor profile that lets the app
  have user namespaces in `/etc/apparmor.d/dev.bazhen.app`, where AppArmor runs and can read it;
  the other takes it away when the package is removed. No program of the package runs with root's rights,
  and nothing is linked into `/usr/bin`.
- **The Mac's first signature**, by no one, as `make desktop-app` gives it. electron-builder would sign
  Bazhen's programs anew too; so they stay as they were built. The .dmg and the .zip are made of the app
  once it is signed.

It then unpacks both files again and stops where one isn't as it has to be (`scripts/desktop-checks.ts`):
the fuses read back from the program, the app's archive holding its built code and nothing more, no file
beside Electron's own that names the switch against the sandbox, every file root's alone to change, and
nothing of the builder's name, computer and folders in any of them (`scripts/builder-traces.ts`, which
`make release-archive` runs too). Off are the fuses `runAsNode`, `nodeOptions`, `nodeCliInspect` and
`grantFileProtocolExtraPrivileges`; on are `onlyLoadAppFromAsar` and `embeddedAsarIntegrityValidation`.
On a Mac it also looks at the signature, at the macOS each program asks for, and that both files hold the
same app.

`.github/workflows/release.yml` builds the files and tries them, beside the archives.

**Signing for people** is a script of its own, `scripts/sign-mac.sh`. It takes the unsigned .dmg and
signs what is in it from the inside out, with a Developer ID certificate, the hardened runtime and a
timestamp: Bazhen's four programs, Electron's frameworks and helpers, the app. Only the app and the
helpers that run a page's code may make code as they run (`release/mac/jit.plist`), and only the app may
ask for the microphone (`release/mac/app.plist`), as a Mac asks in its name for a program in one of its
terminals too. Bazhen's page is refused it all the same. Nothing else is entitled to anything. Apple then checks the app, whose ticket is stapled to it, and after that the .dmg
it is packed in. It uses nothing but macOS's own programs, and the certificate lies in a keychain that is
there only while something is signed. What those programs say goes to a file, as the log is public.
Where Apple hasn't answered within an hour, the script keeps what it sent, and a later start goes on with
the same file and the same question.

A release's .dmg is signed by a job of `release.yml` that runs nothing else. In the next one, without the
certificate, `scripts/signed-files.ts` looks that signing changed nothing but signatures, and makes the .zip
and the archive anew from the signed app: so the same four programs are in all three. A program by itself
can carry no ticket, so a Mac that got the archive through a browser asks Apple at its first start, and has to
be online then. The hardened runtime takes variables named `DYLD_…` from Bazhen's programs; a login
shell that sets them still has them. On a pull request all of that is done with a certificate made in the
run (`tests/signed/made-up.sh`). `.github/workflows/mac-signing.yml` tries the script alone, on a stand-in
for the app.

_(Planned)_ electron-updater ships
with the first build anyone else installs, since the app shows the daemon's pages and keystrokes in
Chromium. An update installs the new programs
beside the old and restarts only a daemon the app started, at a quiet moment or with consent.
Terminals survive the restart only while the new daemon speaks the running holders' protocol
major, so a release keeps that major, or the updater says which terminals would end and asks.

**Tests.** The browser e2e stays the main suite. The Playwright `_electron` suite that drives
today's window grows with the app: it starts, proves the daemon, loads the page, holds the baseline,
passes the keys, starts the daemon under the login shell's environment, and restarts on update
with live holders. It can't start the packed app, whose fuses keep Playwright out, so
`tests/packed/try.ts` and `try-mac.ts` try that from outside, on a throwaway machine
(docs/standards/testing.md).

## 7. Routes, sizes, focus

**Routes.** One typed table, `shell/routes.ts`, each route with a parser, a builder and typed search
params _(planned)_, read through one hook, `useRoute()`, on path URLs (`/` goes to `/needs-you`):
`/needs-you`, `/agents/:id`, `/agents/:id/files/*path` (the same page, with that file of the notebook
open in its Details), `/shells/:id`, `/tasks`, `/tasks/:id`, `/tasks/:id/files` (the same page,
opened at its files), each by the task's short id (`/tasks/LK-214`), which one opened by its long id
turns into, `/notebook/*path`, a file of the notebook, or with a slash at its end a folder of it,
`/settings`, and `/presets`, what agents start with, with a page for
each part: `/presets/:key`, `/presets/all/text`, `/presets/all/reminders` and
`/presets/tools/:harness`, and `/spending`, what agents spent; later `/projects/:id`. `/tasks/:id/files/*path`, where a
task's file had its page before, turns into the file's in the notebook. Routes never take `/v1`, `/assets` or `/files`. The daemon
never answers a path under `/v1` or `/files` with the page, so `/files/…` _(planned, with
`/v1/files`)_ is its sandboxed-file route's alone: a grant URL reaches its file or a 404, never the
app. Under `/assets` a path is the bundle's file or a 404. The daemon serves the page for every
other GET, a path with dots included, so `/notebook/notes/plan.md` reaches the app. The three names
are matched as sent: `/V1/…` and `/%66iles/…` reach no route, and load the page. Deep links and
notifications open the same paths. A screen moves the page with `navigate(route)` or a `RouteLink`,
a real link that a plain click follows in place; `app.tsx` hands the shell each route's screen, as
what fills the centre and, if it has any, what fills Details: a route without shows no Details, no
button for it, and its key does nothing. It hands it the rail's lists the same way (`rail`), drawn
in the rail, its drawer and a compact window's Fleet tab. While a pointer is over those lists
(`useRailPointed()`), or the keyboard is in the agents', they hold their order, so no line moves
under a press; the agents' new one waits behind a button. A path no route takes shows a not-found
state in the centre.

**The current project.** `shell/project.tsx` keeps one project current, for the rail, the agent keys
and the switcher (`useProjects()`). Opening a live agent makes its project current, once a move, so
one picked after stays picked; otherwise it is the one this device had last, or the list's first
with an agent. The list is the daemon's: the projects the person made, and No project, in the order
they keep them in, which Settings changes. Nothing else is a project: an agent is under the one it
is labelled with, in any case, and else under No project, and a screen names a label only through
`useProjectName()` or `projectOf()`. The first nine have a key each, by place
(`shell/keys/ProjectKeys.tsx`). Where there are more than one, the person can have all shown instead:
the rail then lists each one's agents under its name, the agent keys go through them all, opening an
agent leaves it so, and none is current. What needs one takes the open agent's (`startsIn`): a new
shell else opens at home, and the start form else asks. The current one stays though the order changes or its agents end.
The device keeps its id alone, or that all are shown, through the host's storage
(`host/device-storage.ts`), apart for each computer's Bazhen it opens, but not No project shown only
as the list can't be read. The Tasks screen starts in it, or in all, until the person picks
there; that pick is kept for the page's life (`screens/tasks/choices.tsx`), not on the device. Ended
agents aren't narrowed by it.

**Addresses in what others wrote.** A terminal's program and a note's writer can print any address, so
one place says where each leads (`destinationOf`, `shell/addresses.ts`): to a page of this Bazhen,
which opens in place as a link of the app does, or out of the app, by the host's `openExternal`, to a
tab of its own or the person's browser. Bazhen's own are those at the page's origin or at the address
the daemon serves the app at on its own computer, which its health tells the page: through a tunnel an
agent there still prints that one. 127.0.0.1, localhost and [::1] are one computer's names for itself.
A file at `/v1/files/` opens outside. Nothing else opens: no other scheme, no address with a user's
name in it, which can pass for another site's, and none of Bazhen's own that is no page, which the
desktop app would open in the app's place. `terminal/` takes the answer through `LeadsContext`, knowing
no route. Where an address in a plain text begins and ends is one rule too (`addressesIn`,
`terminal/addresses-in.ts`), which the terminal reads its rows by and `Addressed`
(`shell/Addressed.tsx`) what an agent wrote: a question in Needs you, open or answered, and an opened
message. There a file or a task of Bazhen's goes by a short name, what is in a task's folder from the
task on, and a site by its whole address, as the browser reads it. In Needs you the whole path of a
file or a folder in the notebook is a link too (`shell/notebook-paths.ts`): the view says where the
notebook is, which the page can't know, and its health doesn't, as that is told without a pass. An address that a cut text ends in stays words, as half of one leads elsewhere,
and so does everything a permission request shows: a person reads there what they allow.

**A question.** What an agent asks has a title, its first line, and below it paragraphs and simple
lists (`screens/needs-you/asked-text.ts`), and nothing else in it is markup. The daemon refuses an
agent a first line over 120 characters; one that long, as in questions from before that, is drawn as
text with no title. The answers it offers are the row's `asks`, which the daemon reads from what the
agent wrote (`bazhen-work`'s `task_verbs/escalate.rs`), so the CLI and the tool share its rules.
Nothing is picked beforehand, a second press takes a pick back, and a pick sends nothing: Send does,
with the words beside it, as one text (`answerOf`). A pick is kept in `store/drafts.ts` as words
are, while its question is open.

What a harness asks with a tool of its own is the same card, one part a question (`Question.tsx`).
Its adapter reads the questions strictly (`bazhen-harness`'s `asked.rs`): one with a field it doesn't
know is shown, and answered in the terminal. The reply then holds the answers by question too, which
the daemon holds against what was asked (`attention/given.rs`) before the adapter puts them in the
harness's own form. Claude Code's docs don't give the form its hook takes an answer in, so a test
asks the real one. If a version stops taking it, the call fails or goes unanswered, and the model is
told so and goes on: no agent waits for an answer that was given.

**The notebook's files.** Each file of the notebook has one page, at its path there, whichever task or
agent it is of: `NotebookFileScreen.tsx`, in the centre, with the files it is among beside it. The
daemon says whose folder that is (`GET /v1/notebook/*path`), so the page knows no folder's name. A task's
page lists what its folder holds, and each opens there. Back names the page the person came to the
notebook from and returns to it, however many files they picked in the list since. From a file opened
by a link in another it names that one, which in Markdown is scrolled to where it was left; an HTML
page's frame is closed to the app, so it starts at its top. By the file's address alone it goes to its
task. In a
room too narrow for the list beside it, the file's name opens the list.

**The notebook's folders.** A folder is read as it is opened, never the whole
(`GET /v1/notebook-level`, `subjects/notebook-level.ts`): at most 200 rows, and the next 200 where the
person asks. The open ones are read again as the files of a page are. The first page shows what was
written last or the folders (`ByFolder.tsx`), as this device was left in each project
(`store/notebook-view.ts`); a kind, a time or a word gives the list in place of either. Beside a page
the tree starts at its task, else its project, else its folder at the top (`Beside.tsx`), under the
path up from there. It stays where the person put it for each page in it they go to, and starts anew
for one outside. A closed folder that holds the page is marked in its place. A tree draws only the rows in sight (`PageTree` of web-ui), so what scrolls it is
around it. A compact window has no tree: each folder is a page (`FolderScreen.tsx`), and over a file
the list goes a folder at a time. A folder that tools fill is named there, and doesn't open.

**What was opened last.** The reader tells the daemon of a file once it is drawn, once a visit
(`subjects/notebook-opened.ts`), so the list is the same on every device; one that an agent's Details
bring back by themselves isn't told of. The first page shows the last five of the chosen project
(`OpenedLast.tsx`) over what was written last, which waits for them so that no row moves under a pointer.
Over the folders they stand only while the cursor is in the empty search field (`use-in-search.ts`),
and the tree is back at its place as they go. A kind, a time or a word puts them aside.

**What a page asks to decide.** An agent marks a decision in its page with `data-decision` on an element
and each answer with `data-option` on one after it, as `bazhen inbox escalate --option` writes them.
Only the daemon reads them (`GET /v1/notebook-decisions/*path`, `page_decisions.rs` of `bazhen-work`),
as a browser would find them, so whoever asks gets the same decisions and the same mistakes. It gives up
a page nested too deep, with too many elements, too long a mark or too slow to read, reads one page at a
time, and an unchanged one only once, but one that was too slow again after a minute. The human's answers go to the agent they choose in one message of theirs
(`POST /v1/notebook-answers`). Each names the decision by a digest of its words, so a page that asks
something else by then has nothing sent. The message says which words are the page's and which the
human's, and the page's stay one line each inside the quotes.

An agent asks about such a page with `bazhen inbox escalate --page` (`asked_pages.rs` of `bazhen-work`).
What the page asked, and which of it is answered, is kept beside the question in Needs you until that
closes, never the answers. Each send reads the page again and counts for every open question about it:
a decision is the same only word for word. A question closes once all the page asks is answered, by
that send, never because a file changed: an agent that takes the last open decision off its page takes
its question back. The card reads `work.asked_pages`. The panel reads the open questions with
the decisions, and while there are any, it takes as answered what counts for each of them (`knownBy` in
`answering.ts`), so an answer sent from another device shows here too.

The app puts a number beside each decision in the page and a ring before each answer (`marks.ts`), as
links of its own that the browser blocks and tells it of. Chromium empties a frame as it blocks a link
in it, so there each opens in a hidden frame of its own, which shows the press by being empty until
the app has taken the step back (`pressing.ts`). A press in the page only picks: a pick is taken back in the panel,
by a second press on it, as the browser's Forward may press a link in the page once more. That is taken for
no press where the person has acted elsewhere since. An answer takes the press on all of it, but by its
ring alone where the page's style leaves it no place of its own, or where something in it scrolls or
opens by a press (`covering.ts`). What is
answered and which decision is at hand, the same in the page and the panel, shows in the page with no
script: the app sends the frame to a place in it (`showing.ts`), and the style, in a layer the page
can't outdo, keeps what that place says once another is gone to. In a narrow window the panel is a
sheet over the page's foot, at one of three heights (`AnswerSheet.tsx`), and not modal, so that the
page can be pressed above it.

Agents write these files, so what one holds is never trusted. The reader (`Reader.tsx`) opens only a file
in its folder's current list, at the address the list gives, and reads at most 1 MiB, or 10 MiB of a web page or a picture. A PNG, JPEG, GIF or WebP is one by its first bytes,
whatever its name, and is drawn from a blob of that type (`Picture.tsx`), if it has no more than 50
million pixels and, where less motion is asked for, at its first frame alone. Markdown is read by
`marked`'s lexer alone and drawn as the app's own elements (`Markdown.tsx`): HTML in it shows as it
is written, and only an http(s) address, a page of the app, a file of the notebook or a heading of
the page is a link. HTML is drawn in a sandboxed frame that runs no script, from its text
(`framed.ts`): what could load or open an address is taken out of it first, and a policy of ours in
front lets only its own styles and written-in pictures show, so a link out of it is plain words
unless the app gives it an address. A link to a site has the browser open a tab of its own, the one
thing the frame's sandbox allows, with no hold on the app's page and no word of it; the desktop app
gives it to the person's browser. A whole address of this Bazhen opens its page in place, as a link
to a file does, and one of its own that is no page stays plain words. One to a place in the page
goes there, and opened in a tab of its own shows nothing of the file. A button shows the file as its
text. `index.html`'s own
`frame-src 'none'` holds a frame to what the app writes in it, and is also how a link to another file
of the notebook opens, as a frame with no script can't tell of a click: the app gives the link that
file's page as its address, the browser blocks the frame's way there and reports it to the app, and
the app goes there itself (`Frame.tsx`). It goes by no address but those it gave the page. Chromium
leaves a step in the history as it blocks one, which the app takes back first (`leaving.ts`). Any other text shows as it is, and so
does Markdown or HTML that would come to more than the app can draw at once, as a few kilobytes can.
No more than 1 MiB is ever shown as text: a larger web page is drawn as a page or not at all.
Where a web page can't be drawn, or is over 10 MiB, a link opens it in the browser at the daemon's
own address of the file. The answer there is sandboxed with no scripts, and shows only the page's own
styles and written-in pictures, so those it takes from other files are missing.
A page of either kind shows the pictures its text names that are files of the notebook, and loads no
other (`pictures.ts`). One of another folder is found as a link to it is, in that folder's own list,
which the app asks for by the file's path, for 10 folders a page at most (`useFilesElsewhere`). The
app reads each as it does one opened by itself, in the page's order, until the page has 50, or 20 MiB
or 100 million pixels of them. An HTML page has them written in as data before it is drawn, so its
frame still loads nothing. In Markdown one that can't be shown is a link to it that says why; above
an HTML page a line says how many it is without.

**A chart's text.** Mermaid reads it, and a stranger may have written it, so the library never runs in
the app (`screens/task-files/charts/`). A page that has a chart opens a closed place of its own
(`closed.ts`): a hidden frame with no origin, whose policy allows its one script, by its hash, and a
worker from a blob, so nothing in it can load or reach anything. The app reads the library as text and
hands it in, and it runs in a worker without the means to keep anything or to start another worker.
Between the two is a second worker (`relay.ts`), so that nothing the first says holds up the app's
thread: it passes on one answer for each chart, and ends the library's worker at the first message
that is anything else. The app takes the frame away with the page, and as soon as a chart takes over 4
seconds or answers with what isn't a chart's picture; the next chart has a new one, and one asked for
just as its worker ended is asked for once more. A page has 50 charts drawn at most, none begun after 10
seconds in all, and holds at most 3 MB of their pictures at one time: one past that is its text. What comes back is two SVGs of at most 300,000 characters each, about 370 lines
of a flowchart, well formed and held to the elements and attributes mermaid draws with (`plain.ts`), so
that nothing in them loads or runs, and to fewer parts than would hold a browser up. They are only ever
shown as a picture, never as elements of the page. `scripts/chart-drawer.ts` makes the library one `.js`
file, which the kill check of a release reads, and which a page with no chart never loads.

A block of code named `mermaid` is such a chart wherever Markdown is drawn: a file, a task's texts and
what an agent is told (`charts/Chart.tsx`). Its one picture holds it in the theme's light and its dark
colours, so a switch between them draws nothing again. Those come from the tokens' own table
(`charts/colours.ts`), as a build settles the page's tokens for one of the two. A chart that would be
shown under 60% of its size is drawn again to fit its place, from top to bottom if need be. Where that
isn't enough it is shown whole down to half its size, and scrolls sideways at 60% in a place narrower
still. It is drawn anew as its place changes only where it would come out otherwise. Pressed, it is
large over the page, a step of its history as a picture is (`openChartOver`). One that isn't drawn is
its text, with why, and with the line of a mistake marked.

In a web page a chart is a `<pre class="mermaid">`. `framed.ts` hands out the texts of those it finds as
it first reads the page. Once all are drawn, or after 5 seconds (`useAllDrawn`), it reads the page again
and puts each picture in its chart's place, with its text folded under it, before it closes the page off:
the page is then read again as any other, so its policy and its sandbox stay as they are, and nothing in
it runs. A chart that asks for a decision, or is an option of one, stands within its own element, which
keeps that mark. The pictures are written in as data, as the page's others are; a page that can't be
read with them stands with its charts' texts. Where the 5 seconds went by before the library came, it
stands with them at first, and is written anew, once, when that has come. A chart leads to an address of the app's own
that the page can't guess, as the answer to a decision does, and a press on it shows it large; if the page
is written anew without that chart meanwhile, it is let go (`dropChartOver`). A page that names no
`color-scheme` has its charts in light colours. They are drawn once, for the width the page opened at:
drawn again, it would lose the reader's place.

The task page draws what was asked for, the notes and the finish note the same way, as files at the
top of the folder (`screens/tasks/Texts.tsx`), all within one page's limits for pictures. Each line
of them stays a line, as many are written with no thought of Markdown.

**An agent's own files.** An agent keeps files in a folder of its own where its preset names one
(`notesFolder`), or where one was set on it, which comes first. Its Details name it, set it
(`screens/agent/NotesFolder.tsx`) and list them (`screens/agent/LatestFiles.tsx`) over its own facts, and under its task where it has one, whose files
are listed apart. They open in the same reader, in Details' own place, which leads to the page each has in
the notebook, and Back there to the agent with the file still open.

**Files pinned.** Details list the five files of a folder written to last, over them those the person
pinned (`screens/agent/LatestFiles.tsx`), so one read all day stays there. The daemon keeps the pins,
each by its file's path in the notebook (`POST /v1/notebook-pins`), for the person and no agent, and
each list of a folder's files names those pinned in it, so every device has them with the list. The
button is in the open file's head (`screens/agent/FilesInPlace.tsx`), but not for a file past the list's
end, of which nothing says whether it is pinned. One that is gone is in no list, and is pinned still
once it is written again. A pin follows its task's folder, but no file that is renamed. It is the same
pin as on an agent's line (`screens/PinMark.tsx`).

**A file open beside a terminal.** The address names the file, by its whole path in the notebook as an
agent's task and the agent each have a folder, so a reload, a link and the browser's Back show the same
(`screens/agent/FilesInPlace.tsx`). It says what is seen: coming to it opens Details, and hiding them, or
showing another panel in their place, goes to the agent's own address. Details that
only give way to a narrower window keep it. Its name opens the files of the
folder it is in, that one alone, as the notebook lists them (`screens/notebook/InFolder.tsx`), and one picked
there opens in the same place. The folder's list ends at 500 files, so one it doesn't name is asked for by
itself. To the shell it is the same place as the agent
(`useMove`), so opening a file or going back from it leaves Details at full size, and puts away nothing
that is open over the page; `navigateWithin` makes such a move. Going to the agent itself, from the fleet
say, brings its terminal in view, and leaves a file that is open there open.

Details show what they last did: the page remembers, until it is loaded again, the file last open in each
agent's, and the files whose links led to it (`shell/open-files.ts`). Going to the agent by its own address makes an entry
marked `waits`, and once its Details are seen, at once or as they are opened, the file's address takes that
entry's place, marked `recalled` (`recallFile`). So it is one step of the browser's, whose Back leads on past
it. The terminal has the cursor meanwhile. The file is forgotten once the agent's own Details are gone back
to: by the file's way back, or by the browser's to an entry that isn't marked. A recalled file that is gone
by then gives way to them too. Hiding Details isn't going back, so the file waits.

**An agent's task.** An agent's Details have the task it is on over its own facts
(`screens/agent/AgentTask.tsx`), or the one whose work it finished last where it is on none. Both it
and the task's page draw the task with `screens/tasks/TaskParts.tsx`, which has the order of the parts;
`screens/tasks/TaskSections.tsx` has each part once. Given the way `to` the task's page, as in Details, a
part shows its start only: a few links, subtasks, files and notes, and a few lines of what was asked
for. Whatever is left out is one link away on the task's page, so Details stay short. A file opens
in Details' own place, so the terminal beside it stays: `LinksTaken` (`shell/router.tsx`) has the first
call on a plain click of the links within, and one it doesn't take goes where it says.

**The device's settings.** `shell/device-settings.ts` keeps them for the page's life: `app.tsx` makes
one store over the host's storage and hands it down, and the Settings screen reads and changes it.
It checks a value as loading does and stores nothing it can't use, leaves a stored one it can't use
as it is until the person replaces it, and follows the device's other tabs. An open terminal
takes a new font, text size, Option key or key map on the stream it has; one held off the page,
where a font can't be measured, takes the font and the size as it is shown again.

**Size classes.** Four, by the `size-class` tokens (`docs/standards/ui.md`): `compact` under 600 px
wide or 500 tall, `medium` under 840, `expanded` under 1200, `large` from there. One source,
web-ui's `sizeClass()` in `viewport.ts`, read only by `shell/`, through `useSizeClass()`, which
decides which regions show and how. At every size but compact a top bar runs over them, with the
project switcher, the button that shows and hides the fleet, the ways to Needs you, with how many are open, Tasks, Go to, the shortcut list and Settings; the fleet's drawer covers it, so it
has a Keys button too, and compact's Fleet tab has the switcher, with a link to Settings beside it. Large and expanded set the rail beside the centre, and medium puts it in a drawer. Details stand at the right of the
screen, open at first in a large window alone. There they, an agent's Changes and its Shells follow one rule (`shell/right-panel.tsx`), by the
width of the centre and not the window's class: one stands beside the terminal while that keeps 60 columns of its own text and
the panel its least width (320px for Details and Shells, 400px for Changes), and else has the whole room, if asked for, or steps aside.
Its edge resizes it, to one width for every agent and shell, kept on the device for each panel; the terminal
is laid out again once, as the edge is let go. Compact shows one region at a time over
tabs at its foot: Needs you, Fleet, the agent or shell opened last, and Tasks, whose tab holds a
task's page too and goes from it to the list. Settings takes the agent's tab while it is open.
A screen can go without the rail (`noRail`), as Settings, Presets and Spending do: there no size with a top bar has the
rail, its drawer or its button, and its key does nothing. Settings has a
link back instead, to the page it was opened from, or home. The shell hands a screen with Details what shows and hides them, through `DetailsContext`, for
it to draw on its terminal's line with `DetailsButton`. That line runs over the screen and Details
both, so its buttons stay where they are as a panel opens: the shell has a place for it, which the
screen fills with `ScreenLine`. In a compact window an agent's screen draws its Details as the last
of its tabs (`hasTabs`, `DetailsTabContext`), and its tabs are its line. Under the line the terminal and the panel at its right are one grid
(`PanelRoom`), which an agent's screen puts its Changes and its Shells in too: one of the three is at the right, or Shells
are under the terminal, and a move from one place to the other draws no terminal anew. `store/panels.ts` keeps which is
open, for every agent, where Shells are, and their sizes, and with them the width of the column beside the text on a task's page. The shell hands each screen, and its Details, the class it
is drawn in, as an agent's shells are tabs when compact; at any other size they sit in a dock,
if the agent's screen has the room (`docs/standards/ui.md`). Screens get the space
they're given; a component still uses CSS media and container queries to draw itself at a size. The
page is sized to what the window shows and never scrolls; each region scrolls inside itself. The
centre is a column: the banner (§8), the terminal's line on a screen with Details, then
the screen, with Details beside it or in its place. A screen fills the rest (`flex: 1; min-height: 0`) and scrolls its own content in a
pane of its own, so its head and the banner stay in view. The pane is the shell's `ScrollPane`, one
per screen: a labelled region that takes focus, as Page Down and Space scroll only what holds focus
or contains it. A screen that doesn't fill the centre, such as an empty state, scrolls with it. A
compact window's tab fills the frame beside the tabs the same way.

**Ways back.** `navigate` keeps with each history entry the pages behind it, so a reload and the
browser's Back and Forward have them too, and a way back leads to the last (`useCameFrom`). A link or a
key puts the page left behind the next one; a page already behind moves to the end, so none is there
twice. A way back (`going: "back"`) takes the page it leads to with only what was behind that, so each
press leaves fewer and no two pages lead to each other. Pages looked through side by side, those of what
agents start with, the notebook's files and one agent's, aren't behind each other, but for a file
opened by a link in one (`going: "into"`).

A picture that a notebook file links to opens over that file (`openOver`): an entry of the same address
that keeps the picture's path as `over`, so one step back closes it, and so do its button, Escape and a
press beside it, and the Back key, which any other modal holds. The list of files, a shared link and a new tab open the picture's own page.

**Back and forward.** Their keys step through the app's own pages (`shell/steps.ts`) in every window,
and so do Alt with Left and Right in the desktop window off a Mac. They go by `window.navigation` where
there is one, and a press while a step is on its way goes one page further than that. A jump inside a notebook's HTML page is a step of
`history` alone, and a dead one once that page was left and come back to, so they pass it over. A key
pressed in that page goes to its frame, which is closed to the app. The desktop app's main sees it
before the frame does and gives the page the presses it takes (`keys/frame-keys.ts`, and
`apps/electron/src/frame-keys.ts`), which the frame then doesn't get; every other stays the frame's.

**Focus, keys and overlays.** `shell/` owns the app's key registry (`shell/keys/`), names the regions (top bar, rail,
centre, Details, dock, toasts) as landmarks F6 moves between, and mounts one overlay root and the
`Toasts` region. Every overlay mounts in the page's `#overlays`, beside the app's `#root`, so
behind a modal React Aria hides the whole root. Screens register keys with `useAppKey`; those that
work only on a part of a page, while focus is in it, are below. While a
modal is open every app key stands down, and Escape and the dialog's own keys answer it. Screens
show a toast with `useToast()`, whose `show` answers its key and `close` takes it away; a refusal of
a person's action is one, with Try again, rather than words on what they pressed, but a form that
stays open says its own refusal, beside what to change. When a
move, or an overlay closing, leaves focus on the page, the shell puts it on the screen's
`ScrollPane`, or on the centre where the screen has none; F6 to the centre, with nothing in it
focused before, lands there too.

**Keys inside a page.** A key that works on a part of a page alone, as A does on a card in Needs you,
is a row in `LIST_KEY_TABLE` (`shell/keys/table.ts`), which the list of keys shows. The part says what
each of its keys does now, as it is drawn, with `usePart` (`shell/keys/part.ts`):

```tsx
const { part } = usePart((stop) => ({
  "cursor.move": step,
  "tasks.close": stop ? () => close(stop) : undefined,
}));
return (
  <section {...part}>
    {tasks.map((task) => (
      <TaskLine data-stop={task.id} />
    ))}
  </section>
);
```

- **A key that does nothing now is left out,** and is then the part's around it, else the browser's.
  The part nearest to focus is asked first. One with parts in it gives them `inside` by `PartContext`.
- **`data-stop` names what focus can stand on.** `stop` is that name, and `shell/keys/stops.ts` finds the
  next one, goes to one by its name, and tells whether it is in sight. What is picked, written or
  open comes from the page's data, never from what is drawn.
- **A key is taken on its way down to what has focus,** as a button takes Enter and Space for itself
  before they come up again.
- The app's own keys come first, then a terminal's and those that type text. A row that is `inText`
  works in a text field too, and an arrow that is so at its `"edge"` leaves one where the caret has no
  line to go to.
- **A row that `waits` is one that answers,** and so may a press of the browser's own, by Enter or Space on
  a button. Neither counts for half a second after focus came to another part (`shell/keys/wait.ts`),
  whatever took it there, so each thing that can be answered is a part of its own. Nor do they press what
  isn't in sight: they go there first. A link answers nothing, so its Enter waits for nothing. A key that presses another button than the one with focus names it:
  `{ presses: "allow", run }`. The outermost part keeps the wait for all in it, and tells `onEarly` of a
  key it held.
- A key that isn't in the table is an error, in its types and as it is pressed.

**A kind of card in Needs you.** What it is called, its colour and what it offers come from the daemon,
so a kind the page doesn't know shows with all of it. What a kind has of its own, as the box a
question has from the start, is one entry of `KINDS` (`screens/needs-you/card-kinds.tsx`). An action is
one entry of `ACTIONS` (`card-actions.ts`): its name, its call, and its key where it has one. It can be
gone to and pressed by keyboard without one. The page leaves out an action it doesn't know.

Opening an agent or a shell puts focus in its terminal once that is drawn, by a tap as by a click or
a key, on every device. `navigate` asks for it (`shell/terminal-focus.ts`), so a way
of opening one needs nothing of its own; an agent's room asks for its own shells, by the terminal's
id. A step back or forward to another place asks too, the browser's own included (`followSteps`). A page
load and a `replace` don't, and arrows, J and K in a list only move along it.
A press since, by key or pointer, or another page gives it up, and an open dialog or menu is waited
for. A key pressed outside a terminal, or down as focus is asked for, never reaches a program, its
repeats included, until it is let go or pressed anew in one: Enter could answer an agent's question.

**A terminal open in several views.** One view holds the lease: only its keys reach the program.
Input takes it (a key, a paste, or a click the program asked for), and in the web app so does a
person putting focus in the terminal or clicking in it, or on the ground beside a grid smaller than
its room, once they are still for a moment (`terminal/take-on-focus.ts`): never while a mouse button
is down, nor with text selected, as the new size would move the text. A press in a program that
asked for the mouse is input too, and goes to it at once, unless taking the terminal would change
its size: then the press, up to its release, is kept from the program (`terminal/hold-press.ts`) and
only takes the terminal, as a click does but on any button, for the cell it names may hold something
else at the new size. So is one made in the moment after a take, before the grid of the new size has
come. Nothing else does, a page load and another view's take included, so two windows can't trade it
back and forth. A connection lost gives up a take still to come, as another view may have taken the
terminal since. The terminal takes the driver's size, so a phone driving gets a grid that fits it,
and with no driver it keeps the size it has: a view opening, or the driver's leaving, does not
change it. The one exception is a terminal no view has sized yet, whose first open must get its size
right: the first interactive view to open it sizes it, before its screen is drawn. That view goes on
sizing it while it is open and shown, until any view drives: a page measures again as its font
arrives. The holder remembers that a size was set (`sized`), so no later view does this, across the
daemon's restarts too.
A shell or an agent the page starts gets the room the page last had for a terminal
(`terminal/last-room.ts`), so its program first draws at about the size it will have. That is a
guess and not a sizing: the first open still corrects it. With no terminal shown yet the page sends
none, and the daemon starts it at 120x40.
The daemon also keeps the size each terminal last had, so restarting a lost shell or relaunching a
lost agent starts the new terminal at it: a guess too, which the first open corrects.
A view nobody can see says so (`shown`): it gives up the lease, leaves the size alone, and takes the
lease again only by input or focus once shown. Each attachment starts out shown. In the web app that
is a terminal kept once hidden, and every terminal of a page in the background. A program that asked
for focus reports is told it has focus as the lease is taken, before any key, as a view that
doesn't drive can't report it.
A view that doesn't drive scales the grid to a readable floor, then pans after the cursor. The
lease is the terminal widget's own state; no store, subject or route carries it.

## 8. Loading, empty, error, offline; and a budget

Every subject hook returns one shape:

```ts
type Async<T> =
  | { status: "loading" }
  | { status: "ready"; data: T; stale: boolean } // stale: kept from before a disconnect
  | { status: "error"; error: Problem; data?: T };
```

Four web-ui pieces draw it, the same way on every screen: a skeleton for `loading` (none under
300 ms, `Skeleton`), an empty state with what to do next (`EmptyState`), an error with Retry and
the daemon's words made plain (`ErrorState`), and one app-wide banner over stale data, at the
head of the centre, while the daemon can't be reached (`useConnection()`). While the
daemon refuses this browser as unpaired, a form that pairs it stands in the whole shell's place.
Once the page is back on a daemon that serves another build of the page than its own, the same banner
says that Bazhen was updated, with Reload: health names the build served, for as long as it is the one
the daemon started with, and the page's own is in its `bazhen-build` meta, which the dev server's page
lacks. Where that build speaks another protocol, the daemon refuses the page's terminals, so the banner
says that they have stopped, and can't be closed. The reload takes what is half written in Needs you over to the new page in the tab's storage.
With neither to say, the banner says that a newer version of Bazhen is here, until the person closes
that, which holds for that version on every device (`NewVersion.tsx`). Last comes, in the desktop app,
that there is a newer version of the app (`OlderApp.tsx`); closed, it stays so in that app until a newer
Bazhen runs.
A daemon that speaks another protocol, and serves no newer page, gets a toast with Reload and the
steps to restart it, which closes once the builds match. While Bazhen has no project, live agent or open shell, and nothing needs the
person, Needs you draws `Welcome` in place of its head and its empty state. No screen uses Suspense
for the daemon's data.

**The budget, at 100 agents and 20 changes a second:**

- A change re-renders only what shows it, held by a re-render test per subject.
- Script under 15 ms a second on a desktop, under 30 on a CPU 4× slower; no long task.
- The path from a key to the daemon does nothing else (`docs/standards/ui.md`).
- No list virtualizes until one measures over budget; the rail is the first candidate.

## 9. How the rules are held

The app's import rules are in `scripts/lint-config.ts`'s matrix, as its `apps/web` area's
`layers`, so it started with no crossings and no allowances. oxlint has `no-restricted-imports` but
no zone rule, so each folder gets patterns banning the import paths that reach a folder it may not,
as the e2e page-base rule does; a custom rule in `scripts/lint-plugin.ts` only where patterns can't
say it.

- Each folder imports only those below it (§2): `screens/` may not import `client/` or `store/`;
  `subjects/` may not import `client/`, `host/`, `terminal/`, `shell/` or `screens/`; `client/`
  imports none of the others, nor React, and holds only `.ts`, since JSX brings in React's runtime.
  `terminal/` imports only `terminal-stream.ts` of `client/`.
- Two dev-only folders sit beside the layers, and no layer imports them: `gallery/`, the gallery's
  page, which imports no layer, its stories coming by glob; and `dev/`, what `vite.config.ts`
  imports, which imports neither, nor React, and holds only `.ts`.
- `src/` holds only the layers' folders, `app.tsx`, `main.tsx` and their tests, which `make check`
  checks: a folder no layer names would have no rule, and any folder could reach any other through
  it. Its scripts are `.ts` or `.tsx`, the files the import rules read, beside the `.css` a folder
  styles itself with (none in `client/`); assets such as fonts and icons stay in `packages/web-ui`.
- `packages/web-ui` can't depend on an app: a package boundary, which the matrix holds.
- Size queries and `window.bazhen` only in `shell/` and `host/`: `innerWidth`, `visualViewport` and
  their kin as globals or properties, `useMediaQuery`, web-ui's `viewport.ts`, and `matchMedia` on
  the viewport's width, height, aspect ratio or orientation, or on a query the `bazhen/size-query`
  rule can't read. Other media queries (reduced motion, colour scheme) are written as literals
  wherever they are needed. `matchMedia` handed on as a value (`const mm = window.matchMedia`,
  `matchMedia.call(…)`) passes the rule, and is left to review.
- `@xterm/*` only in `terminal/`.
- `src/app.tsx` only from `src/main.tsx` and tests.

Patterns match an import's text, so review watches for new spellings.

## 10. What comes next

The full desktop app needs a daemon that serves its embedded page and proves itself, and from the app
only the host interface. A future native desktop app is named when it is designed.
