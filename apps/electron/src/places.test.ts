import { describe, expect, it } from "vitest";
import { keyOf, placeOf } from "./places.ts";
import type { Press } from "./zoom.ts";

const NONE = { control: false, meta: false, alt: false, shift: false };
const pressed = (code: string, held: Partial<Press>): Press => ({
  type: "keyDown",
  key: "x",
  code,
  ...NONE,
  ...held,
});
const LINUX = { control: true, alt: true };
const MAC = { meta: true, alt: true };

describe("the keys of the places in the strip", () => {
  it("are Ctrl+Alt with a digit, and ⌘⌥ on a Mac, by where the key is", () => {
    const digits = Array.from({ length: 9 }, (_, at) => at + 1);
    const placed = (held: Partial<Press>, mac: boolean) =>
      digits.map((digit) => placeOf(pressed(`Digit${digit}`, held), mac));
    expect(placed(LINUX, false)).toEqual(digits);
    expect(placed(MAC, true)).toEqual(digits);
  });

  it.each<[string, Press, boolean]>([
    ["Ctrl+Alt+0", pressed("Digit0", LINUX), false],
    ["Alt with a digit", pressed("Digit1", { alt: true }), false],
    ["Ctrl with a digit", pressed("Digit1", { control: true }), false],
    ["Ctrl+Alt+Shift with a digit", pressed("Digit1", { ...LINUX, shift: true }), false],
    ["Ctrl+Alt with a digit on a Mac", pressed("Digit1", LINUX), true],
    ["⌘⌥ with a digit on Linux", pressed("Digit1", MAC), false],
    ["all of them with a digit", pressed("Digit1", { ...LINUX, meta: true }), false],
    ["Ctrl+Alt with a letter", pressed("KeyT", LINUX), false],
    ["Ctrl+Alt with a digit of the keypad", pressed("Numpad1", LINUX), false],
    ["the key let go", { ...pressed("Digit1", LINUX), type: "keyUp" }, false],
  ])("are not %s", (_which, press, mac) => {
    expect(placeOf(press, mac)).toBeNull();
  });

  it("are told for the first nine", () => {
    expect([keyOf(1, false), keyOf(9, true), keyOf(10, false)]).toEqual([
      "Ctrl+Alt+1",
      "⌘⌥9",
      null,
    ]);
  });
});
