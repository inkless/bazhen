import { describe, expect, it } from "vitest";
import { type Press, zoomedBy } from "./zoom.ts";

/** Where the zoom's keys sit on a US keyboard. */
const CODES: Readonly<Record<string, string>> = { "0": "Digit0", "-": "Minus", "=": "Equal" };

const press = (key: string, over: Partial<Press> = {}): Press => ({
  type: "keyDown",
  key,
  code: CODES[key] ?? "",
  shift: false,
  control: true,
  meta: false,
  alt: false,
  ...over,
});
const LINUX = false;
const MAC = true;

describe("zoomedBy", () => {
  it("steps in on + and =, out on -, and back to nothing on 0", () => {
    expect(["+", "=", "-", "0"].map((key) => zoomedBy(press(key), 1, LINUX))).toEqual([
      1.5, 1.5, 0.5, 0,
    ]);
  });

  it("stops at half the size and at three times it", () => {
    expect([zoomedBy(press("-"), -3.5, LINUX), zoomedBy(press("+"), 6, LINUX)]).toEqual([-3.5, 6]);
  });

  it("takes Cmd on a Mac and Ctrl elsewhere, and neither with the other or Alt", () => {
    const cmd = { control: false, meta: true };
    const zooms = (mac: boolean) =>
      [{}, cmd, { meta: true }, { alt: true }, { ...cmd, alt: true }].map(
        (over) => zoomedBy(press("0", over), 1, mac) !== null,
      );
    expect([zooms(LINUX), zooms(MAC)]).toEqual([
      [true, false, false, false, false],
      [false, true, false, false, false],
    ]);
  });

  it("leaves the page a key that config.toml gives to an action, on the system it is that key on", () => {
    const cmd = { control: false, meta: true };
    const zooms = (chord: string) => [
      zoomedBy(press("0"), 1, LINUX, [chord]) !== null,
      zoomedBy(press("0", cmd), 1, MAC, [chord]) !== null,
    ];
    expect(["mod+0", "meta+0", "ctrl+0", "mod+1", "0"].map(zooms)).toEqual([
      [true, false],
      [true, false],
      [false, true],
      [true, true],
      [true, true],
    ]);
  });

  it("leaves the page - and = where an action has them, and + with its Shift apart from =", () => {
    const given = ["ctrl+-", "ctrl+shift+="];
    const plus = press("+", { code: "Equal", shift: true });
    expect([press("-"), press("="), plus].map((one) => zoomedBy(one, 1, LINUX, given))).toEqual([
      null,
      1.5,
      null,
    ]);
  });

  it("goes by where 0 is on a keyboard that types it with Shift, whose Ctrl+Shift+0 is the page's", () => {
    const french = [press("à", { code: "Digit0" }), press("0", { shift: true })];
    expect(french.map((one) => zoomedBy(one, 1, LINUX))).toEqual([0, null]);
  });

  it("leaves the page every other key, Ctrl+_ among them, and a key let go", () => {
    expect([
      ...["_", "1", "w"].map((key) => zoomedBy(press(key), 1, LINUX)),
      zoomedBy(press("0", { type: "keyUp" }), 1, LINUX),
    ]).toEqual([null, null, null, null]);
  });
});
