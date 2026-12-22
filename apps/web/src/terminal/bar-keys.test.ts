import { describe, expect, it } from "vitest";
import { type BarKey, barBytes, wantsKeyBar, withCtrl } from "./bar-keys.ts";
import { DEFAULT_KEY_MAP, type KeyMap } from "./keymap.ts";

const plain = { keyMap: DEFAULT_KEY_MAP, ctrl: false, appCursor: false };

describe("key bar bytes", () => {
  it.each<[BarKey, string]>([
    ["escape", "\x1b"],
    ["tab", "\t"],
    ["enter", "\r"],
    ["up", "\x1b[A"],
    ["down", "\x1b[B"],
    ["right", "\x1b[C"],
    ["left", "\x1b[D"],
  ])("sends %s as a desktop keyboard would", (key, bytes) => {
    expect(barBytes(key, plain)).toBe(bytes);
  });

  it("sends newline as the key map's Shift+Enter, ESC CR by default", () => {
    expect(barBytes("newline", plain)).toBe("\x1b\r");
  });

  it("sends arrows in application cursor form when the program asks for it", () => {
    expect(barBytes("up", { ...plain, appCursor: true })).toBe("\x1bOA");
    expect(barBytes("left", { ...plain, appCursor: true })).toBe("\x1bOD");
  });

  it("sends Ctrl+arrow in xterm's modifier form, in either cursor mode", () => {
    expect(barBytes("right", { ...plain, ctrl: true })).toBe("\x1b[1;5C");
    expect(barBytes("right", { ...plain, ctrl: true, appCursor: true })).toBe("\x1b[1;5C");
  });

  it("keeps newline a newline with Ctrl armed, never the CR that submits", () => {
    expect(barBytes("newline", { ...plain, ctrl: true })).toBe("\x1b\r");
    expect(barBytes("tab", { ...plain, ctrl: true })).toBe("\t");
  });

  it("sends newline as ESC CR even where Shift+Enter is unbound, never the CR that submits", () => {
    const keyMap: KeyMap = new Map();
    expect(barBytes("newline", { ...plain, keyMap })).toBe("\x1b\r");
  });

  it("takes a user's binding for a bar key over the default", () => {
    const keyMap: KeyMap = new Map([
      ["escape", "E"],
      ["shift+enter", "\n"],
      ["ctrl+arrowup", "U"],
    ]);
    expect(barBytes("escape", { ...plain, keyMap })).toBe("E");
    expect(barBytes("newline", { ...plain, keyMap })).toBe("\n");
    expect(barBytes("up", { ...plain, keyMap, ctrl: true })).toBe("U");
  });
});

describe("Ctrl on a typed character", () => {
  it.each([
    ["c", "\x03"],
    ["C", "\x03"],
    ["a", "\x01"],
    ["z", "\x1a"],
    ["@", "\x00"],
    [" ", "\x00"],
    ["[", "\x1b"],
    ["_", "\x1f"],
    ["?", "\x7f"],
    ["2", "\x00"],
    ["3", "\x1b"],
    ["7", "\x1f"],
    ["/", "\x1f"],
    ["-", "\x1f"],
    ["8", "\x7f"],
  ])("turns %j into its control code", (typed, code) => {
    expect(withCtrl(typed)).toBe(code);
  });

  it("leaves what has no control code, or is more than one character, as typed", () => {
    expect(withCtrl("1")).toBe("1");
    expect(withCtrl("é")).toBe("é");
    expect(withCtrl("ß")).toBe("ß");
    expect(withCtrl("ı")).toBe("ı");
    expect(withCtrl("ab")).toBe("ab");
  });
});

describe("which devices get the key bar", () => {
  const iPad =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15";
  const windows = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140.0";

  it("gives it to a phone, and to an iPad with a trackpad and keyboard", () => {
    expect(wantsKeyBar({ coarse: true, maxTouchPoints: 5, userAgent: "iPhone" })).toBe(true);
    expect(wantsKeyBar({ coarse: false, maxTouchPoints: 5, userAgent: iPad })).toBe(true);
  });

  it("leaves it off a touch-screen laptop and a Mac, whose keyboards have every key", () => {
    expect(wantsKeyBar({ coarse: false, maxTouchPoints: 10, userAgent: windows })).toBe(false);
    expect(wantsKeyBar({ coarse: false, maxTouchPoints: 0, userAgent: iPad })).toBe(false);
  });
});
