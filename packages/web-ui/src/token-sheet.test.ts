import { describe, expect, it, test } from "vitest";
import {
  contrast,
  inSrgb,
  rootDeclarations,
  sheetTokens,
  tokenVar,
  type Oklch,
  type Scheme,
} from "./token-sheet.ts";
import { TONES } from "./tone.ts";
import { terminalColours, themeColours } from "./token-values.ts";

/** Every surface a row, and so a lamp or a chip, can sit on. */
const SURFACES = [
  "color-bg",
  "color-surface",
  "color-surface-hover",
  "color-surface-selected",
  "color-surface-selected-hover",
  "color-surface-raised",
  "color-surface-rail",
];

// Every foreground the screens draw over every background it is drawn on, in ui.css and each
// screen's and component's own sheet.
const TEXT_ON = {
  "color-text": SURFACES,
  "color-text-muted": SURFACES,
  "color-text-secondary": SURFACES,
  "color-link": ["color-bg", "color-surface", "color-surface-raised", "color-surface-rail"],
  "color-on-accent": ["color-accent", "color-accent-hover"],
  "color-on-inverse": ["color-inverse", "color-inverse-hover"],
  // A failed toast's words: on its ink, never on a hovered button's fill.
  "color-tone-danger-on-inverse": ["color-inverse"],
};
// A tone's text: a lamp's label and a chip's on any row, a chip's on its own fill, and on a solid fill.
const TONE_TEXT_ON = Object.fromEntries(
  TONES.flatMap((tone) => [
    [`color-tone-${tone}-fg`, [`color-tone-${tone}-subtle`, ...SURFACES]],
    [`color-tone-${tone}-on-solid`, [`color-tone-${tone}-solid`, `color-tone-${tone}-solid-hover`]],
  ]),
);
// A lamp's shape is the only mark of its colour, so its solid must be seen on any row.
const TONE_SEEN_ON = Object.fromEntries(
  TONES.map((tone) => [`color-tone-${tone}-solid`, SURFACES]),
);
// Non-text that must be seen (WCAG 1.4.11): the focus ring, input borders, and what marks a
// selected thing.
const SEEN_ON = {
  // A selected row's or tab's bar, on its own fill and on what the row sits on; a chosen segment's
  // fill on its track, and the current link's on the top bar.
  "color-accent": [
    "color-bg",
    "color-surface-selected",
    "color-surface-selected-hover",
    "color-surface-rail",
  ],
  "color-focus-ring": [
    "color-bg",
    "color-surface",
    "color-surface-selected",
    "color-surface-raised",
    "color-surface-rail",
  ],
  // A toast's buttons are focused on its ink.
  "color-focus-ring-on-inverse": ["color-inverse"],
  "color-border-strong": [
    "color-bg",
    "color-surface",
    "color-surface-hover",
    "color-surface-selected",
    "color-surface-selected-hover",
    "color-surface-raised",
  ],
};
const CHROME = ["color-terminal-bg", "color-terminal-head"];
// The chrome's text: its header, footer, tabs and banners. Dim text is never drawn on a raised tab.
const TERMINAL_TEXT_ON = {
  "color-terminal-text": [...CHROME, "color-terminal-raised", "color-terminal-hover"],
  "color-terminal-selection-text": ["color-terminal-selection"],
  "color-terminal-bright": [...CHROME, "color-terminal-raised"],
  "color-terminal-muted": [...CHROME, "color-terminal-raised"],
  "color-terminal-dim": CHROME,
  "color-terminal-me": CHROME,
  "color-terminal-tone-positive": CHROME,
  "color-terminal-tone-caution": CHROME,
  "color-terminal-tone-danger": CHROME,
  "color-terminal-tone-accent": CHROME,
  "color-terminal-banner-caution-text": ["color-terminal-banner-caution-bg"],
  "color-terminal-banner-caution-on-text": ["color-terminal-banner-caution-text"],
  "color-terminal-banner-danger-text": ["color-terminal-banner-danger-bg"],
  "color-terminal-banner-positive-text": ["color-terminal-banner-positive-bg"],
};
const TERMINAL_SEEN_ON = {
  "color-terminal-cursor": ["color-terminal-bg"],
  // Selected text keeps its place on screen; the selection must stand out from what is around it.
  "color-terminal-selection": ["color-terminal-bg"],
  // A selected tab's bar, and the edge of the Shells button while it is on.
  "color-terminal-tone-accent": ["color-terminal-head", "color-terminal-raised"],
  "color-terminal-banner-positive-text": [
    "color-terminal-head",
    "color-terminal-banner-positive-bg",
  ],
};

const ANSI = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"].flatMap(
  (name) => [`color-terminal-ansi-${name}`, `color-terminal-ansi-bright-${name}`],
);
/**
 * ANSI's colours assume a black background, so in dark `black` is the background's own end of the
 * scale. Programs paint cells with it (`\e[40m`) rather than write in it, so it is held to carrying
 * text, not to being text; `opposite` is what they write on it. Light has no such exception:
 * `bright-white` is text there too (`\e[97m`), so it is a grey that reads, not a white.
 */
const BACKGROUND_END = {
  light: [],
  dark: [{ ansi: "color-terminal-ansi-black", opposite: "color-terminal-ansi-white" }],
} as const;

const pairs = (table: Record<string, string[]>) =>
  Object.entries(table).flatMap(([fg, bgs]) => bgs.map((bg) => [fg, bg] as const));

const TERMINAL_SETS = ["light", "dark"] as const;

const THEMES: [Scheme, boolean][] = [
  ["light", false],
  ["dark", false],
  ["light", true],
  ["dark", true],
];

const ratioIn = (colours: ReadonlyMap<string, Oklch>) => (fg: string, bg: string) => {
  const [a, b] = [colours.get(fg), colours.get(bg)];
  if (a === undefined || b === undefined) throw new Error(`no token ${a ? bg : fg}`);
  return contrast(a, b);
};

describe.each(THEMES)("the %s theme (more contrast: %s)", (scheme, more) => {
  const ratio = ratioIn(themeColours(scheme, more));

  test.each([...pairs(TEXT_ON), ...pairs(TONE_TEXT_ON)])(
    "%s on %s is readable text (4.5:1)",
    (fg, bg) => {
      expect(ratio(fg, bg)).toBeGreaterThanOrEqual(4.5);
    },
  );

  test.each([...pairs(SEEN_ON), ...pairs(TONE_SEEN_ON)])("%s on %s is visible (3:1)", (fg, bg) => {
    expect(ratio(fg, bg)).toBeGreaterThanOrEqual(3);
  });
});

// A terminal set is drawn whatever the page's scheme and contrast, so it is checked on its own.
describe.each(TERMINAL_SETS)("the %s terminal set", (set) => {
  const ratio = ratioIn(terminalColours(set));

  test.each(pairs(TERMINAL_TEXT_ON))("%s on %s is readable text in the set (4.5:1)", (fg, bg) => {
    expect(ratio(fg, bg)).toBeGreaterThanOrEqual(4.5);
  });

  test.each(pairs(TERMINAL_SEEN_ON))("%s on %s is visible in the set (3:1)", (fg, bg) => {
    expect(ratio(fg, bg)).toBeGreaterThanOrEqual(3);
  });

  const ends: readonly { ansi: string; opposite: string }[] = BACKGROUND_END[set];
  const exempt = new Set(ends.map((end) => end.ansi));
  test.each(ANSI.filter((name) => !exempt.has(name)))(
    "%s is readable text on the terminal (4.5:1)",
    (name) => {
      expect(ratio(name, "color-terminal-bg")).toBeGreaterThanOrEqual(4.5);
    },
  );

  test.each(ends)("$ansi, the background's own end, carries text (4.5:1)", ({ ansi, opposite }) => {
    expect(ratio("color-terminal-text", ansi)).toBeGreaterThanOrEqual(4.5);
    expect(ratio(opposite, ansi)).toBeGreaterThanOrEqual(4.5);
  });
});

describe("the terminal's ANSI colours", () => {
  test.each(TERMINAL_SETS)("are all in the %s set, so none falls back to xterm.js's own", (set) => {
    const colours: ReadonlyMap<string, unknown> = terminalColours(set);
    expect(ANSI.filter((name) => !colours.has(name))).toEqual([]);
    expect(ANSI).toHaveLength(16);
  });
});

describe("contrast", () => {
  test("is 21:1 for black on white and 1:1 for a colour on itself", () => {
    const [black, white] = [
      { l: 0, c: 0, h: 0 },
      { l: 1, c: 0, h: 0 },
    ];
    expect(contrast(black, white)).toBeCloseTo(21, 1);
    expect(contrast(white, black)).toBeCloseTo(21, 1);
    expect(contrast(white, white)).toBe(1);
  });

  test("refuses a translucent colour, whose contrast depends on what is under it", () => {
    const scrim = themeColours("light", false).get("color-backdrop");
    expect(scrim?.alpha).toBe(0.32);
    expect(() => contrast({ l: 1, c: 0, h: 0 }, { l: 0, c: 0, h: 0, alpha: 0.32 })).toThrow(
      /opaque/,
    );
  });

  test("matches WCAG for a mid grey: #777 on white is 4.48:1", () => {
    // #777777 is oklch(0.5693 0 0).
    expect(contrast({ l: 0.5693, c: 0, h: 0 }, { l: 1, c: 0, h: 0 })).toBeCloseTo(4.48, 1);
  });
});

describe("sRGB", () => {
  test("can tell a colour outside it", () => {
    expect(inSrgb({ l: 0.7, c: 0.3, h: 258 })).toBe(false);
    expect(inSrgb({ l: 0.55, c: 0.2, h: 258 })).toBe(true);
  });
});

/** Whether `tokenVar` takes a name, decided by the type checker, which `make typecheck` runs. */
type Takes<Name extends string> = Name extends Parameters<typeof tokenVar>[0] ? true : false;

describe("tokenVar", () => {
  test("draws a semantic colour by its name, and takes no other name", () => {
    expect(tokenVar("color-text")).toBe("var(--color-text)");
    // Each false is a type error if tokenVar takes any string: a typo, or a primitive's name.
    const takes: {
      typo: Takes<"color-txet">;
      primitive: Takes<"color-blue-9">;
      semantic: Takes<"color-text">;
    } = { typo: false, primitive: false, semantic: true };
    expect(takes).toEqual({ typo: false, primitive: false, semantic: true });
  });
});

const SHEET = `
  :root { --space-2: 2px; --size-row: 36px; --space-4: 4px; --spacer: 1px; --space-Big: 9px; }
  @media (pointer: coarse) {
    :root { --space-8: 8px; --space-2: 3px; }
  }
  :root[data-theme="dark"] { --space-6: 6px; }
  :root { --space-4: 5px; .nested { --space-10: 10px; } }`;

describe("the stylesheet's root tokens", () => {
  it("are the declarations at the root itself, in order, in no media query, theme or rule", () => {
    expect(rootDeclarations(SHEET).map((d) => `${d.property}: ${d.value}`)).toEqual([
      "--space-2: 2px",
      "--size-row: 36px",
      "--space-4: 4px",
      "--spacer: 1px",
      "--space-Big: 9px",
      "--space-4: 5px",
    ]);
  });

  it("name a category's tokens once each, in order, and only names a token's shape", () => {
    expect(sheetTokens(SHEET, "space")).toEqual(["space-2", "space-4"]);
    expect(sheetTokens(SHEET, "size")).toEqual(["size-row"]);
  });
});
