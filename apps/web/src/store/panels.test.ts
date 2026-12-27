import { describe, expect, it, vi } from "vitest";
import { PANELS_KEY, createPanels, parseRight, standing } from "./panels.ts";

/** A device's storage, held in a map. */
function memory() {
  const items = new Map<string, string>();
  return {
    read: (key: string) => items.get(key) ?? null,
    write: (key: string, value: string) => void items.set(key, value),
  };
}

describe("parseRight", () => {
  it.each([
    ['{"right":"changes"}', "changes"],
    ['{"right":"details"}', "details"],
    ['{"right":null}', null],
    ['{"right":"shells"}', "details"],
    ["{}", "details"],
    ["not json", "details"],
    [null, "details"],
  ])("reads %s as %s", (stored, right) => {
    expect(parseRight(stored)).toBe(right);
  });
});

describe("standing", () => {
  it.each([
    [null, true, { isShown: true, isFull: false }],
    [null, false, { isShown: false, isFull: false }],
    ["asked", false, { isShown: true, isFull: false }],
    ["asked", true, { isShown: true, isFull: false }],
    ["full", true, { isShown: true, isFull: true }],
    ["full", false, { isShown: true, isFull: true }],
  ] as const)("is, over the terminal as %s and with room beside it %s, %o", (over, room, is) => {
    expect([
      standing({ right: "changes", over }, "changes", room),
      standing({ right: "changes", over }, "details", room),
    ]).toEqual([is, { isShown: false, isFull: false }]);
  });
});

describe("createPanels", () => {
  it("opens one in the place of the other, at its own size", () => {
    const panels = createPanels(memory());
    const seen = [panels.current()];
    panels.fill();
    seen.push(panels.current());
    panels.open("changes", true);
    seen.push(panels.current());
    expect(seen).toEqual([
      { right: "details", over: null },
      { right: "details", over: "full" },
      { right: "changes", over: null },
    ]);
  });

  it("lets one with no room cover the terminal until that is brought back, and keeps it open", () => {
    const panels = createPanels(memory());
    panels.open("changes", false);
    const asked = panels.current();
    panels.uncover();
    expect([asked, panels.current()]).toEqual([
      { right: "changes", over: "asked" },
      { right: "changes", over: null },
    ]);
  });

  it("keeps what is open on the device, and not that it covered the terminal", () => {
    const storage = memory();
    const panels = createPanels(storage);
    panels.open("changes", true);
    panels.fill();
    const open = createPanels(storage).current();
    panels.close();
    expect([open, createPanels(storage).current(), storage.read(PANELS_KEY)]).toEqual([
      { right: "changes", over: null },
      { right: null, over: null },
      '{"right":null}',
    ]);
  });

  it("tells its watchers of each change, and of none that changes nothing, until they stop", () => {
    const panels = createPanels(memory());
    const wake = vi.fn<() => void>();
    const stop = panels.watch(wake);
    panels.uncover();
    panels.open("details", true);
    const unchanged = wake.mock.calls.length;
    panels.close();
    stop();
    panels.open("changes", true);
    expect([unchanged, wake.mock.calls.length]).toEqual([0, 1]);
  });
});
