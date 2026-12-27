import { describe, expect, it, vi } from "vitest";
import { createPanels, OLD_WIDTH_KEY, parseKept, standing } from "./panels.ts";

/** A device's storage, held in a map. */
function memory() {
  const items = new Map<string, string>();
  return {
    read: (key: string) => items.get(key) ?? null,
    write: (key: string, value: string) => void items.set(key, value),
  };
}

const NO_WIDTHS = { details: null, changes: null };

const widthsIn = (widths: unknown) => parseKept(JSON.stringify({ widths }), null).widths;
const detailsIn = (stored: string | null, old: string) => parseKept(stored, old).widths.details;

describe("parseKept", () => {
  it.each([
    ['{"right":"changes"}', "changes"],
    ['{"right":"details"}', "details"],
    ['{"right":null}', null],
    ['{"right":"shells"}', undefined],
    ["{}", undefined],
    ["not json", undefined],
    ["7", undefined],
    [null, undefined],
  ])("reads what %s says is open as %s", (stored, right) => {
    expect(parseKept(stored, null)).toEqual({ right, widths: NO_WIDTHS });
  });

  it("takes a width that is a whole number of px no less than the panel's least", () => {
    expect([
      widthsIn({ details: 320, changes: 400 }),
      widthsIn({ details: 319, changes: 399 }),
      widthsIn({ details: 400.5, changes: "500" }),
      widthsIn("wide"),
    ]).toEqual([{ details: 320, changes: 400 }, NO_WIDTHS, NO_WIDTHS, NO_WIDTHS]);
  });

  it("takes Details' width from where it was kept before, until it is given or reset", () => {
    expect([
      detailsIn(null, "404"),
      detailsIn('{"right":"details"}', "404"),
      detailsIn(null, "wide"),
      detailsIn('{"widths":{"details":500}}', "404"),
      detailsIn('{"widths":{"details":null}}', "404"),
    ]).toEqual([404, 404, null, 500, null]);
  });
});

describe("standing", () => {
  it.each([
    [null, true, { isShown: true, isFull: false }],
    [null, false, { isShown: false, isFull: false }],
    ["asked", false, { isShown: true, isFull: true }],
    ["asked", true, { isShown: true, isFull: false }],
    ["full", true, { isShown: true, isFull: true }],
    ["full", false, { isShown: true, isFull: true }],
  ] as const)("is, over the terminal as %s and with room beside it %s, %o", (over, hasRoom, is) => {
    expect([
      standing({ right: "changes", over }, "changes", { hasRoom }),
      standing({ right: "changes", over }, "details", { hasRoom, isUsual: true }),
    ]).toEqual([is, { isShown: false, isFull: false }]);
  });

  it("is open, until the person has said, where it usually is", () => {
    const shown = [true, false].map((isUsual) =>
      [undefined, null].map(
        (right) => standing({ right, over: null }, "details", { hasRoom: true, isUsual }).isShown,
      ),
    );
    expect(shown).toEqual([
      [true, false],
      [false, false],
    ]);
  });
});

describe("createPanels", () => {
  it("opens one in the place of the other, at its own size", () => {
    const panels = createPanels(memory());
    const seen = [panels.current()];
    panels.fill("details");
    seen.push(panels.current());
    panels.open("changes", true);
    seen.push(panels.current());
    expect(seen).toEqual([
      { right: undefined, widths: NO_WIDTHS, over: null },
      { right: "details", widths: NO_WIDTHS, over: "full" },
      { right: "changes", widths: NO_WIDTHS, over: null },
    ]);
  });

  it("lets one with no room cover the terminal until that is brought back, and keeps it open", () => {
    const panels = createPanels(memory());
    panels.open("changes", false);
    const asked = panels.current();
    panels.uncover();
    expect([asked, panels.current()]).toEqual([
      { right: "changes", widths: NO_WIDTHS, over: "asked" },
      { right: "changes", widths: NO_WIDTHS, over: null },
    ]);
  });

  it("keeps what is open on the device, and not that it covered the terminal", () => {
    const storage = memory();
    const panels = createPanels(storage);
    panels.open("changes", true);
    panels.fill("changes");
    const open = createPanels(storage).current();
    panels.close();
    expect([open, createPanels(storage).current()]).toEqual([
      { right: "changes", widths: NO_WIDTHS, over: null },
      { right: null, widths: NO_WIDTHS, over: null },
    ]);
  });

  it("keeps a width for each on the device, over the other's opening and one kept before", () => {
    const storage = memory();
    storage.write(OLD_WIDTH_KEY, "404");
    const panels = createPanels(storage);
    panels.size("changes", 700);
    panels.open("details", true);
    const seen = [panels.current().widths, createPanels(storage).current().widths];
    panels.size("details", null);
    seen.push(createPanels(storage).current().widths);
    expect([seen, storage.read(OLD_WIDTH_KEY)]).toEqual([
      [
        { details: 404, changes: 700 },
        { details: 404, changes: 700 },
        { details: null, changes: 700 },
      ],
      "404",
    ]);
  });

  it("tells its watchers of each change, and of none that changes nothing, until they stop", () => {
    const panels = createPanels(memory());
    const wake = vi.fn<() => void>();
    const stop = panels.watch(wake);
    panels.open("details", true);
    const opened = wake.mock.calls.length;
    panels.uncover();
    panels.open("details", true);
    panels.size("details", null);
    const unchanged = wake.mock.calls.length;
    panels.close();
    stop();
    panels.open("changes", true);
    expect([opened, unchanged, wake.mock.calls.length]).toEqual([1, 1, 2]);
  });
});
