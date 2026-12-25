import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HOLD_MS, listenForHold } from "./hold.ts";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

type Held = Partial<Record<"ctrlKey" | "shiftKey" | "altKey" | "metaKey" | "repeat", boolean>>;

/** A page whose Mod is watched, and what it says as keys go down and up and time passes. */
function page(apple: boolean, modalOpen = () => false) {
  const window = new EventTarget();
  const said: boolean[] = [];
  const stop = listenForHold({ window, modalOpen }, apple, (held) => said.push(held));
  const press =
    (type: string) =>
    (key: string, held: Held = {}) =>
      window.dispatchEvent(Object.assign(new Event(type), { key, ...held }));
  return {
    said,
    stop,
    down: press("keydown"),
    up: press("keyup"),
    tell: (type: string) => window.dispatchEvent(new Event(type)),
    /** A blur of something in the page, which the window's capture sees on its way there. */
    blurInside: () => {
      const blur = new Event("blur");
      Object.defineProperties(blur, { target: { value: new EventTarget() } });
      window.dispatchEvent(blur);
    },
  };
}

const wait = (ms = HOLD_MS) => vi.advanceTimersByTime(ms);
const META = { metaKey: true };
const BOTH = { ctrlKey: true, shiftKey: true };

/** What is said of a hold that `end` ends. */
function ended(end: (keys: ReturnType<typeof page>) => void) {
  const keys = page(true);
  keys.down("Meta", META);
  wait();
  end(keys);
  wait();
  return keys.said;
}

describe("holding Mod", () => {
  it("is said once it alone has been down long enough, and ends as it goes up", () => {
    const { said, down, up } = page(true);
    down("Meta", META);
    wait(HOLD_MS - 1);
    const before = [...said];
    wait(1);
    up("Meta");
    expect([before, said]).toEqual([[], [true, false]]);
  });

  it("is Control and Shift together off Apple's keyboards, in either order", () => {
    const { said, down, up } = page(false);
    down("Control", { ctrlKey: true });
    wait();
    const alone = [...said];
    down("Shift", BOTH);
    wait();
    up("Control", { shiftKey: true });
    up("Shift");
    down("Shift", { shiftKey: true });
    down("Control", BOTH);
    wait();
    expect([alone, said]).toEqual([[], [true, false, true]]);
  });

  it("is never said once another key went down with it, until it is pressed afresh", () => {
    const { said, down, up } = page(true);
    down("Meta", META);
    down("k", META);
    wait();
    const spoiled = [...said];
    up("Meta");
    down("Meta", META);
    wait();
    expect([spoiled, said]).toEqual([[], [true]]);
  });

  it("isn't said for a Shift pressed again while Control is still down after another key", () => {
    const { said, down, up } = page(false);
    down("Control", { ctrlKey: true });
    down("c", { ctrlKey: true });
    down("Shift", BOTH);
    wait();
    up("Shift", { ctrlKey: true });
    down("Shift", BOTH);
    wait();
    expect(said).toEqual([]);
  });

  it("ends at another key, another modifier or a press of the pointer", () => {
    expect([
      ended(({ down }) => down("2", META)),
      ended(({ down }) => down("Alt", { ...META, altKey: true })),
      ended(({ tell }) => tell("pointerdown")),
    ]).toEqual([
      [true, false],
      [true, false],
      [true, false],
    ]);
  });

  it("ends, or never begins, as the window loses focus, whose key goes up elsewhere", () => {
    const shown = page(true);
    shown.down("Meta", META);
    wait();
    shown.tell("blur");
    const left = page(true);
    left.down("Meta", META);
    left.tell("blur");
    wait();
    expect([shown.said, left.said]).toEqual([[true, false], []]);
  });

  it("goes on as focus moves inside the page", () => {
    const { said, down, blurInside } = page(true);
    down("Meta", META);
    blurInside();
    wait();
    blurInside();
    expect(said).toEqual([true]);
  });

  it("goes on through the repeats of a held key", () => {
    const { said, down } = page(false);
    down("Control", { ctrlKey: true });
    down("Shift", BOTH);
    wait(HOLD_MS - 1);
    down("Shift", { ...BOTH, repeat: true });
    wait(1);
    expect(said).toEqual([true]);
  });

  it("isn't said behind a modal, where the app's keys do nothing", () => {
    const { said, down } = page(true, () => true);
    down("Meta", META);
    wait();
    expect(said).toEqual([]);
  });

  it("isn't said once nothing listens", () => {
    const { said, stop, down } = page(true);
    down("Meta", META);
    stop();
    wait();
    expect(said).toEqual([]);
  });
});
