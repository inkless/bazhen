# UI standards

How to build UI in `apps/web`: what the look is made of, and the rules that keep a new screen
consistent with the rest and cheap to re-theme.
How the app is put together (its layers, state, routes, the host and the desktop app) is
`docs/app-architecture.md`.

| Rule                                                                                             | Enforced by                                                                     |
| ------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------- |
| Screens use only semantic tokens: no literal colours, no primitives                              | `make check` (`scripts/check-standards.ts`)                                     |
| The tokens are valid DTCG and the generated CSS is what `design/tokens/` makes                   | `make check` (`scripts/tokens.ts --check`)                                      |
| The bundled fonts in `design/fonts/` are the files their pinned release holds, byte for byte     | `make check` (hashes), `make fonts-verify` (upstream)                           |
| Every text/background pair the UI draws meets WCAG 2.2 AA, in every theme                        | `make test` (`packages/web-ui/src/token-sheet.test.ts`)                         |
| A new pair of foreground and background is added to that test                                    | review                                                                          |
| What is selected, current or on is drawn by the shared grey or fill, and focus by the one ring   | `make check` (`scripts/selection-marks.ts`)                                     |
| The picked grey stands out from what it lies on by the least the look was chosen with            | `make test` (`packages/web-ui/src/token-sheet.test.ts`)                         |
| Screens take interactive widgets from `packages/web-ui/src/`, never from `react-aria-components` | `make lint` (`onlyThrough` in `scripts/lint-config.ts`, `bazhen/static-import`) |
| Every component `packages/web-ui/src/` exports is the `component` of a story                     | `make check` (`scripts/check-standards.ts`)                                     |
| A width query breaks at a size class's width, in px                                              | `make check` (`scripts/check-standards.ts`)                                     |
| Every story passes axe's WCAG 2.2 AA rules, in both schemes at both widths                       | gallery (`tests/e2e/gallery.spec.ts`)                                           |
| Every `packages/web-ui` story draws as its baseline, to the pixel, in light at 1280 px           | gallery (`tests/e2e/gallery.spec.ts`)                                           |
| Interactive targets are at least `--size-hit-min`                                                | review; axe's `target-size` (24 px) in the gallery                              |
| Icons are drawn by `Icon`, from the vendored set in `design/icons/`; no other `svg` element      | `make lint` (`bazhen/icon-only`), review for the rest                           |
| A keystroke's path does no work beyond sending it; work over 50 ms yields                        | review                                                                          |
| The page stays ready for a strict CSP: no `eval`, no HTML strings, no remote script              | review                                                                          |
| Storage is reached only by `apps/web/src/host/device-storage.ts`                                 | `make lint` (`scripts/lint-config.ts`)                                          |

## Tokens

The tokens live once, in `design/tokens/`, as Design Tokens Community Group (DTCG) 2025.10 JSON,
because no one platform owns them. Every platform's code is generated from them and never edited
by hand: `make tokens` writes the web's `packages/web-ui/src/tokens.generated.css` and
`tokens.generated.json` and `tokens.generated.terminal.json`, and `make check` fails when any isn't what the source makes, when
the source isn't valid DTCG of the part Bazhen reads (`scripts/token-source.ts`), or when a
colour's `hex` isn't its components'.

- **Primitives**, `primitives.tokens.json`: raw 12-step colour scales, one per hue (`neutral`,
  `blue`, `green`, `amber`, `red`, and `purple` and `cyan` for the terminal's ANSI colours), each
  in a light and a `-dark` variant, and `well`, the dark terminal's own greys and tones. Every
  step has a role: 1–2 app backgrounds, 3–5 component backgrounds (normal, hover, selected), 6–8
  borders (subtle, normal, strong), 9–10 solid fills, 11–12 text (low and high contrast). Only
  other tokens alias them (`{color.neutral.12}`); the generated CSS inlines them, so no screen
  can name one. `tokens.generated.primitives.json` lists them for the gallery, and only a story in
  `packages/web-ui/src/` may read it.
- **Semantic tokens**, `base.tokens.json`: what a colour is for (`color.text`,
  `color.surface.hover`, `color.inverse` for the ink fill of the primary button and the toast), each
  an alias of a primitive, or the mockup's colour itself where it falls between two steps. Screens
  and components use these and nothing else. On the ink, a colour takes the other scheme's
  primitive: `color.tone.danger.on-inverse` for a failed toast's words, never on
  `color.inverse.hover`. The ring on a toast's buttons is `color.focus-ring.on-inverse`.
- **Tones**, `color.tone.<tone>.*`: what a status means. `neutral` is idle, unknown or ended;
  `accent` finished or selected; `positive` working or passed; `caution` a gate or a hold an agent
  waits on; `attention` needs you; `danger` failed, or destructive. Each has `fg` (text and icons),
  `subtle` (a tint behind them), `solid` (a fill), `solid-hover` (the fill hovered: its
  sRGB channels ×1.08, the mockup's `brightness(1.08)`) and `on-solid` (text on either fill).
  Button's `attention` variant and `danger` variant (the confirm of an
  action that ends or discards something; ConfirmDialog's `destructive`) are drawn in those tones'
  fills. `attention` and `danger` share a hue, and stay two names so one can move without the other.
  A screen draws a status only through `Lamp` (a state as a shape: every state has its own, so it
  reads in forced colours and with no motion) or `StatusChip` (a status in words), and picks the
  tone, never a colour; so will configuration, when it names a status.
- **A changed line of code**, `color.changed.added` and `color.changed.removed`: what the line lies
  on, and `words` what changed within it. The `+` or `-` and the line's number say the same in the
  tone's `fg`, so the tints can stay quiet enough for every colour of code to read on them.
- **On the picked grey**, `color.on-selected.*`: the muted text, the tones' `fg` and the roles'
  colours again, darker in light and lighter in dark, as the grey is too strong for the usual ones
  to read on. One rule in `ui.css` puts them in place inside whatever is selected or current, so a
  component names the usual token. A thing marked by a native state, such as a radio's row or a
  project's button, takes the class `picks` for it.

Spacing, radius, sizes, type and motion have one tier, also in `base.tokens.json`: the scale is
the token (`space.2` to `space.24`, named by their px on even steps, `duration.fast`). A category gets a second tier
when a theme first needs to remap it. Layout widths stay literal; they belong to one screen's
layout, not to the look. Breakpoints are `size-class.medium`, `expanded` and `large` (600, 840,
1200), written as numbers in a media query, which can't read a custom property. The standards
check holds every width feature written in `apps/web` and `packages/web-ui`, in a stylesheet or in a script's or markup's
string, to one of them in px; one it can't read as a number, such as `var()` or `${…}`, fails.
A height query has no class.

- **Type**: screens use a role, never a step of `font.size` or `font.weight`. A role
  (`typography.tag`, `kbd`, `caption`, `caption-bold`, `label-sm`, `label`, `body-sm`, `code`,
  `code-block`, `body`, `body-prose`, `body-strong`, `body-bold`, `field`, `title`, `heading`,
  `display`, `display-compact`) is a DTCG `typography` that aliases a family, a size and a weight, so a
  family changes in one place. Its line height is a whole number of px, held as the exact ratio to its size; the web's stylesheet
  writes it as a length, as Lightning CSS keeps too few decimals of the ratio, so a component that
  changes a role's size sets its line height too. On the web it is two
  properties, because the `font` shorthand has no letter spacing: set both,
  `font: var(--typography-label)` and `letter-spacing: var(--typography-label-letter-spacing)`. A
  role's letter spacing is px, the mockup's em times the role's size, and its `$description` names
  the em. Tabular figures are the component's own `font-variant-numeric`, not a token. Mono text
  sets `font-variant-ligatures: none` after its `font`, which resets it, so `->` or `--flag`
  reads as typed, as the terminal draws it and a copied command pastes.
  The standards check holds every `apps/web` stylesheet, page `<style>` block and script to it: a `font-weight` or a
  `fontWeight` fails, and so does a `font` shorthand that is neither `inherit` nor a role, since
  the shorthand resets the weight. `packages/web-ui` is outside the check: its widgets implement
  the roles and set weights of their own.
- **Elevation**: `elevation.0` to `elevation.3` are the page, the rail and panels, popovers and
  toasts, and dialogs. Each is a `surface` and, from 1 up, a `border` and a `shadow`. Something
  raised takes all of its level's tokens, not a surface from one level and a shadow from
  another. A drawer or a side sheet is level 0 with `elevation.drawer.shadow-left` or
  `shadow-right`, its shadow toward what it covers.
- **Stacking**: `z.*`, web only, in one order: `base`, `dock`, `key-bar`, `scrim` (under a drawer or
  a sheet), `drawer`, `popover`, `modal`, `toast`. A layer takes its place in that order; it doesn't
  write a number.
- **Focus**: the ring is one thin grey line, `focus.ring.width` in `color.focus-ring`, just within
  what has focus (`focus.ring.offset`). A filled button, a switch, a checkbox and whatever else has
  a strong edge of its own would hide it there, so round those it stands clear, by
  `focus.ring.offset-filled`. In a terminal it is `color.terminal.focus-ring`.
  - It shows only once Tab, an arrow, Home, End, J or K has moved focus, and goes at the next click
    or shortcut. `:focus-visible` alone won't do, as the browser counts any key: a shortcut to a
    page would ring the whole page. `followFocusRing` (`packages/web-ui/src/focus-ring.ts`) decides
    it, once for the page, and `ui.css` turns `--focus-ring-style` on by it. A stylesheet that must
    draw the ring itself, as on a row round its button, writes
    `outline: var(--focus-ring-width) var(--focus-ring-style) var(--color-focus-ring)`.
  - A text field has no ring: its caret says it. Its edge is the same with the caret in it or not,
    `border.strong` in a form and the quiet `border` on a search box, whose icon or words say what
    it is, as an edge that changed would make the field one left look like the one in use. Nor has
    a region or a scroll pane a ring, nor a list where the grey itself moves with the keys: Go to
    and the lists of projects. Nor has what the keys stand on in a card of Needs you, where something
    else says it: at an answer the grey and a `›` at the card's edge, at a button its black alone. No
    other button is black meanwhile, as the black one is what Enter presses.
  - Forced colours draw every outline, at 2px, as the browser decides.
- **Strokes**: `stroke.hairline` (1px) is every border and divider. A lamp's rings and corners are
  its own geometry, not strokes, and stay numbers.
- **Motion**: `duration.instant` to `duration.slow`, `duration.pulse` for a repeating pulse, and
  `easing.standard`, `easing.enter` (coming in) and `easing.exit` (going out). Under reduced
  motion every duration is 0, so motion drawn with them stops by itself.
- **Density**: `size.hit-min`, `size.control`, `size.control-sm`, `size.row`, `size.icon.*` and
  `typography.field` (16px, so iOS doesn't zoom a field) change with the pointer (`input: coarse` is
  `@media (pointer: coarse)`), not with a user setting.

A token's CSS name is its path with hyphens for dots, less `$root`: `color.text.muted` is
`--color-text-muted`, and `color.surface.$root` is `--color-surface`. Dimensions are px in the
source; font sizes become rem on the web, so the browser's text size scales them. Colours are
oklch, with `hex` as the sRGB fallback that other platforms read; `make tokens` writes the `hex`,
so nobody writes a colour twice.

## Themes

A theme is a mode: a file that overrides some semantic tokens, picked by a modifier in
`design/tokens/bazhen.resolver.json` (the DTCG Resolver Module). Its modifiers:

- `theme`: `light`, `dark`, `light-more-contrast`, `dark-more-contrast`, and the same four of each
  other theme, as `gruvbox-light`. The page's scheme and
  contrast are one modifier, not two, on purpose: the Resolver Module forbids a modifier's
  context from depending on another modifier (2025.10, §4.1.5.1), and more contrast overrides
  different steps in light and dark (`design/tokens/modes/more-contrast-light.tokens.json`,
  `design/tokens/modes/more-contrast-dark.tokens.json`). Splitting it would need the dark override chosen by
  the scheme, which the format can't say.
- `input`: `fine` or `coarse`, the hit sizes and field text for a finger
  (`design/tokens/modes/coarse.tokens.json`).
- `motion`: `full` or `reduced`, which sets the durations to zero.
- `terminal`: the terminal's own colour set (`design/tokens/terminal/light.tokens.json`, `design/tokens/terminal/dark.tokens.json`,
  and `gruvbox-light` and `gruvbox-dark` likewise).
  It is apart from `theme` in the source. The stylesheet writes each set under its own
  `[data-terminal="light"]` or `[data-terminal="dark"]` scope, and the terminal's element carries
  the theme its TUI runs in, so a terminal and its chrome (`color.terminal.head`, `raised`,
  `muted`, the banners' tones) follow its own theme, not the page's scheme.

In the CSS a colour that differs by scheme is one `light-dark()` line, and the system's light or
dark preference picks the side. Light or Dark chosen in Settings sets `data-theme` on `<html>`, as the
gallery's theme switch does. The choice is the daemon's, one for every device (`POST /v1/theme`, the
`theme` view); the page keeps the last one it knew as `bazhen.theme` in local storage, for its first
paint alone. Whose colours it is drawn in is a second choice beside it, kept the same way
(`POST /v1/theme/colours`, `bazhen.colours`): `data-colors` on `<html>` names a theme other than
Bazhen's, whose blocks in the stylesheet hold only what it draws otherwise. More contrast, coarse input and
reduced motion are media blocks with only the tokens they change; more contrast draws every
`border` as `border.strong`. Forced colours (Windows High
Contrast) replace backgrounds with system colours, so anything a background alone marks also gets
a border or outline (`ui.css`).

A new theme is only files of colours; it never touches a screen:

1. `design/tokens/themes/<name>/`: `light`, `dark`, and what more contrast changes in each, then
   `terminal-light` and `terminal-dark`. A theme sets every colour and nothing else, and
   `make tokens` names what is missing. Its README says whose colours they are, from where, under
   what licence, and what isn't as they have it.
2. Its six contexts in `design/tokens/bazhen.resolver.json`, and the name it is shown by under
   `themes` there, whose order is the one in Settings.
3. `make tokens`, then `make schema`: the stylesheet, what a terminal's holder is told, the
   protocol's `Colours` and the tile in Settings all come from those.

`packages/web-ui/src/token-sheet.test.ts` then holds it to the same contrast as Bazhen's own. A colour that
fails is moved until it reads, as Gruvbox's are; the test isn't. The gallery's stories stay in
Bazhen's colours, and _Themes_ there shows every other theme on one page, so a theme adds no picture.

To see every semantic colour in both schemes, the terminal's too, and the primitive step each comes
from, open the gallery's _Colour tokens_ stories (`/gallery.html` on the dev server, under
[The gallery](#the-gallery)); _Primitives_ there shows the scales themselves. Every other token is
in its _Tokens_ stories, one a category, which read the list from the generated stylesheet.

## Adding a colour

1. Pick the role it plays. If an existing semantic token plays it, use that token.
2. Otherwise add a semantic token to `base.tokens.json`, aliasing the primitive step whose role
   matches (a hover background is step 4, body text is step 12), and its dark step to
   `design/tokens/modes/dark.tokens.json`. Run `make tokens`.
3. Add each pair it is drawn with to `TEXT_ON` or `SEEN_ON` in
   `packages/web-ui/src/token-sheet.test.ts` (a terminal colour to `TERMINAL_TEXT_ON` or
   `TERMINAL_SEEN_ON`), and run `make test`.
4. A new hue is a new 12-step scale in `primitives.tokens.json`, light and dark.

The app icon holds colours of its own, since the browser and the OS draw it as an image, where no
token resolves: `apps/web/public/icon.svg`, and `apple-touch-icon.png` beside it for an iPhone's or
iPad's Home Screen. They are the `hex` of `color.neutral.12`, `color.neutral.1` and
`color.red-dark.9`, which `scripts/tokens.medium.test.ts` holds them to; a change to those steps
changes the icon, and the Mac app's, `apps/electron/bazhen.icns`, which no test reads.

## The text face

The app's text is Geist, bundled, so every machine draws the same face at the same widths. Its
files are vendored in `design/fonts/geist/` from a pinned release of vercel/geist-font, unchanged:
its variable face, as woff2, which draws every weight the type scale uses (400, 650 and 750), and
the release's `OFL.txt`. `design/fonts/geist/font.json` pins the release's asset by sha256 and
records each file's sha256; `make check` fails when a file isn't what the pin records or the
folder holds one it doesn't, and `make fonts-verify`, which CI runs when the folder changes,
compares the files with the release itself. To move to a new release, change the pin's tag and
asset hash, run `make fonts`, then `make fonts-verify` and `make tokens`.

The source names the family once, `font.family.sans: "Geist"`. `make tokens` writes the web's
`@font-face` for each file and its stack, `Geist, "Geist Fallback", system-ui, sans-serif`, and
ships the licence with the page as `apps/web/public/fonts/Geist-OFL.txt`.
The faces swap in as they arrive (`font-display: swap`). Until then text draws in "Geist
Fallback": the device's Arial, or Liberation Sans or Arimo, which share its metrics, scaled to
Geist's width on running text and given Geist's ascent and descent. The generator derives those
overrides from the 400 face, so text barely moves when Geist arrives. Geist has no CJK; that falls
through to the system's font.

## The terminal

xterm.js draws from its own theme object, not CSS, so `terminalTheme()`
(`apps/web/src/terminal/theme.ts`) builds it from a terminal set's resolved `color.terminal.*`
tokens (`tokens.generated.terminal.json`): background, text, cursor, selection and the 16 ANSI colours,
each its own value: the terminal's palette is apart from the app's, so retuning a primitive leaves
it alone. The contrast test holds the text and every ANSI colour to 4.5:1 on the terminal's
background, in every theme, with one exception: ANSI assumes a black background, so `ansi-black`
in dark is the background's own end of the scale. Programs paint cells with it rather than write
in it, so the test holds the text and `ansi-white` written on it to 4.5:1 instead. In light,
`ansi-bright-white` is text too (`\e[97m`), so it is a grey that reads rather than a white that
would vanish, and a cell painted with it carries light text poorly. Bold is drawn in its own
colour, not the bright one. The selection is a solid fill, 3:1 against the background, with its
own text colour.

The terminal, and the type scale's code and key text, draw in JetBrainsMono Nerd Font Mono, which
the design system bundles with its licence notice (`packages/web-ui/src/font/`, cut by
`make font-terminal` from a pinned release), so Nerd
Font icons draw on a device with nothing installed. Its icons are the same in every style, so they
ship once: four text faces carry no icons, and one symbols face, declared for every weight and style
so the browser never emboldens or slants an icon, carries only them. `terminalFontFamily()`
(`packages/web-ui/src/font.ts`) lists the text family, then the symbols family, then the system's
monospace stack, with a device's own `bazhen.fontFamily` ahead of them all. An icon fills one cell
because two things agree: every glyph of every bundled face is 600 units of a 1000-unit em, a
letter's advance, which the font script checks as it cuts and `web-font.medium.test.ts` holds the
committed files to; and the holder's widths give each icon one cell, which `widths.test.ts` holds.
xterm.js measures its cell only when it opens or its family changes, and the WebGL renderer keeps
each glyph it has drawn. So a terminal opens once every bundled face has loaded or failed, or after
5 seconds, and if the faces arrive after that it changes its family and back, clears its glyphs and
fits again. A face that fails opens it on the fallback stack rather than not at all.

The wheel, a trackpad and a swipe scroll the page's own scrollback on the normal screen. A program
that asked for the mouse gets them as mouse reports; a swipe sends one for each row the finger
crosses, and how far that scrolls is the program's to choose. On the alternate screen, a program
that didn't ask gets arrow keys if it is a shell's; an agent's gets nothing, as it would recall its
prompts (`apps/web/src/terminal/wheel.ts`). None of them takes the terminal over. A quick swipe
glides on after the finger lifts, except under reduced motion, until the next key or touch. Its
reports then go in bursts with a pause between, as Claude Code scrolls further for each report that
follows another within 40 ms. A terminal scrolled back holds its place, its status row says so where the window has one, and
a button counts the lines that came in and goes back to live. On the alternate screen the row says
nothing of the place, as the program may have scrolled back itself.

While a program has the mouse, a drag is the program's. Shift-drag selects text in the page instead,
or Option-drag on a Mac, where xterm.js ignores Shift; Option-click then sends no arrow keys. While
text is selected, the program isn't told of the pointer's moves, as xterm.js would clear the
selection for each.

A click on a link in a terminal opens it, with no question: one a program marked (OSC 8), or an
http(s) address printed as plain text (`apps/web/src/terminal/links.ts`). Marks don't outlast a
reload, as the holder keeps none, so an address is found again in the text
(`apps/web/src/terminal/find-links.ts`), whole where the terminal or the program broke it over rows,
and without the full stop, quote or bracket after it. In a program that asked for the mouse a plain
click is the program's; Ctrl+click opens the link, or Cmd+click on a Mac, and the program isn't sent
it, as Claude Code would open the address too, on Bazhen's computer. A tap opens a link in either,
as a finger has no Ctrl. A drag, a double click, Shift, Alt and the other buttons open nothing. The
text of a marked link can say another address than its own, so while the mouse is on one its address
stands at the screen's foot, or over its top for a link low on it, with its site always whole, as
does the click that opens any link where a program has the mouse. A finger can't be over a link
before it taps it: a tap on one whose text isn't its address says the address first, with a button
that opens it. Where an address may lead is the app's to say (`docs/app-architecture.md` §7).

On a touch screen nothing can be selected in the terminal itself: each new output would drop the
selection, and the history isn't on the page. Its text opens in a sheet instead, as it was at the
press and as the page's own text (`apps/web/src/terminal/buffer-text.ts`): rows the terminal wrapped
are one line again, and a full-screen program's is only what is on its screen. A long press anywhere
but on the cursor's line opens it (`apps/web/src/terminal/hold-to-copy.ts`), with that line in its
middle and the word under the finger selected, for the phone's own handles. The button at its foot
copies what is selected, or all of the text where nothing is, as a phone may not offer its own Copy
for what the page selected. The press sends the
program nothing, doesn't focus the terminal and doesn't take it over. Copy text, in the key bar, opens
it at its end: beside the keys while the soft keyboard is down, and the last of the keys that scroll
while it is up, so that it never takes room from them.

A long press on the cursor's line opens the phone's own menu, with Paste in it: xterm.js's
input, which a phone would otherwise find nowhere, lies over that line unseen, 44px high
(`apps/web/src/terminal/hold-to-paste.ts`). The press focuses the terminal and takes it over, as a
tap does, and sends the program nothing of the mouse. A tap on it clicks the row it was on. While the
page's scrollback is scrolled back, and on a device with only a mouse, the input stays out of reach.

A device chooses its terminals' text size in Settings (`bazhen.fontSize`), from 10 to 20px; by
default it is 14px, or 12px on a touch device. An open terminal takes a new one at once, on the same
stream, and asks for its new grid once the size has held.

A terminal leaves 8px around its text on every device, `--terminal-edge` (`terminal.css`), and the
rows over and under it, its head and its status, start there too. Its scrollbar fills the right
edge, so it takes no columns.

A terminal another view drives keeps that view's grid. One too wide is drawn in a smaller font, down
to 10px, and one still too large is panned after the cursor (`apps/web/src/terminal/sight.ts`);
the wheel or a swipe pans it by hand, which stops that until "Follow the cursor". One smaller than
the room sits in its middle, on a hatched ground, but one of exactly the size this view would ask
for sits at the top left as if it drove, so that taking it over moves nothing. The room a view asks
for is always measured in its own font, which it draws in again once it drives. A change of theme
repaints a terminal in place, on the same stream, as a new one would give up the lease.

Terminals follow the one theme too: every running shell, on every device that shows it, and every
agent and shell that starts, whoever starts it. A terminal looks the same on every device, so under
System it looks as the page in use does. A page says how it looks (`POST /v1/theme/look`) when it is
opened, shown, focused, touched or typed in, or its device turns dark or light while it is in sight,
and only where terminals look otherwise; one that only stays open says nothing, so two devices don't
take turns. A shell whose holder doesn't take the change keeps its old colours, and Settings says
how many did and offers to try again; one from before protocol 1.9, asked for other colours than
Bazhen's, is among them each time, and where all are, Settings says so in place of the offer. An
agent started through a launcher has a theme only where the user's Claude Code settings say `auto`,
as Bazhen can give it none. Any other takes the dark side of the colours chosen, whatever the
page's. A shell's prompt and programs in the terminal's own colours follow at once; one that draws
colours of its own, as nvim does, keeps them until it asks again.

An agent's TUI picks its colours once, as it starts, so its terminal is drawn in the theme it
was started for, whatever the page's, until it is started again: a TUI drawn for dark is unreadable on
a light terminal. The daemon passes the theme to its harness:

- Claude Code gets `theme` in the settings it is started with, over the user's own, but for one started
  through a launcher, whose settings those may be.
- Codex has no light or dark of its own: its colours follow the background the terminal reports,
  and it gets the bundled `one-half-light` or `one-half-dark` syntax highlighting (its
  `tui.theme`), over the user's own.

A program that asks for the terminal's text or background (OSC 10/11), or for one of the first
sixteen colours (OSC 4), is told those of the theme its terminal is in, from its first query, before
any view has attached: its holder answers, in the palette the daemon gave it. When that changes, a
program that asked to be told of light and dark (mode 2031) is told, also where only the colours
changed, so that it asks again. A holder from before protocol 1.9 ignores the palette and answers
with Bazhen's own text and background for light or dark, `Theme::colours` in
`crates/bazhen-holder-proto`, for as long as its terminal lives. An agent restarted or respawned
stays in its terminal, so with that holder; a new agent, a lost one relaunched and a new shell get
this build's. The
web reads those as the generated `TERMINAL_COLOURS` in `@bazhen/protocol/web`, which a test holds to
`terminalTheme()`. Each agent says
which themes its harness can start in. A terminal's contrast preference follows the device live.
Until a page is first used, terminals are dark.

## Icons

Icons are [Lucide](https://lucide.dev)'s (ISC), a subset of its SVGs vendored in `design/icons/`,
pinned to a release in `design/icons/lucide.json`, with its licence notices. The SVGs are the source
for every client; the web draws them through `packages/web-ui/src/Icon.tsx`, from
`icons.generated.tsx`, which `make icons` writes and `make check` finds stale.

- `<Icon name="check" />` is how a screen draws one. `name` is typed from the generated file, so a
  name the set lacks fails `make typecheck`. `make lint` (`bazhen/icon-only`) fails, in
  `apps/web/src` and `packages/web-ui/src` outside `packages/web-ui/src/Icon.tsx`: a JSX `<svg>`;
  `createElement("svg")` (also `React.createElement` and any `x.createElement`) and
  `createElementNS(ns, "svg")`; `dangerouslySetInnerHTML`; an assignment to `innerHTML` or
  `outerHTML`; and `insertAdjacentHTML`. It doesn't see an svg whose tag is a variable, an SVG file
  or `data:` URI used as an image or a CSS background, or HTML written another way: review keeps
  those out.
- An icon takes the text's colour, so it follows the theme and forced colours; it has no colour or
  `className` of its own. `size` is `sm` or `md` (`--size-icon-sm`, `--size-icon-md`).
- With no `label` it is decoration, hidden from assistive technology: the text beside it, or the
  accessible name of the button around it, says what it means. Give it a `label` only when it
  stands alone.
- To add one, follow `design/icons/README.md`: copy its SVG from the pinned release, list it,
  run `make icons`, then `make icons-verify`, which CI runs nightly, and on a change to the icons,
  to keep the files equal to upstream's.

## Interactive widgets

Behaviour comes from [React Aria Components](https://react-spectrum.adobe.com/react-aria/)
(Adobe, Apache-2.0): keyboard, touch, focus and screen-reader handling, unstyled. Screens don't
import it. Each widget is a wrapper in `packages/web-ui/src/` that fixes its props and owns its CSS
in `ui.css`, styled on React Aria's `data-*` states (`data-hovered`, `data-pressed`,
`data-focus-visible`, `data-selected`) rather than `:hover` and `:focus`, which stick after a
tap on a phone.

What is selected or current is a quiet grey, with no line round it, and what the pointer is over is
a fainter one:

- A row, a tab, a link, a segmented control's choice or a radio's row is
  `background: var(--selection-ground)`, which is `surface.selected`. The grey is the only mark, and
  quiet by choice, so it isn't held to 3:1. The test measures the ground itself instead: at least
  1.4:1 in light and 1.7:1 in dark against what it lies on, and a little less in three places that
  have their own floor there: a dialog's raised ground in dark, a segmented control's track
  (`surface.sunken`), and a row under the pointer.
- A pressed `ToggleButton`, a switch and a checkbox that are on are
  `background: var(--selection-fill)`, the `accent`.
- The top bar's link to Needs you is red while anything is open, on that page too, so there it is
  `color.tone.attention.solid-current`.
- In a terminal, whose theme may not be the page's, the grey is `color.terminal.selected` and the
  fill `color.terminal.tone.accent`.
- The button that shows and hides a panel (Fleet, Changes, Shells, Details) has `aria-pressed`,
  and takes the grey while its panel is open.
- Forced colours drop fills and shadows, so there a selection is an outline in `Highlight` within
  its edge, and with the focus on it a double one, whose outer line is the ring.

A new button or switch that is filled when on goes in `FILLED` in `scripts/selection-marks.ts`,
and one filled with a tone of its own in `TONED` there.

- `Button` for every action, with a `variant`: `primary`, `secondary`, `quiet`, `attention` (the
  vermilion fill, for what waits on the user and for these actions: Start, Create project, Merge,
  Close it), `danger` (the confirm of an action that ends or discards something), `link`,
  an optional leading `icon`, which the label names, and an optional `kbd`, the key that does the
  same from anywhere, drawn after the label, on any variant but `link`. It is `size.control` high
  with a `typography.label` label, or `size="sm"`: `size.control-sm` with `typography.label-sm`.
  `primary` is the inverse fill. A press moves it down 1px and adds no colour; disabled fades it
  to .45. `isPending` makes it busy: a spinner named "busy" takes the icon's place, or covers the
  label when there is none, so the width holds, and React Aria refuses presses and announces the
  change to a focused button.
- `IconButton` for an action that is an icon alone, square at `size.control`, or with `size="sm"` at
  `size.control-sm`. Its `aria-label` is required, as nothing on screen names it.
- `Dialog` for a task that needs the page's focus: a modal named by its heading, that traps
  focus, returns it to the trigger, and closes on Escape or a tap outside. Its body scrolls
  inside it, so its buttons stay on screen: `actions` under the body, and `headAction` beside the
  title. Opened from a `trigger`, or held with `isOpen`.
- `ConfirmDialog` for a button that asks first: a `Dialog` with the `alertdialog` role, which a
  tap outside leaves open, as it waits for an answer. Its confirm acts once per opening; the
  screen's own command should still refuse a second send while the first is in flight.
  `destructive` draws the confirm as `danger`, for an action that ends or discards something:
  closing, removing or cancelling, not one that starts it again.
  `trigger` is its button's label, or a `Button` where that one is `primary` or can be busy. Such a
  `Button` has an `isDisabled` of its own, which says whether it opens; the dialog's is then only
  for the confirm.
- `Sheet` for a panel that slides in from an edge (`start`, `end` or `bottom`) over the page, such
  as the fleet on an upright tablet: a modal dialog named by its heading, with a secondary "Close" `Button`.
  From the `bottom` it is a phone's: in a window that isn't compact, a list to go to something from is
  a `Popover` under its button.
  Under reduced motion it is at its edge as it opens, with no slide.
- `Tabs` for a list shown one panel at a time, such as an agent's shells in a tabbed dock: arrow
  keys move between tabs, and only the selected tab's panel is drawn, so a hidden terminal never
  streams. `onOpen` is a click on a tab or Enter on it, the selected one too, which goes to what it
  shows. With `onOpen` and no `onSelect` an arrow only moves focus, for tabs that go to a page.
  With `onClose` each tab has a × for a pointer, and a button after the list, drawn while it has
  focus, closes the selected one for the keyboard and a screen reader, as a tab may hold no button.
  `actions` are controls on the tabs' row.
- `SegmentedControl` for two to five views of one thing, one chosen, each with an optional count.
  As `mode="tabs"` it switches panels and is a tab list, drawing only the selected panel; as
  `mode="radio"` it picks a value or filters a list and is a radio group.
- `Switch` for one thing that is on or off and stays so, such as a setting: its label, a line of
  `help` where the label doesn't say enough, and the track at the end of the line. The whole line is
  pressed. It says what it is turned to; what a screen does with that, at once or on Save, is the
  screen's.
- `Checkbox` for picking some of a list that a button after it acts on, such as the shells kept as an
  agent closes. Not for a setting, which is a `Switch`.
- `ThemeSwitch`, the gallery's System / Light / Dark choice, a `SegmentedControl`.
- `ColoursSwitch`, a tile for each theme in Settings, drawn in that theme's own colours whatever the
  page's, its light side beside its dark one.
- `SearchField` for a field that narrows a list as it is typed in, its label required (drawn, or
  only read out where a heading beside it already says it). Escape clears it, and an Escape in it
  empty goes on to what holds it, such as a sheet that closes.
- `TextArea` for lines of text a person writes, such as an answer to an agent: its label above it,
  as wide as what holds it, dragged taller by hand. Enter starts a line. A button beside it sends.
- `ToggleButton` for a button that stays pressed until pressed again, such as the key bar's
  sticky Ctrl.
- `Kbd` for a key or chord, written as key maps write them (`mod+k`): glyphs on Apple's
  keyboards (⌘K), names elsewhere (Ctrl+Shift+K), and read as words ("Control Shift K"). Beside
  a control, as a `Button`'s `kbd` or a menu item's `chord`, it describes the control and leaves
  the label its name. `Button` and `Menu` leave out a chord an app's key map refuses; `Kbd` itself
  refuses one.
- `Tooltip` for a control's name, shown on hover and on keyboard focus. A tooltip repeats, never
  adds: touch has no hover, so what it says is already the control's name, or on screen. So a
  `Button` with a key hint isn't put in one, and one drawn in one, at any depth, is reported: its
  label is on screen, so the tooltip would only repeat it, and the hint's description replaces the
  tooltip's. A panel's button, which has no room for a hint, has its key in its tooltip, as the shortcut
  list has it too.
  Escape closes it and still reaches what it was pressed in, as an agent in a terminal takes it too.
- `Popover` for content anchored to a button that isn't a list of actions, such as the files and
  the outline of a page: focus moves in, and Escape or a press outside closes it. Its title stays as
  the rest scrolls. A screen that opens it itself gives it the button it stands `under`.
- `Menu` for a short list of actions, anchored to a button, each item with an optional icon, key
  and description.
- `Select` for choosing one of a list, in a form or a page's head, never the browser's own
  `<select>`: a button that says what is chosen, and a list with an optional note, tag and line
  between groups. One that can't be used stays in it and says why (`problem`). A list too long to
  look through gets a `filter`. **A list to choose from floats over the page, never in its flow**, and
  a dialog whose fields come and go keeps one height (`Dialog`'s `keepsHeight`), so nothing moves
  under the pointer.
- **Nothing a person is about to press moves by itself.** A field checked as it is left has a line
  kept for its mistake (`KeptProblem`), or says it in its hint's place (`Said`): the press that leaves
  the field is often the form's own button, and one that moves loses the press. Parts of a page that
  are read apart are drawn together once each is read (`useTogether`), and what is slow to answer
  has a line in its place that says what is being read.
- `Toasts` for the app's one queue of short notices, at the bottom of the page, each read out as
  it appears. A screen adds one with `toast()`, never a queue of its own. A failure's message is
  bold in the danger tone, and an optional `detail` follows it in the toast's own colour.

- `Toolbar` for a row of controls that is one tab stop, such as the key bar.

On a phone or an iPad, a key bar under the terminal types what their keyboards lack: Esc, Tab,
Ctrl, the arrows, newline and Enter, through the same key map and lease as a typed key. Its keys
take `preventFocusOnPress`, so a tap leaves focus, and the soft keyboard, on the terminal. It is
always there, so an agent's prompt can be answered without opening the keyboard, and is the
terminal's last row, so it sits on the keyboard once that is up. A phone shows the first six keys
and scrolls to the rest, with Close keyboard always in sight beside them. A held key is sent once:
the bar has no auto-repeat yet.
Stacking goes by `--z-key-bar` and `--z-modal`; a terminal's host isolates xterm.js's own layers.

What is typed for a shell that is being opened waits for it: from the press on in
`apps/web/src/shell/type-ahead.ts`, which keeps it from whatever has focus still, and from focus
until the view attaches in `apps/web/src/terminal/typed-early.ts`. A new way to open a shell calls
`typeForShell` at the press and names the shell once it has its id. It is one shell's alone, is
dropped whole after 3 seconds, and is never logged or stored. Nothing is kept for an agent's
terminal, for a shell that is restarted, or once a connection is lost.

A new widget (a menu, a combo box, a toast) is a new wrapper: import the React Aria component by
name, style it from semantic tokens, and add the pairs it draws to the contrast test. Its
translated strings ship for `en-US` only (`optimizeLocales` in `apps/web/vite.config.ts`); a
locale the UI is translated into goes in that list too. It gets a story in the gallery.

React Aria marks a component it may still change in any release `UNSTABLE_`. Its toast is one in
1.22.1, and `packages/web-ui/src/Toast.tsx` is the one module that takes it: the lint matrix refuses
an `UNSTABLE_` import anywhere else, so an upgrade has one file and its stories to check. The app
loads React Aria and React Stately only by a static import, the one form the matrix reads: an
`import()`, a type's `import("…")` or a `require` of either is refused anywhere in it. React Stately
has the same toast API without the prefix (`ToastQueue`, `useToastState`), so the matrix lets only
`packages/web-ui/src/toasts.ts` and `packages/web-ui/src/Toast.tsx` import React Stately. A screen
shows a toast with `toast()` from `packages/web-ui/src/toasts.ts`, onto the app's one queue, which
`Toasts` draws. The change that first mounts `Toasts` in the app adds the e2e pair the gallery can't
hold, since it has no terminal: with a failure toast up and the terminal focused, F6 sends ESC [17~
to the program and focus stays; and from outside the terminal, F6 reaches the toasts' region.

Not everything needs one. A list that navigates, like the fleet, stays a native list of
buttons: React Aria's `GridList` is a selection widget, with `role="grid"`. Native inputs and
`<details>` stay native too, since React Aria adds nothing to them.

## App keys

What the app does from a key is one table, `apps/web/src/shell/keys/table.ts`: each action's label,
its group and its default chords, as key maps write them (`mod+i`, `?`). The app lays `[keys.app]` in
config.toml, from the daemon's `keys` view, over the defaults (`bindingsFrom`): the person's key beats a default it meets. What shows a key there reads
`useAppBindings()`, never a literal or the table's defaults, so nothing can show a key the app
doesn't answer. A part of the
app that can do an action binds it with `useAppKey(action, handler)`, and passes `undefined` while
it has nothing to act on, which leaves the key to the page. Nothing else listens for keydown to do
an app action.

One listener, in the window's capture, before xterm.js and React Aria, matches them:

- a chord with Ctrl, Alt or Meta by where its key sits (`event.code`), so a keyboard layout,
  Option, or the Shift that Mod holds off a Mac doesn't change it;
- a typed key, such as `?`, by the character it types, and never while focus is where a key types
  text: a field or a terminal. Shift is held exactly when the chord names it, unless the character
  is one Shift doesn't case, other than the space, which Shift may have typed: `k` doesn't fire on
  Shift+K, and `?` fires on Shift+/;
- no arrow, Home, End, Page Up, Page Down, Backspace or Delete in a text field, whatever is held
  with it, as those move its caret or edit it; in a terminal the app takes those chords too;
- nothing while an input method composes, and never F6, which is the terminal's or the landmarks'.

A key it matches is kept from the rest of the page, so a terminal's program is sent nothing for it.
While a modal is open (a dialog, a sheet, a popover or a menu) every key is the modal's: it reads
that from React Aria, which makes the app's root inert behind a modal. The one key it still takes
is the one the part of the app that opened a sheet registered to close it, as `useAppKey`'s
`inModal`: the key that opened the fleet's drawer or the shortcut
list closes it again.

A list's own keys are not app keys: they answer only while focus is on one of its lines, so the list
handles them itself (`apps/web/src/screens/fleet/line-keys.ts`). The rail's agents are one tab stop,
where the arrows move between lines and go round, Home and End go to the first and last, Enter opens
the agent and F2 renames a live one in its line's place. They are for someone without a mouse, and
the shortcut list doesn't name them.

A screen's list steps through its rows by J, K and the arrows, with `stepRows`
(`apps/web/src/screens/row-keys.ts`) on the screen, so they start at an end of the list from the
scroll pane, where a screen's focus begins. The selected row is the one with focus: no index is
kept beside it, so a list that changes can't move the selection to another row.

Needs you is for a person at a keyboard, as in a terminal: every card can be answered there without a
mouse. The cursor is the browser's focus. The arrows, J and K go through all that a card offers and
on to the next, and Tab goes from card to card, and round from the last to the first. What stands above
and below the cards is reached by the arrows. Out of the list lead F6, to the next part of the page, and
Escape, to the terminal. In a box every key types; an arrow leaves it where the caret has no line to go
to, Tab where its card has nothing more that way, and Escape at once. A button there shows its key, an
answer its number, and the shortcut list names them all.

Whoever moves to the page, by its key, a click, a step back or a load, has the cursor on the first card
and sees it, at once or as the list comes; asked for where they are, it stays where they see it. The
same holds as the shell takes focus to the page, by F6 or as what had it is gone, but on the card that
lost it, if that is there: a page whose focus begins at something in its `ScrollPane` says so by
`begin`, as a pane shows no ring. Focus that comes to the list otherwise, with the window or by a click
on its ground, goes on to no card: ↓ and Tab begin at the first then.

Two have no cursor there. Where nothing can point without a press, as a mouse or a trackpad does
(`any-hover: hover`), there may be no keyboard: there it shows, and the buttons their keys, only once a
key was pressed. And who didn't move there, as the page came up in place of one that has come to nothing
(`navigateInstead`), may still be typing for that. Any page whose keys put a cursor somewhere does it
with `putOn` (`apps/web/src/shell/keys/stops.ts`), and asks `lastPress`
(`apps/web/src/shell/terminal-focus.ts`) whether the person is at the keys, not `:focus-visible`, which
doesn't count a key with ⌘ or Ctrl after a click.

- A key that answers does what the button does whose key it is, and puts focus on that button. Nothing
  answers by the first press of a number: it picks, and Enter sends.
- A held key counts once, but for a step.
- A card that focus has come to, whatever took it there, takes no key that answers for half a second,
  and "Too early, not taken" stands beside the heading: the first of two quick presses may have closed
  the card before it. Those keys are the rows of the table that `waits`, and Enter and Space on a button.
- They press only what is in sight, all of it. Else the first press goes to that button or answer, and
  the half second begins: so A and D go to the end of a long card before they answer it, and ↓ reads such
  a card on before it goes past its text.
- It begins too as Enter comes to Send from the last of several questions, but not at each question, as
  a pick can be changed until it is sent.
- As the card with focus leaves, focus goes to where the one that followed it begins
  (`apps/web/src/screens/needs-you/kept-focus.ts`): on what is left to send, else its first answer or
  button. One too tall to be seen at once has it on the card itself, to be read first.
- Enter with ⌘, or Ctrl off Apple's platforms, does what Send does, from the card, its answers and its
  box. From another button it does nothing. Beside a page it is `apps/web/src/screens/send-key.ts`.

The same card stands at the top of its agent's Details (`apps/web/src/screens/needs-you/AgentNeeds.tsx`),
drawn by the one part, `NeedRowView`. Which keys it takes and whether it says its agent is up to where it
stands (`apps/web/src/screens/needs-you/card-place.ts`), and no kind of card is named there, so a new one
shows in both places by itself.

- Beside its agent's terminal it has no line with its project, agent and task, nor a way to that
  terminal, and takes no key but Send's: Tab is the page's.
- One that comes or goes takes no focus from the terminal. As the one with focus leaves, focus goes on to
  the next card itself after a key, and else to the terminal.
- A card that has just come into sight or moved takes no click or tap for half a second there, also as
  Details open on it or a file over it closes
  (`apps/web/src/screens/needs-you/moved-rows.ts`).
- A file open in Details has all their room.

How a page gets keys like these is in [the web app's architecture](../app-architecture.md).

Outside a terminal the page has a key of its own (`apps/web/src/shell/keys/page-keys.ts`): Escape
goes back to the terminal, the page's or, while it is live, the one last shown. It acts in the
window's bubble phase, so a widget that takes Escape keeps it, and it stands down in a text field
and while a modal is open, even one that ignores the key. The search fields of Tasks and the Notebook,
where their keys put the cursor, keep Escape only while something is typed in them: it clears that, and
the next goes back. The fleet's drawer alone also goes to the terminal as its Escape closes it.

The shortcut list shows the page's own key and a screen's list's after the app keys of their group,
from a table of their own, `LIST_KEY_TABLE` in `apps/web/src/shell/keys/table.ts`: config.toml
can't move them, and where it gives one of them to an app key, the list says the app takes it first.

What a terminal's chords send is `keyMapFrom` in `apps/web/src/terminal/keymap.ts`: the platform's
built-in keys, under `[keys.terminal]` in config.toml, under the device's own `bazhen.keyMap`. A
terminal reads the map at each key, through `KeyMapContext`, so a change reaches one already open.
The shortcut list has these chords in a group of their own. The text one sends may be a secret, so
the list says only "Sends your text", and nothing logs it. The list undoes a US layout's Shift to
find what takes a chord first, but not a Mac's Option: it doesn't see that `alt+meta+∫` is ⌘⌥B.

The shortcut list, `apps/web/src/shell/keys/ShortcutList.tsx`, draws the table: a sheet opened by
its key or the rail's Keys button, filtered by an action's label or its keys as drawn. It draws the
device's own keys, a Mac's or the others'. A default something before the page may take on one
platform, such as a browser's developer tools, is a caveat in the table, which the list marks "Needs
testing", with its reason.

A default must reach the page in a browser tab, so none is a chord Chrome or Firefox keeps for its
tabs and windows (new, close or reopen a tab or window, the next tab, a private window, quit), on
a Mac or elsewhere, but for Ctrl+Shift+P, which Firefox alone keeps and a caveat says so: `apps/web/src/shell/keys/browser.ts` lists them, with where each browser keeps
them, and the table's tests hold the defaults to it. The desktop window has no tabs to lose them
to, so there an action may have such a key as well (`desktopChords`: a new agent, a new shell, close
the shell you're in), and the list says neither that a browser keeps a key nor that it may take
one. Off Apple's platforms the window also opens Go to on Alt+K, and switches projects on Alt+1 to 9,
as a browser picks its tabs (`offAppleDesktopChords`). The page knows the window by its user agent. The shortcut list names
config.toml's keys that won't always fire: an app key the browser keeps, and a terminal key an app key takes first,
always or, for an action bound only while it has something to act on, at those times. It reads a
terminal key as a US layout types it, as the terminal's own chords are written, so on another
layout a punctuation key it names may not be the one the app takes.

A browser extension's keys come before the page's too, and the list of them is the user's: 1Password
fills on ⌘\ on a Mac, which is New shell's default there, so there that key may never reach
the page. The shortcut list marks such a default with a caveat, and `[keys.app]` in
config.toml rebinds one. The list also says which of the person's keys never reach the
page, and names what of `[keys]` wasn't applied.

Matching by where a key sits means that on Dvorak or Colemak Mod+I is the key where I sits on a US
keyboard. So a key hint names the key to press by the layout's own label for it,
`navigator.keyboard.getLayoutMap()` where the browser has it, and by the US label elsewhere.

## The gallery

`/gallery.html` on the app's dev server (`make web-app-dev`) shows every component on its own,
in stories: those of `apps/web/src` and `packages/web-ui/src`.
It is not part of the app's build, which is for the daemon to serve. `make gallery-preview` builds
it alone, to a folder of its own, and serves that on 127.0.0.1, port 6228 unless
`BAZHEN_GALLERY_PORT` says another: a few minified files in place of the dev server's many
modules, which is what to open through a port forward.

A story file is `X.stories.tsx` beside the component, in the Component Story Format's shape. Its
default export is `{ title, component }`, with `satisfies StoryMeta`
(`packages/web-ui/src/story-kit.tsx`). `component` names what the file covers, and only a story of
no component, such as the colour tokens, leaves it out. Each named export is a story: a function
component that takes no props that shows one variant or state, or a few as labelled rows (`Case` in
`packages/web-ui/src/story-kit.tsx`). A story uses the wrappers in `packages/web-ui/src/` and
semantic tokens only, as a screen does. One that needs the scheme it is drawn in reads
`useScheme()`, never the page's root.

A screen's story draws the screen itself in `FakeApp` (`apps/web/src/screens/app.fixture.tsx`): a
fake host, and subjects over a client with no daemon that answers each view it opens as `serve`
says and each action as `answer` says, so the screen is given no props a story alone would use. A
state only a press reaches, such as an action in flight or refused, is drawn by pressing it:
`Pressed` in the story kit presses the buttons it names once they have drawn, and is `aria-busy`
until a turn after the last press; `until` has it wait for a selector too, such as a dialog's field
once it has focus, which comes a frame after the dialog draws. What draws only after a delay, such
as a skeleton, is wrapped in `ShownOnce`, `aria-busy` until it shows, so it is never shot blank. So
is an answer that draws in a render of its own, such as a refusal, which can come after `Pressed` is
done. Both boxes are at `opacity: 0` while busy, so only the state a story ends in is ever painted.
A frame painted half-way leaves Chrome re-rastering part of a tile over it, and an edge can then
shade one way or the other from run to run. An overlay is hidden with them only if it mounts inside:
`Overlaid` goes in the box, not around it.

The index shows one group at a time, the stories that share a title, each drawn once at the width
the sidebar leaves. The address's hash picks it: `#button` is the group, and `#button--variants` the
group scrolled to that story. The sidebar and the stories each scroll on their own, and the page
never does. In the sidebar, _Filter stories_ narrows the links to those whose title and name hold
every word typed; the theme switch pins the whole page's scheme, overlays included, and keeps it in
the address as `theme=light|dark`; and _Coarse input_ sets the tokens of `@media (pointer: coarse)`
on the page, so finger sizes can be seen under a mouse. A story file whose stories draw an overlay
already open, such as a dialog or a menu, says `overlay: true` in its default export, and the index
draws each of them only when its _Open_ is pressed: several open at once would fight over focus and
cover the sidebar. A story's toasts, which `Overlaid` in the story kit mounts in the story, stay in
its box.

The index is for looking, not the reference: each story's _Open alone_ goes to it by itself,
`/gallery.html?frame=<id>&scheme=light|dark[&input=coarse]`, with the page pinned to that
scheme. That page is what tests and screenshots read.

`tests/e2e/gallery.spec.ts` opens every story alone, once in each scheme at each width, 390×844 and
1280×800, and makes every check of it on that one page: that it draws in its scheme, its picture
where it has a baseline, axe, and that nothing threw or logged an error. Once the story has drawn, a
check that fails hides none after it; one that never draws, or whose faces don't load, fails there,
with the page's errors still reported. It opens them from the gallery's own build, made as each run
starts (`make gallery-preview`): a few files, where the dev server's many modules, fetched anew by
each test, were most of a small story's time. It is React's development build, whose warnings, such
as of a list's missing key, are errors on the console and so fail a story; a test holds that, on a
frame that is no story (`apps/web/src/gallery/Warns.tsx`). A run says how long its build took, and
refuses one older than the sources (`tests/e2e/gallery-setup.ts`). It covers every story file for the
standards check's sibling-test rule. It needs no daemon. It runs in one renderer, not in e2e: the browser stage of
`tests/real/Dockerfile`, a Chromium on the Debian of a node image pinned by digest
(`tests/real/node-image`), drawing with libraries and fonts from a dated snapshot of the Debian
archive. `tests/e2e/gallery.config.ts` refuses to run outside it. `make test-gallery` runs it there
on any Docker host, building the renderer with docker where it isn't in it, and so does CI's gallery
job, for a change to the clients, the design, the browser suite but its other specs, or a crate the
rail builds on (`cargo xtask affected`). `make gallery-baselines` redraws its baselines there and
copies back only the spec's folder of snapshots, beside the run's report; on an Arm Mac,
`ARGS='--platform linux/amd64'` draws them for the platform CI draws them on, slowly, so redraw only
the changed stories there (`testing.md`).

It compares a full-page screenshot of every `packages/web-ui` story, in light at 1280×800, with its
baseline in `tests/e2e/gallery.spec.ts-snapshots/`: no pixel may differ, by any amount of colour
(`maxDiffPixels` and `threshold` 0). The lamp's states, the switch and the checkbox have one more, in forced colours. No
`apps/web` story has a baseline, and none is drawn in dark or at 390 px, so a changed look that
shows only there fails no check: the review looks at it. Those tests are tagged `@renderer`, and
refuse to run wherever the renderer's marker is missing. A story is shot once it is ready, nothing
in it is `aria-busy` and every face the page asked for has loaded, with motion reduced and the place
and device set (`tests/e2e/gallery.config.ts`) and the clock fixed (the spec). So a story that waits
on something before it draws, as the terminal well waits on its faces, is `aria-busy` until then,
and one that reaches its state through steps in between hides them with the story kit's boxes rather
than letting them paint. Each story has a test of its own in each scheme at each width, named from
the story files as the spec loads, and a test checks that list against the gallery's.

Axe checks every story, a screen's too, in both schemes at both widths with the `wcag2a`, `wcag2aa`,
`wcag21a`, `wcag21aa`, `wcag22aa` and `best-practice` rules, none disabled. A violation of a rule a
WCAG tag names fails whatever its impact; one of a rule tagged `best-practice` alone fails only when
serious or critical, since a story is a fragment of a page and the page-level ones, such as
landmarks and regions, don't fit it. A test fails on a baseline no story makes, an `apps/web`
story's among them, or a `packages/web-ui` story with none. What axe can't decide (`incomplete`,
such as contrast over an image) doesn't fail: each test attaches it to the report for the review to
read. A changed look is redrawn with `make gallery-baselines`, which drops the baselines of a story
that's gone, and the review reads the images' diff.

Every component `packages/web-ui/src/` exports needs a story whose default export, an object
literal, names it as `component`, imported from that file. Components live in `.tsx` files, where
every value export is read as one. A `.ts` file there holds helpers and constants, so the check
holds it to what can't make an element: types from anywhere, but values only from react's hooks,
other `.ts` modules, the generated tokens and the URLs of the faces in `packages/web-ui/src/font/`,
and no re-export or `import()`. It doesn't read the `.ts` modules a file there takes values from, so
one may take them only from a module that makes no element either, which review checks. The
standards check reads each export by its declaration (`export function Button`), so it refuses
`export { … }`, `export *` and an anonymous `export default` there. Types need no story, and
neither does what a generator writes there (`icons.generated.tsx`, listed in
`scripts/check-standards.ts`), whose data a component with a story draws (`ICONS`, through
`Icon`). Nor does the kit that stories are written with, `packages/web-ui/src/story-kit.tsx`, which
is no widget; it sits beside the widgets so that their stories import nothing outside
`packages/web-ui/src/`. Any other helper only stories use belongs in `apps/web/src/gallery/`.

## The app shell

The page is an app the size of the screen, never a document that scrolls: on a phone a page
scroll and a terminal's scroll fight over the same swipe, and the terminal ends up somewhere
below the fold. So:

- `.bz-shell` (`apps/web/src/shell/shell.css`) is the part of the window the user sees, `--app-top` and
  `--app-height`, which `packages/web-ui/src/viewport.ts` sets from the visual viewport. `html` and
  `body` don't scroll or bounce.
- Only a pane whose content can outgrow it scrolls, inside itself and without chaining
  (`overflow: auto; overscroll-behavior: contain`): the rail, the centre and Details. A terminal
  gets what its fixed chrome (its head, tabs, key bar and, but in a compact window, status row) leaves, and
  `tests/e2e/app-shell.spec.ts` and
  `terminal-layout.spec.ts` hold the app to it. Anything else fills its parent through flex with `min-height: 0`; no
  height is in `vh`. A one-finger drag over nothing that scrolls that way doesn't move the page
  (`packages/web-ui/src/pan-guard.ts`): with the keyboard up iOS would pan it, sliding the app off
  what the user sees. A pinch and a drag in a text field are left alone, and so is a drag's
  first 10px where anything scrolls either way, since a swipe can lean the wrong way at first.
  React Aria's modals and popovers prevent it themselves.
- Under 600px wide, or 500px tall (the `compact` size class, `packages/web-ui/src/viewport.ts`), the
  app shows one thing at a time: Needs you, with the count of what waits on it, the fleet, the agent
  or shell opened last, or the tasks, each a tab. The tabs are first in the page and drawn at its
  foot. An agent's terminal, its Changes, its shells and its Details are tabs too.
- A phone is designed for and checked upright only. On its side it gets the layout of a window that
  size: everything can be reached, but the space isn't tuned for it.
- There, a terminal is what the space is for. Over it sits one line 48px tall: the agent and its
  shells as tabs with Details as the last, or a shell's name and its Details button. The tabs pan
  under "+" and Details, which stay at the line's end, and the picked one is always in view. Under
  it sit only its key bar and the app's tabs, which take at most 56px and the home indicator's
  height. No status row is drawn. Who else drives the terminal, Follow the
  cursor and Back to live float over its older lines, only when true: they resize nothing, and the
  first two leave the top for the foot while the cursor's line is there.
- Between a key and one of the app's tabs is at least 10px that answers to neither, so a finger
  that misses a key hits nothing.
- Every terminal shown is wholly in view. In a wider, taller window the agent's screen measures the
  height it is given, less any banner, bar or soft keyboard (`useDockFit`,
  `apps/web/src/screens/agent/dock-fit.ts`): Shells stand under the agent's terminal while there is
  the least height of both. A touch screen's key bars and taller buttons count. `dock.css` adds those
  heights up from the parts' own, and `useDockFit` reads them from it. A room that grows takes Shells
  again only with 16px to spare, so a height near the limit doesn't open and close them over and
  over. While the soft keyboard is up, a room that had the height for both shows only the terminal
  typed in, until it goes: anything else would take focus, and the keyboard with it.
- A panel beside a terminal (the fleet, an agent's shells, Details) opens and closes by one button,
  `PanelButton` (`apps/web/src/shell/PanelButton.tsx`), and its key: an icon with its word and no
  frame, muted while the panel is out of view. Its head ends in its corner, `PanelCorner`: icons
  that move it, size it and hide it, in that order, each only where the panel does that. The × hides
  as the button does, and closes no shell. The fleet has no corner. The button
  stays where it is as the panel comes and goes, says by its grey that it is open, and leaves focus
  where it was: a terminal goes on being typed in as Details open beside it. Closing Details
  gives focus only from inside them, to the terminal or, with none, to the button. An agent's shells
  are for typing in, so focus goes to the shell as they open and, by their button or their ×, back
  to the agent's terminal. Tab goes from the Details button into Details, which come before the
  terminal in the page's order, as a terminal keeps Tab for its program.
- Details, Changes and Shells share one place, at the right of the terminal: opening one there puts
  the other away. Shells have a second place, under the terminal, where they are at first, and stand
  there whatever is at the right. What is open, and where Shells are, is one choice for every agent.
  Any of the three can be at full size, which is all the room under the terminal's line, until its
  size button, another panel, a shell or another page is asked for. What it covers keeps its size, so
  the agent's program isn't resized. One that is open and has lost its room beside the terminal steps
  aside until there is room again: a panel covers a terminal only when asked to.
- Each has room at the right while the terminal keeps 60 columns of its own text (520px at 14px,
  448px at a touch screen's 12px) and it has its own least width: 320px for Details and Shells, 400px
  for Changes. Without it, one that is asked for has the whole room and no size button, and takes
  focus from the terminal it hides. So an upright iPad has Details beside the terminal and Changes in
  its place, and a shell's page on a phone has its Details in place of the terminal, under its line.
  Shells under the terminal have room by the height above, and offer a move only to a
  place with room for them.
- Beside the terminal each is as large as its edge was last dragged to, kept for each on the device:
  372px wide for Details, half of the room for Changes and 42% of it for Shells until then, and 38%
  of its height for Shells under the terminal; and again on a double click. Only the edge's line
  moves on the way, so each terminal is resized once. A finger can't hover to find the edge, so on a
  touch screen it has a grip, and takes a finger 14px to either side, or, over the key bar above
  Shells, only about the grip.
- In a compact window, what an agent changed in the code (`apps/web/src/screens/agent/changes/`) is
  a tab, after the agent's own. Focus goes into it only when it covers the terminal being typed in.
  What draws its lines is loaded once it is first shown, with only the languages that
  `apps/web/src/screens/agent/changes/languages.ts` lists.
- When the pane that opens leaves focus nowhere, as on a control the fleet's list took with it,
  focus moves to the pane.
- An agent's terminal has no head drawn over it in a compact window, as its tab shows the same lamp
  and name, and Details the rest. A screen reader still finds the page's heading in it.
- A terminal is never shorter than `6rem`: the daemon refuses a view of fewer than two rows.
- The soft keyboard shortens the app, so a terminal resizes to what is left and its input row
  stays above the keyboard. iOS doesn't shrink the layout viewport, or `dvh`, for the keyboard,
  so nothing but the visual viewport says how much is left. A change of the visual viewport, or of
  focus, is taken once both have held still for 150 ms, the last of a run of changes: a keyboard
  animating in or out is one resize for the program, not one a frame, and a pinch zoom is none. A
  change of the window itself, a phone turning, is taken at once, so the app is never taller than
  the window.
- While the keyboard is up for a focused terminal, the app shows that terminal with any alert and
  the key bar (`data-typing` on `<html>`). It is set with the app's height, never
  from focus alone: a terminal losing focus as the keyboard closes would otherwise bring the
  chrome back while the app is still short, and the program would be resized twice. The key bar's
  Close keyboard does that where Safari's own accessory bar may not show.
- The viewport meta has `viewport-fit=cover`, so the app is drawn under the notch, the corners and
  the home indicator. No words or controls sit there, and grounds still reach the screen's edge.
  How far in each edge reaches is `--edge-top`, `--edge-right`, `--edge-bottom` and `--edge-left`
  (`ui.css`), the only reading of `env(safe-area-inset-*)`, which the standards check holds the web
  to. With the soft keyboard up `--edge-bottom` is 0, as the keyboard covers the home indicator.
- The edges are inherited, so none is counted twice: a box that pads by an edge sets it to 0 for
  its children, and boxes that share a row or a column set to 0 the edges they don't touch. A
  region adds the edge to its own padding; what floats takes the larger of its gap and the edge.
- The shell's regions clear the edges, so a screen does nothing for them. A screen with a terminal
  is the exception: any `[data-terminal]` in the centre turns the centre's own padding off, so the
  terminal's colours reach the edge and its rows pad instead, always outside `.terminal-host`'s
  box, whose size is the program's. So a terminal fills its screen. A small one set among other
  content would leave that content under a notch, and needs a rule of its own first. A menu, popover or tooltip isn't kept clear yet, as the app draws none:
  the first screen to use one bounds it by the edges.

## Responsiveness

A key pressed in a terminal is the interaction users feel most, and a phone the slowest device we
serve. Interaction to Next Paint (INP) measures it: how long after a tap or key the next frame
shows.

- The path from a key to the daemon does nothing else: no state update that re-renders a screen,
  no parsing. A busy main thread delays the key behind it.
- A task over 50 ms is a long task and blocks input. Split a loop that can run that long, such as
  replaying a backlog, and `await scheduler.yield()` once 50 ms are spent, falling back to
  `setTimeout(resolve, 0)` where it is missing.
- Before fixing a slow interaction, find which part it is: input delay (the thread was busy),
  processing (our handler) or presentation (style and layout after it). A fix aimed at the wrong
  part leaves the latency where it was.

## Page security

A terminal is a remote shell, so a script injected into the page is the whole machine. Keep the
page ready for a policy that allows only its own scripts:

- No `eval`, `new Function` or string timers, and no HTML built from strings (`innerHTML`,
  `dangerouslySetInnerHTML`): terminal output and agent text are text nodes.
- No script from another origin, and no new inline script. `index.html` has one, which draws the
  last theme known: only an inline script runs before the first paint, and a policy can name its hash.
  The closed frame that draws charts has one too, which its own policy names by its hash
  (`docs/app-architecture.md`, A chart's text).
- Widening `script-src` (`'unsafe-inline'`, a host or `https:` allowlist) needs its reason in the
  commit: an allowlisted host's open redirect is a way past it.

Why: these cost nothing now, and a strict policy can be turned on later without a rewrite.

## Browsers

`light-dark()` sets the floor for Safari, 17.5, and Chrome, 123, and `AbortSignal.any()` the one for
Firefox, 124. That covers a phone on the LAN on a current OS.

With site data blocked, as Safari does with all cookies blocked, merely reading `localStorage`
throws, and a throw while rendering takes the whole page down. So the page keeps a device's
settings only through one module, the host's `storage` (`apps/web/src/host/device-storage.ts`): a read that fails finds
nothing, and a write that fails is dropped. The device's settings (`apps/web/src/shell/device-settings.ts`)
read each write back, so one that was dropped still applies until the page reloads, and Settings says it isn't kept. `index.html`'s theme script, which
runs before any module, guards its own read.

On a Linux, Windows or ChromeOS desktop a browser tab keeps Ctrl+W, Ctrl+T, Ctrl+N, Ctrl+Shift+W
and Ctrl+Tab: the page never sees them, so nothing it does can pass them to a terminal. An
installed app's window offers the page every key first, and xterm.js sends Ctrl+W, Ctrl+T, Ctrl+N,
Ctrl+Tab and Ctrl+Shift+Tab on; it sends no Ctrl+Shift letter, so Ctrl+Shift+W still closes the
window. So there the page links its manifest and app icon (`apps/web/src/terminal/install.ts`), and there
alone `apps/web/src/terminal/close-guard.ts` asks before a close, in a tab or the app's window, while
Ctrl is down in a focused terminal. A Mac doesn't lose these keys, and an Android phone or tablet is
touch-first, so they get neither. Playwright's keys skip the browser's
own shortcuts, so no e2e test presses the real Ctrl+W: check a change here by hand, in a tab and in
the installed app.

An iPhone and an iPad get the manifest too, for another reason. Bazhen added to their home screen
opens as an app of its own, and iOS shows Safari's bars there on every page outside the app's scope.
Without a manifest that is every page but the one it was added at (tried on an iPhone). In that app:

- The page has no Back, no Reload and no address, so a screen brings its own way back, and Reload Page
  is in Go to.
- A link to another site opens in a small browser over the app, which the person closes. One to an address
  of Bazhen's own opens in the app's place, even in a new tab, and a file opened at its own address has no
  way back (tried on an iPhone).
- iOS has `Notification` there, and asks the person, but shows only what a service worker notifies of.
  So the host says it can't notify on an iPhone or iPad.
- It keeps its data apart from Safari's, its pairing too.
- An icon keeps the manifest it was added with, or none: one from before must be added again.

F6 typed into a focused terminal goes to the program, untouched: the text a user bound it to, or
the bytes xterm.js sends. React Aria's landmark manager, there while a landmark such as the
toasts' region is drawn, takes F6 on the document in capture, before xterm.js sees it, so
`apps/web/src/terminal/f6.ts` takes it first, from the window's capture, while the terminal holds
focus, and sends what xterm.js would. Anywhere else, F6 moves between landmarks.
