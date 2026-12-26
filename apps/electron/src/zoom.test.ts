import { describe, expect, it } from "vitest";
import { type Press, zoomedBy } from "./zoom.ts";

const press = (key: string, over: Partial<Press> = {}): Press => ({
  type: "keyDown",
  key,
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

  it("leaves the page every other key, Ctrl+_ among them, and a key let go", () => {
    expect([
      ...["_", "1", "w"].map((key) => zoomedBy(press(key), 1, LINUX)),
      zoomedBy(press("0", { type: "keyUp" }), 1, LINUX),
    ]).toEqual([null, null, null, null]);
  });
});
