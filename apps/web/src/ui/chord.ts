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
 * the key map's named keys but the function keys, and `space`.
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
  arrowup: both("↑", "Up arrow"),
  arrowdown: both("↓", "Down arrow"),
  arrowleft: both("←", "Left arrow"),
  arrowright: both("→", "Right arrow"),
  home: both("Home"),
  end: both("End"),
  pageup: both("PgUp", "Page up"),
  pagedown: both("PgDn", "Page down"),
};

const isModifier = (part: string): part is Modifier => Object.hasOwn(MODIFIERS, part);

function keyName(key: string): Name {
  const named = Object.hasOwn(NAMED_KEYS, key) ? NAMED_KEYS[key] : undefined;
  if (named !== undefined) return named;
  if (/^(f([1-9]|1\d|2[0-4])|.)$/u.test(key)) return both(key.toUpperCase());
  throw new Error(`no key "${key}"`);
}

/**
 * `chord` drawn for the platform: `mod` is Command on Apple's and Control and Shift elsewhere, since
 * there the terminal keeps Control and a letter for itself. Apple's glyphs run together (`⌃⇧↵`), the
 * others' names are joined by `+` (`Ctrl+Shift+K`). A chord is written as key maps write them,
 * `mod+shift+k`, and a name it doesn't know is refused rather than drawn as written.
 */
export function chordLabel(chord: string, apple: boolean): ChordLabel {
  const parts = chord.toLowerCase().split("+");
  const written = parts.pop() ?? "";
  // The daemon serves Space as the browser names it, " ".
  const key = written === " " ? "space" : written;
  const held = new Set<Modifier>();
  for (const part of parts) {
    if (part === "mod") {
      for (const m of apple ? (["meta"] as const) : (["ctrl", "shift"] as const)) held.add(m);
    } else if (isModifier(part)) {
      held.add(part);
    } else {
      throw new Error(`no modifier "${part}" in "${chord}"`);
    }
  }
  const faces = [...ORDER.filter((m) => held.has(m)).map((m) => MODIFIERS[m]), keyName(key)].map(
    (name) => (apple ? name.apple : name.other),
  );
  return {
    shown: faces.map((f) => f.shown).join(apple ? "" : "+"),
    spoken: faces.map((f) => f.spoken).join(" "),
  };
}
