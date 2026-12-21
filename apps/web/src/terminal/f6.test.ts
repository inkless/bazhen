import { describe, expect, it } from "vitest";
import { f6Bytes, keepF6, type KeyPlatform, xtermPlatform } from "./f6.ts";
import { DEFAULT_KEY_MAP, type KeyMap } from "./keymap.ts";

const LINUX: KeyPlatform = { mac: false, windows: false, macOptionIsMeta: false };

/** An F6 keydown with the modifiers named, as the browser makes it. */
const f6 = (
  held: { shift?: boolean; alt?: boolean; ctrl?: boolean; meta?: boolean; altGraph?: boolean } = {},
) =>
  Object.assign(new Event("keydown", { cancelable: true }), {
    key: "F6",
    keyCode: 117,
    isComposing: false,
    shiftKey: held.shift === true,
    altKey: held.alt === true,
    ctrlKey: held.ctrl === true,
    metaKey: held.meta === true,
    getModifierState: (key: string) => key === "AltGraph" && held.altGraph === true,
  });

describe("f6Bytes", () => {
  // xterm.js 6.0.0, src/common/input/Keyboard.ts, case 117: ESC [17~, or ESC [17;<m+1>~ where m
  // is shift 1 | alt 2 | ctrl 4 | meta 8.
  it("sends what xterm.js sends for F6 with each set of modifiers", () => {
    const sets = Array.from({ length: 16 }, (_, m) => ({
      shift: (m & 1) !== 0,
      alt: (m & 2) !== 0,
      ctrl: (m & 4) !== 0,
      meta: (m & 8) !== 0,
    }));
    expect(sets.map((held) => f6Bytes(f6(held), LINUX))).toEqual([
      "\x1b[17~",
      "\x1b[17;2~",
      "\x1b[17;3~",
      "\x1b[17;4~",
      "\x1b[17;5~",
      "\x1b[17;6~",
      "\x1b[17;7~",
      "\x1b[17;8~",
      "\x1b[17;9~",
      "\x1b[17;10~",
      "\x1b[17;11~",
      "\x1b[17;12~",
      "\x1b[17;13~",
      "\x1b[17;14~",
      "\x1b[17;15~",
      "\x1b[17;16~",
    ]);
  });

  // xterm.js 6.0.0, src/browser/CoreBrowserTerminal.ts, _isThirdLevelShift, and _keyDown's
  // composition check.
  it("sends nothing where xterm.js reads a third-level shift, or an IME is composing", () => {
    const mac = { ...LINUX, mac: true };
    const windows = { ...LINUX, windows: true };
    expect([
      f6Bytes(f6({ alt: true }), mac),
      f6Bytes(f6({ alt: true }), { ...mac, macOptionIsMeta: true }),
      f6Bytes(f6({ alt: true, ctrl: true }), windows),
      f6Bytes(f6({ altGraph: true }), windows),
      f6Bytes(f6({ alt: true, ctrl: true }), LINUX),
      f6Bytes(Object.assign(f6(), { isComposing: true }), LINUX),
    ]).toEqual(["", "\x1b[17;3~", "", "", "\x1b[17;7~", ""]);
  });
});

describe("xtermPlatform", () => {
  // xterm.js 6.0.0, src/common/Platform.ts, isMac and isWindows.
  it("reads a Mac and Windows from navigator.platform as xterm.js does", () => {
    expect(
      ["MacIntel", "Win32", "Linux x86_64", "iPhone"].map((p) => {
        const { mac, windows } = xtermPlatform(p, false);
        return [mac, windows];
      }),
    ).toEqual([
      [true, false],
      [false, true],
      [false, false],
      [false, false],
    ]);
  });
});

/** A window whose F6 the guard keeps while `focused` says the terminal holds focus. */
const guarded = (
  focused: boolean,
  keyMap: KeyMap = DEFAULT_KEY_MAP,
  { platform = LINUX, held = {} }: { platform?: KeyPlatform; held?: Parameters<typeof f6>[0] } = {},
) => {
  const window = new EventTarget();
  const sent: string[] = [];
  keepF6(
    { window },
    () => focused,
    () => keyMap,
    () => platform,
    (text) => sent.push(text),
  );
  const press = () => {
    const event = f6(held);
    window.dispatchEvent(event);
    return { sent, stopped: event.cancelBubble, prevented: event.defaultPrevented };
  };
  return press;
};

describe("keepF6", () => {
  it("takes F6 from the page and sends it to the program while the terminal holds focus", () => {
    expect(guarded(true)()).toEqual({ sent: ["\x1b[17~"], stopped: true, prevented: true });
  });

  it("leaves F6 to the page while focus is outside the terminal", () => {
    expect(guarded(false)()).toEqual({ sent: [], stopped: false, prevented: false });
  });

  it("leaves F6 to the page where xterm.js sends nothing, as for Option+F6 on a Mac", () => {
    const mac = { ...LINUX, mac: true };
    expect(guarded(true, DEFAULT_KEY_MAP, { platform: mac, held: { alt: true } })()).toEqual({
      sent: [],
      stopped: false,
      prevented: false,
    });
  });

  it("swallows F6 a user bound to nothing, sending nothing", () => {
    expect(guarded(true, new Map([["f6", ""]]))()).toEqual({
      sent: [],
      stopped: true,
      prevented: true,
    });
  });

  it("sends the text a user bound F6 to, not xterm.js's", () => {
    expect(guarded(true, new Map([["f6", "\x1bOQ"]]))().sent).toEqual(["\x1bOQ"]);
  });
});
