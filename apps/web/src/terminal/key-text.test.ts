// @vitest-environment happy-dom
import { expect, it } from "vitest";
import { isPasteKey, keyText } from "./key-text.ts";

/** A key pressed. happy-dom says Alt is AltGr, which a browser tells apart. */
const pressed = (key: string, more: KeyboardEventInit = {}) =>
  Object.assign(new KeyboardEvent("keydown", { key, ...more }), {
    getModifierState: (name: string) => name === "AltGraph" && more.modifierAltGraph === true,
  });

const CTRL = { ctrlKey: true };
const ALT = { altKey: true };
const SHIFT = { shiftKey: true };
const META = { metaKey: true };

it.each([
  ["a letter", pressed("a"), "a"],
  ["a capital", pressed("A", SHIFT), "A"],
  ["a space", pressed(" "), " "],
  ["a character of two units", pressed("\u{1F600}"), "\u{1F600}"],
  ["a character AltGr types", pressed("@", { ...CTRL, ...ALT, modifierAltGraph: true }), "@"],
  ["Enter", pressed("Enter"), "\r"],
  ["Shift+Enter", pressed("Enter", SHIFT), "\x1b\r"],
  ["Tab", pressed("Tab"), "\t"],
  ["Backspace", pressed("Backspace"), "\x7f"],
  ["Backspace with Shift still down", pressed("Backspace", SHIFT), "\x7f"],
  ["Ctrl+R", pressed("r", CTRL), "\x12"],
  ["Ctrl+C under Caps Lock", pressed("C", CTRL), "\x03"],
])("gives what a shell is sent for %s", (_, event, text) => {
  expect(keyText(event)).toBe(text);
});

it.each([
  ["an arrow", pressed("ArrowUp")],
  ["Escape", pressed("Escape")],
  ["a function key", pressed("F1")],
  ["Shift+Tab", pressed("Tab", SHIFT)],
  ["Ctrl+Shift with a letter", pressed("T", { ...CTRL, ...SHIFT })],
  ["Ctrl with a digit", pressed("1", CTRL)],
  ["Alt with a letter", pressed("b", ALT)],
  ["Cmd with a letter", pressed("k", META)],
])("gives nothing for %s", (_, event) => {
  expect(keyText(event)).toBe(null);
});

it.each([
  ["Cmd+V", pressed("v", { code: "KeyV", ...META }), true],
  ["Ctrl+Shift+V", pressed("V", { code: "KeyV", ...CTRL, ...SHIFT }), true],
  ["Shift+Insert", pressed("Insert", SHIFT), true],
  // A program in the terminal pastes a picture on it.
  ["Ctrl+V", pressed("v", { code: "KeyV", ...CTRL }), false],
  ["v", pressed("v", { code: "KeyV" }), false],
])("says whether %s has the browser paste", (_, event, does) => {
  expect(isPasteKey(event)).toBe(does);
});
