import { describe, expect, it } from "vitest";
import { type AppKeyEvent, matchAppKey } from "./match.ts";
import { DEFAULT_BINDINGS, defaultBindings } from "./table.ts";

type Held = { ctrl?: boolean; alt?: boolean; shift?: boolean; meta?: boolean };

/** A keydown as the browser reports it: the character typed, and where the key sits. */
const press = (key: string, code: string, held: Held = {}): AppKeyEvent => ({
  type: "keydown",
  key,
  code,
  ctrlKey: held.ctrl === true,
  altKey: held.alt === true,
  shiftKey: held.shift === true,
  metaKey: held.meta === true,
  isComposing: false,
  keyCode: 0,
});

const MAC = true;
const LINUX = false;
const LINUX_MOD = { ctrl: true, shift: true };
const MAC_MOD = { meta: true };
/** The shell's keys, and some a later screen will bind, for the keys they sit on. */
const BOUND = [
  ...DEFAULT_BINDINGS,
  { action: "agent.last", chords: ["mod+;"] },
  { action: "shell.previous", chords: ["mod+["] },
  { action: "agent.next", chords: ["mod+arrowdown"] },
];
const alone = (chord: string) => [{ action: chord, chords: [chord] }];

describe("matchAppKey", () => {
  it("matches a chord with Mod by where its key sits, on a Mac and elsewhere", () => {
    const presses: [AppKeyEvent, boolean][] = [
      // Mod holds Shift off a Mac, so the slash key types "?" there.
      [press("?", "Slash", LINUX_MOD), LINUX],
      [press("/", "Slash", MAC_MOD), MAC],
      [press("I", "KeyI", LINUX_MOD), LINUX],
      [press(":", "Semicolon", LINUX_MOD), LINUX],
      [press("{", "BracketLeft", LINUX_MOD), LINUX],
      [press("ArrowDown", "ArrowDown", MAC_MOD), MAC],
      [press("ArrowDown", "ArrowDown", LINUX_MOD), LINUX],
      // Option makes a letter another character on a Mac: ⌘⌥B types "∫", and isn't ⌘B.
      [press("∫", "KeyB", { ...MAC_MOD, alt: true }), MAC],
      [press("B", "KeyB", { ...LINUX_MOD, alt: true }), LINUX],
      [press("b", "KeyB", MAC_MOD), MAC],
      // Another layout's letter in the I key's place is still Mod+I, and its I elsewhere isn't.
      [press("c", "KeyI", MAC_MOD), MAC],
      [press("i", "KeyC", MAC_MOD), MAC],
    ];
    expect(presses.map(([event, apple]) => matchAppKey(event, BOUND, apple, false))).toEqual([
      "shortcuts",
      "shortcuts",
      "needs-you",
      "agent.last",
      "shell.previous",
      "agent.next",
      "agent.next",
      "details.toggle",
      "details.toggle",
      "fleet.toggle",
      "needs-you",
      null,
    ]);
  });

  it("matches only the chord's own modifiers, so Mod with Shift on a Mac isn't Mod", () => {
    const presses: [AppKeyEvent, boolean][] = [
      [press("/", "Slash", { ...MAC_MOD, shift: true }), MAC],
      [press("/", "Slash", { ctrl: true }), LINUX],
      [press("?", "Slash", { ...LINUX_MOD, alt: true }), LINUX],
      [press("/", "Slash", { ctrl: true }), MAC],
      [press("?", "Slash", LINUX_MOD), MAC],
      [press("/", "Slash", MAC_MOD), LINUX],
    ];
    expect(
      presses.map(([event, apple]) => matchAppKey(event, DEFAULT_BINDINGS, apple, false)),
    ).toEqual([null, null, null, null, null, null]);
  });

  it("takes the shells' keys with Mod alone, leaving a program its own Ctrl keys", () => {
    const keys: [string, string][] = [
      ["[", "BracketLeft"],
      ["]", "BracketRight"],
      ["\\", "Backslash"],
      ["j", "KeyJ"],
    ];
    const taken = (held: Held, apple: boolean) =>
      keys.map(([key, code]) => matchAppKey(press(key, code, held), DEFAULT_BINDINGS, apple, true));
    const actions = ["shell.previous", "shell.next", "shell.new", "dock.toggle"];
    expect([taken(LINUX_MOD, LINUX), taken(MAC_MOD, MAC)]).toEqual([actions, actions]);
    expect([taken({ ctrl: true }, LINUX), taken({ ctrl: true }, MAC)]).toEqual([
      [null, null, null, null],
      [null, null, null, null],
    ]);
  });

  it("takes T with Mod and Alt for a standalone shell, leaving a terminal Ctrl+T, Alt+T and Ctrl+R", () => {
    const taken = (apple: boolean, key: "T" | "R", held: Held) =>
      matchAppKey(press(key, `Key${key}`, held), defaultBindings(apple, true), apple, true);
    const left: ["T" | "R", Held][] = [
      ["T", { ctrl: true }],
      ["T", { alt: true }],
      ["T", { ctrl: true, alt: true }],
      ["R", { ctrl: true }],
    ];
    expect([
      taken(LINUX, "T", { ...LINUX_MOD, alt: true }),
      taken(MAC, "T", { ...MAC_MOD, alt: true }),
      ...[LINUX, MAC].map((apple) => left.map(([key, held]) => taken(apple, key, held))),
    ]).toEqual([
      "shell.standalone",
      "shell.standalone",
      [null, null, null, null],
      [null, null, null, null],
    ]);
  });

  it("takes the shells' Ctrl and backtick by where the key sits, on a Mac and elsewhere", () => {
    const presses: [AppKeyEvent, boolean][] = [
      [press("`", "Backquote", { ctrl: true }), LINUX],
      [press("`", "Backquote", { ctrl: true }), MAC],
      // A German layout has its circumflex there, as a dead key.
      [press("Dead", "Backquote", { ctrl: true }), LINUX],
      // A Mac's ⌘` goes to its next window, and Ctrl+Shift+` is a program's.
      [press("`", "Backquote", MAC_MOD), MAC],
      [press("~", "Backquote", LINUX_MOD), LINUX],
      [press("`", "Backquote"), LINUX],
    ];
    expect(
      presses.map(([event, apple]) => matchAppKey(event, DEFAULT_BINDINGS, apple, true)),
    ).toEqual(["dock.toggle", "dock.toggle", "dock.toggle", null, null, null]);
  });

  it("never matches a chord an app's key map refuses, such as Mod with Shift", () => {
    const refused = [{ action: "needs-you", chords: ["mod+shift+i"] }];
    expect(matchAppKey(press("I", "KeyI", LINUX_MOD), refused, LINUX, false)).toBeNull();
    expect(
      matchAppKey(press("I", "KeyI", { ...MAC_MOD, shift: true }), refused, MAC, false),
    ).toBeNull();
  });

  it("matches a typed key by the character it types, but not where a key types text", () => {
    const question = press("?", "Slash", { shift: true });
    expect(matchAppKey(question, DEFAULT_BINDINGS, LINUX, false)).toBe("shortcuts");
    expect(matchAppKey(question, DEFAULT_BINDINGS, MAC, false)).toBe("shortcuts");
    expect(matchAppKey(question, DEFAULT_BINDINGS, LINUX, true)).toBeNull();
    expect(
      matchAppKey(press("?", "Slash", { shift: true, ctrl: true }), DEFAULT_BINDINGS, MAC, false),
    ).toBeNull();
  });

  it("matches a typed key with Shift only when the chord names it or its character needs it", () => {
    const bound = [
      { action: "shift+k", chords: ["shift+k"] },
      { action: "k", chords: ["k"] },
      { action: "space", chords: ["space"] },
      { action: "escape", chords: ["escape"] },
      { action: "shortcuts", chords: ["?"] },
    ];
    const presses = [
      press("k", "KeyK"),
      press("K", "KeyK", { shift: true }),
      // Caps Lock types the capital without Shift.
      press("K", "KeyK"),
      press(" ", "Space"),
      press(" ", "Space", { shift: true }),
      press("Escape", "Escape"),
      press("Escape", "Escape", { shift: true }),
      press("?", "Slash", { shift: true }),
    ];
    expect(presses.map((event) => matchAppKey(event, bound, LINUX, false))).toEqual([
      "k",
      "shift+k",
      "k",
      "space",
      null,
      "escape",
      null,
      "shortcuts",
    ]);
    // A French layout types its digits with Shift.
    const shifted = press("1", "Digit1", { shift: true });
    const plain = press("1", "Digit1");
    expect([
      matchAppKey(shifted, alone("1"), LINUX, false),
      matchAppKey(shifted, alone("shift+1"), LINUX, false),
      matchAppKey(plain, alone("1"), LINUX, false),
      matchAppKey(plain, alone("shift+1"), LINUX, false),
    ]).toEqual(["1", "shift+1", "1", null]);
  });

  it("matches nothing while an input method composes", () => {
    const composing = { ...press("?", "Slash", LINUX_MOD), isComposing: true };
    const safari = { ...press("?", "Slash", LINUX_MOD), keyCode: 229 };
    const typed = { ...press("?", "Slash", { shift: true }), isComposing: true };
    expect(
      [composing, safari, typed].map((event) => matchAppKey(event, DEFAULT_BINDINGS, LINUX, false)),
    ).toEqual([null, null, null]);
  });

  it("never takes F6, which is the terminal's or the landmarks'", () => {
    const bound = [{ action: "shortcuts", chords: ["f6"] }];
    expect(matchAppKey(press("F6", "F6"), bound, LINUX, false)).toBeNull();
  });
});
