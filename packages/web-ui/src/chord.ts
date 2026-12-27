import { canonical, chordKeys } from "./keys.ts";

/** How a chord is drawn, and what a screen reader says for it. */
export interface ChordLabel {
  readonly shown: string;
  readonly spoken: string;
}

type Name = { readonly apple: ChordLabel; readonly other: ChordLabel };

const face = (shown: string, spoken: string = shown): ChordLabel => ({ shown, spoken });
const both = (shown: string, spoken?: string): Name => ({
  apple: face(shown, spoken),
  other: face(shown, spoken),
});

const MODIFIERS = {
  ctrl: { apple: face("⌃", "Control"), other: face("Ctrl", "Control") },
  alt: { apple: face("⌥", "Option"), other: face("Alt") },
  shift: { apple: face("⇧", "Shift"), other: face("Shift") },
  meta: { apple: face("⌘", "Command"), other: face("Meta") },
} as const satisfies Record<string, Name>;

type Modifier = keyof typeof MODIFIERS;

/** Apple's order, which Windows and Linux menus also follow for these four. */
const ORDER: readonly Modifier[] = ["ctrl", "alt", "shift", "meta"];

/**
 * Keys with no character of their own, by `KeyboardEvent.key` in lower case, as key maps write them:
 * the key map's named keys but the function keys, and `space`. And the backtick, which screen
 * readers skip.
 */
const NAMED_KEYS: Readonly<Record<string, Name>> = {
  enter: { apple: face("↵", "Return"), other: face("Enter") },
  escape: { apple: face("⎋", "Escape"), other: face("Esc", "Escape") },
  tab: { apple: face("⇥", "Tab"), other: face("Tab") },
  backspace: { apple: face("⌫", "Delete"), other: face("Backspace") },
  delete: { apple: face("⌦", "Forward delete"), other: face("Del", "Delete") },
  insert: both("Ins", "Insert"),
  contextmenu: both("Menu", "Menu key"),
  space: both("Space"),
  "`": both("`", "Backtick"),
  arrowup: both("↑", "Up arrow"),
  arrowdown: both("↓", "Down arrow"),
  arrowleft: both("←", "Left arrow"),
  arrowright: both("→", "Right arrow"),
  home: both("Home"),
  end: both("End"),
  pageup: both("PgUp", "Page up"),
  pagedown: both("PgDn", "Page down"),
};

/** A key `canonical` took: one of the named keys, a function key or one character. */
function keyName(key: string): Name {
  return (Object.hasOwn(NAMED_KEYS, key) ? NAMED_KEYS[key] : undefined) ?? both(key.toUpperCase());
}

/**
 * `chord` drawn for the platform: `mod` is Command on Apple's and Control and Shift elsewhere, since
 * there the terminal keeps Control and a letter for itself. Apple's glyphs run together (`⌃⇧↵`), the
 * others' names are joined by `+` (`Ctrl+Shift+K`). A chord is written as an app's key map writes
 * them, `mod+alt+k`, and one that grammar refuses is refused here too rather than drawn as written.
 */
export function chordLabel(chord: string, apple: boolean): ChordLabel {
  const taken = canonical(chord, "app");
  if (taken === null) throw new Error(`"${chord}" isn't a chord an app key takes`);
  const parts = chordKeys(taken, apple).split("+");
  // The daemon serves Space as the browser names it, " ".
  const written = parts.pop() ?? "";
  const key = written === " " ? "space" : written;
  const faces = [
    ...ORDER.filter((m) => parts.includes(m)).map((m) => MODIFIERS[m]),
    keyName(key),
  ].map((name) => (apple ? name.apple : name.other));
  return {
    shown: faces.map((f) => f.shown).join(apple ? "" : "+"),
    spoken: faces.map((f) => f.spoken).join(" "),
  };
}
