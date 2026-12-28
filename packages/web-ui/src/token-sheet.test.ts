import { Colours } from "@bazhen/protocol/web";
import { describe, expect, it, test } from "vitest";
import {
  contrast,
  inSrgb,
  linearSrgb,
  rootDeclarations,
  sheetTokens,
  tokenVar,
  type Oklch,
  type Scheme,
} from "./token-sheet.ts";
import { TONES } from "./tone.ts";
import { terminalColours } from "./terminal-values.ts";
import { themeColours } from "./token-values.ts";

/** What a picked row, tab or link is grounded in, still and under the pointer. */
const PICKED = ["color-surface-selected", "color-surface-selected-hover"];
/** Every other surface a row, and so a lamp or a chip, can sit on. */
const UNPICKED = [
  "color-bg",
  "color-surface",
  "color-surface-hover",
  "color-surface-raised",
  "color-surface-rail",
];
const SURFACES = [...UNPICKED, ...PICKED];

// Every foreground the screens draw over every background it is drawn on, in ui.css and each
// screen's and component's own sheet.
const TEXT_ON = {
  // On its own fill, the words that a search found.
  "color-text": [...SURFACES, "color-tone-caution-subtle"],
  "color-text-muted": UNPICKED,
  "color-on-selected-muted": PICKED,
  "color-text-secondary": [...SURFACES, "color-surface-sunken"],
  "color-link": ["color-bg", "color-surface", "color-surface-raised", "color-surface-rail"],
  "color-on-accent": ["color-accent", "color-accent-hover"],
  "color-on-inverse": ["color-inverse", "color-inverse-hover"],
  // A failed toast's words: on its ink, never on a hovered button's fill.
  "color-tone-danger-on-inverse": ["color-inverse"],
  "color-tone-attention-on-solid": ["color-tone-attention-solid-current"],
};
/** What a changed line of code lies on, and the words changed within it. */
const CHANGED = ["added", "removed"].flatMap((way) => [
  `color-changed-${way}`,
  `color-changed-${way}-words`,
]);
// Every colour code is drawn in, in `ChangesCode.tsx`.
const CODE_ON = Object.fromEntries(
  ["text", "text-secondary", "link", "accent", "tone-positive-fg", "role-purple", "role-cyan"].map(
    (name) => [`color-${name}`, CHANGED],
  ),
);
// A tone's text: a lamp's label and a chip's on any row, a chip's on its own fill, and on a solid fill.
const TONE_TEXT_ON = Object.fromEntries(
  TONES.flatMap((tone) => [
    [`color-tone-${tone}-fg`, [`color-tone-${tone}-subtle`, ...UNPICKED]],
    [`color-on-selected-tone-${tone}`, [`color-tone-${tone}-subtle`, ...PICKED]],
    [`color-tone-${tone}-on-solid`, [`color-tone-${tone}-solid`, `color-tone-${tone}-solid-hover`]],
  ]),
);
// A lamp's shape is the only mark of its colour, so its solid must be seen on any row.
const TONE_SEEN_ON = Object.fromEntries(
  TONES.map((tone) => [`color-tone-${tone}-solid`, SURFACES]),
);
// A role's icon sits on a line of the rail, whichever way the line is lit.
const ROLES = ["purple", "pink", "cyan"];
const ROLE_SEEN_ON = Object.fromEntries(
  ROLES.flatMap((role) => [
    [`color-role-${role}`, ["color-surface-rail", "color-surface-hover"]],
    [`color-on-selected-role-${role}`, PICKED],
  ]),
);
/** The tones a lamp or a word on such a line is drawn in, beside the icon. */
const LINE_TONES = ["neutral", "accent", "positive", "caution", "attention"];
/** Each role's colour and those it is drawn beside, on a line that isn't picked and on one that is. */
const ROLE_BESIDE = ROLES.flatMap((role, i) => [
  ...[
    ...ROLES.slice(i + 1).map((other) => `color-role-${other}`),
    ...LINE_TONES.map((tone) => `color-tone-${tone}-fg`),
  ].map((other) => [`color-role-${role}`, other] as const),
  ...[
    ...ROLES.slice(i + 1).map((other) => `color-on-selected-role-${other}`),
    ...LINE_TONES.map((tone) => `color-on-selected-tone-${tone}`),
  ].map((other) => [`color-on-selected-role-${role}`, other] as const),
]);
// Non-text that must be seen (WCAG 1.4.11): the focus ring, input borders, and the fill of a
// switch, a checkbox or a held button that is on.
const SEEN_ON = {
  "color-accent": SURFACES,
  "color-focus-ring": UNPICKED,
  // A toast's buttons are focused on its ink.
  "color-focus-ring-on-inverse": ["color-inverse"],
  "color-border-strong": [
    "color-bg",
    "color-surface",
    "color-surface-hover",
    "color-surface-raised",
  ],
};
/**
 * How far the picked grey stands from what it lies on, at the least. It is the only mark of what is
 * picked, and quiet by choice, so it is held to the look that was chosen and not to 3:1.
 */
const PICKED_FROM = {
  light: {
    "color-bg": 1.4,
    "color-surface": 1.4,
    "color-surface-rail": 1.4,
    "color-surface-raised": 1.4,
    "color-surface-sunken": 1.3,
    "color-surface-hover": 1.25,
  },
  dark: {
    "color-bg": 1.7,
    "color-surface": 1.7,
    "color-surface-rail": 1.7,
    "color-surface-raised": 1.6,
    "color-surface-sunken": 1.5,
    "color-surface-hover": 1.4,
  },
} as const;
const CHROME = ["color-terminal-bg", "color-terminal-head"];
// The chrome's text: its header, footer, tabs and banners. Dim text is never drawn on a tab.
const TERMINAL_TEXT_ON = {
  "color-terminal-text": [...CHROME, "color-terminal-raised", "color-terminal-hover"],
  "color-terminal-selection-text": ["color-terminal-selection"],
  // The words on the Shells button and a sticky key while they are on.
  "color-terminal-bg": ["color-terminal-tone-accent"],
  "color-terminal-bright": [...CHROME, "color-terminal-raised", "color-terminal-selected"],
  "color-terminal-muted": [...CHROME, "color-terminal-raised", "color-terminal-hover"],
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
  // The fill of a sticky key while it is on.
  "color-terminal-tone-accent": ["color-terminal-head", "color-terminal-raised"],
  "color-terminal-focus-ring": [...CHROME, "color-terminal-raised"],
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

const SCHEMES = ["light", "dark"] as const satisfies readonly Scheme[];
const COLOURS = Colours.options;

/** Every page there is: each theme's colours, in each scheme and contrast. */
const THEMES = COLOURS.flatMap((colours) =>
  [false, true].flatMap((more) => SCHEMES.map((scheme) => ({ colours, scheme, more }))),
);
/** Every terminal set there is. */
const TERMINALS = COLOURS.flatMap((colours) => SCHEMES.map((set) => ({ colours, set })));

const measureIn =
  (colours: ReadonlyMap<string, Oklch>, measure: (a: Oklch, b: Oklch) => number) =>
  (one: string, other: string) => {
    const [a, b] = [colours.get(one), colours.get(other)];
    if (a === undefined || b === undefined) throw new Error(`no token ${a ? other : one}`);
    return measure(a, b);
  };

const ratioIn = (colours: ReadonlyMap<string, Oklch>) => measureIn(colours, contrast);

describe.each(THEMES)("$colours, $scheme (more contrast: $more)", ({ colours, scheme, more }) => {
  const ratio = ratioIn(themeColours(scheme, more, colours));

  test.each([...pairs(TEXT_ON), ...pairs(TONE_TEXT_ON), ...pairs(CODE_ON)])(
    "%s on %s is readable text (4.5:1)",
    (fg, bg) => {
      expect(ratio(fg, bg)).toBeGreaterThanOrEqual(4.5);
    },
  );

  test.each([...pairs(SEEN_ON), ...pairs(TONE_SEEN_ON)])("%s on %s is visible (3:1)", (fg, bg) => {
    expect(ratio(fg, bg)).toBeGreaterThanOrEqual(3);
  });

  test.each(Object.entries(PICKED_FROM[scheme]))(
    "the picked grey stands out from %s (%s:1)",
    (ground, least) => {
      expect(ratio("color-surface-selected", ground)).toBeGreaterThanOrEqual(least);
    },
  );

  test("the focus ring shows on the picked grey (2:1)", () => {
    expect(ratio("color-focus-ring", "color-surface-selected")).toBeGreaterThanOrEqual(2);
  });
});

type Triple = readonly [number, number, number];

/** Linear sRGB as each kind of sight has it: Machado et al. 2009, at full strength. */
const SIGHTS: Readonly<Record<string, readonly [Triple, Triple, Triple]>> = {
  usual: [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ],
  protan: [
    [0.152286, 1.052583, -0.204868],
    [0.114503, 0.786281, 0.099216],
    [-0.003882, -0.048116, 1.051998],
  ],
  deutan: [
    [0.367322, 0.860646, -0.227968],
    [0.280085, 0.672501, 0.047413],
    [-0.01182, 0.04294, 0.968881],
  ],
  tritan: [
    [1.255528, -0.076749, -0.178779],
    [-0.078411, 0.930809, 0.147602],
    [0.004733, 0.691367, 0.3039],
  ],
};

const times = (rows: readonly [Triple, Triple, Triple], [x, y, z]: Triple): Triple => {
  const [a, b, c] = rows;
  const dot = (row: Triple) => row[0] * x + row[1] * y + row[2] * z;
  return [dot(a), dot(b), dot(c)];
};

/** Linear sRGB as OKLab, in Björn Ottosson's matrices. */
const oklab = (rgb: Triple): Triple => {
  const [l, m, s] = times(
    [
      [0.4122214708, 0.5363325363, 0.0514459929],
      [0.2119034982, 0.6806995451, 0.1073969566],
      [0.0883024619, 0.2817188376, 0.6299787005],
    ],
    rgb,
  );
  return times(
    [
      [0.2104542553, 0.793617785, -0.0040720468],
      [1.9779984951, -2.428592205, 0.4505937099],
      [0.0259040371, 0.7827717662, -0.808675766],
    ],
    [Math.cbrt(Math.max(0, l)), Math.cbrt(Math.max(0, m)), Math.cbrt(Math.max(0, s))],
  );
};

/** How far apart two colours are to the sight that tells them apart the least: OKLab times 100. */
const apart = (a: Oklch, b: Oklch) =>
  Math.min(
    ...Object.values(SIGHTS).map((sight) => {
      const [l, m, s] = oklab(times(sight, linearSrgb(a)));
      const [x, y, z] = oklab(times(sight, linearSrgb(b)));
      return 100 * Math.hypot(l - x, m - y, s - z);
    }),
  );

describe.each(THEMES)(
  "a role's colours in $colours, $scheme (more contrast: $more)",
  ({ colours, scheme, more }) => {
    const ratio = ratioIn(themeColours(scheme, more, colours));
    const least = more ? 7 : 4.5;

    test.each(pairs(ROLE_SEEN_ON))("%s on %s stands out as much as text must", (fg, bg) => {
      expect(ratio(fg, bg)).toBeGreaterThanOrEqual(least);
    });
  },
);

// Not with more contrast, where every colour is near black or white and the shapes are what differ.
describe.each(TERMINALS)("a role's colours in $colours, $set", ({ colours, set }) => {
  const distance = measureIn(themeColours(set, false, colours), apart);

  test.each(ROLE_BESIDE)("%s is told from %s under every kind of sight", (role, other) => {
    expect(distance(role, other)).toBeGreaterThanOrEqual(5);
  });
});

// A terminal set is drawn whatever the page's scheme and contrast, so it is checked on its own.
describe.each(TERMINALS)("the terminal in $colours, $set", ({ colours, set }) => {
  const ratio = ratioIn(terminalColours(set, colours));

  test.each(pairs(TERMINAL_TEXT_ON))("%s on %s is readable text in the set (4.5:1)", (fg, bg) => {
    expect(ratio(fg, bg)).toBeGreaterThanOrEqual(4.5);
  });

  test.each(pairs(TERMINAL_SEEN_ON))("%s on %s is visible in the set (3:1)", (fg, bg) => {
    expect(ratio(fg, bg)).toBeGreaterThanOrEqual(3);
  });

  test("a picked tab stands out from its bar as the page's picked grey does", () => {
    expect(ratio("color-terminal-selected", "color-terminal-head")).toBeGreaterThanOrEqual(
      PICKED_FROM[set]["color-surface-rail"],
    );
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
  test.each(TERMINALS)(
    "are all in $colours, $set, so none falls back to xterm.js's own",
    ({ colours, set }) => {
      const drawn: ReadonlyMap<string, unknown> = terminalColours(set, colours);
      expect(ANSI.filter((name) => !drawn.has(name))).toEqual([]);
      expect(ANSI).toHaveLength(16);
    },
  );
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
