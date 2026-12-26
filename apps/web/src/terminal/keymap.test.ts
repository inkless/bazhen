import { describe, expect, it } from "vitest";
import {
  APPLE_KEY_MAP,
  DEFAULT_KEY_MAP,
  type KeyChord,
  type KeyMap,
  keyMapFrom,
  matchKey,
  NO_CHANGES,
  parseKeyChanges,
} from "./keymap.ts";

function keydown(key: string, mods: Partial<KeyChord> = {}): KeyChord {
  return {
    type: "keydown",
    key,
    shiftKey: false,
    ctrlKey: false,
    altKey: false,
    metaKey: false,
    isComposing: false,
    keyCode: 13,
    ...mods,
  };
}

function parsedMap(raw: unknown): KeyMap {
  const parsed = parseKeyChanges(raw);
  if (!parsed.ok) throw new Error(`fixture map rejected: ${parsed.error}`);
  return keyMapFrom(false, [], parsed.changes);
}

describe("terminal key map", () => {
  it("sends ESC CR for Shift+Enter by default", () => {
    expect(matchKey(keydown("Enter", { shiftKey: true }), DEFAULT_KEY_MAP)).toBe("\x1b\r");
  });

  it("sends Esc for Cmd+. on Apple's platforms, for an iPad keyboard with no Esc key", () => {
    expect(matchKey(keydown(".", { metaKey: true }), APPLE_KEY_MAP)).toBe("\x1b");
    expect(matchKey(keydown(".", { metaKey: true }), DEFAULT_KEY_MAP)).toBeNull();
  });

  it("leaves plain Enter to xterm.js, so it still submits", () => {
    expect(matchKey(keydown("Enter"), DEFAULT_KEY_MAP)).toBeNull();
  });

  it("does not match Ctrl+Shift+Enter against a Shift+Enter binding", () => {
    expect(
      matchKey(keydown("Enter", { shiftKey: true, ctrlKey: true }), DEFAULT_KEY_MAP),
    ).toBeNull();
  });

  it("leaves a key pressed during IME composition to the IME", () => {
    expect(
      matchKey(keydown("Enter", { shiftKey: true, isComposing: true }), DEFAULT_KEY_MAP),
    ).toBeNull();
  });

  it("leaves the key that ends a Safari IME composition to the IME", () => {
    expect(
      matchKey(keydown("Enter", { shiftKey: true, keyCode: 229 }), DEFAULT_KEY_MAP),
    ).toBeNull();
  });
});

describe("a device's own key map", () => {
  it("unbinds a default chord bound to null, leaving the key to xterm.js", () => {
    const map = parsedMap({ "shift+enter": null });
    expect(matchKey(keydown("Enter", { shiftKey: true }), map)).toBeNull();
  });

  it("applies a user binding written in kitty's chord style", () => {
    expect(matchKey(keydown("Enter", { ctrlKey: true }), parsedMap({ "ctrl+enter": "\n" }))).toBe(
      "\n",
    );
  });

  it("rejects a whole map when any chord names an unknown modifier", () => {
    expect(parseKeyChanges({ "shift+enter": "\x1b\r", "hyper+enter": "x" })).toMatchObject({
      ok: false,
    });
  });

  it("rejects a map whose binding is not a string of bytes", () => {
    expect(parseKeyChanges({ "shift+enter": 13 })).toMatchObject({ ok: false });
  });

  it("reads a chord whatever the order and case of its modifiers", () => {
    const map = parsedMap({ "Shift+Ctrl+Enter": "x" });
    expect(matchKey(keydown("Enter", { shiftKey: true, ctrlKey: true }), map)).toBe("x");
  });

  it("keeps the default bindings under a user's own", () => {
    const map = parsedMap({ "ctrl+enter": "\n" });
    expect(matchKey(keydown("Enter", { shiftKey: true }), map)).toBe("\x1b\r");
  });
});

describe("keyMapFrom", () => {
  it("is the platform's own keys when nothing is bound over them", () => {
    expect([keyMapFrom(true, [], NO_CHANGES), keyMapFrom(false, [], NO_CHANGES)]).toEqual([
      APPLE_KEY_MAP,
      DEFAULT_KEY_MAP,
    ]);
  });

  it("lays config.toml's keys over the platform's, and the device's over both", () => {
    const served = [
      { id: "shift+enter", text: "file" },
      { id: "ctrl+j", text: "file" },
      { id: "ctrl+k", text: "file" },
    ];
    const own = new Map([
      ["ctrl+j", "device"],
      ["ctrl+l", "device"],
    ]);
    expect(Object.fromEntries(keyMapFrom(true, served, own))).toEqual({
      "shift+enter": "file",
      "meta+.": "\x1b",
      "ctrl+j": "device",
      "ctrl+k": "file",
      "ctrl+l": "device",
    });
  });

  it("unbinds a chord either unbinds, unless the device binds it again", () => {
    const served = [
      { id: "shift+enter", text: null },
      { id: "meta+.", text: null },
      { id: "ctrl+j", text: "file" },
    ];
    const own = new Map([
      ["shift+enter", "device"],
      ["ctrl+j", null],
    ]);
    expect(Object.fromEntries(keyMapFrom(true, served, own))).toEqual({ "shift+enter": "device" });
  });
});
