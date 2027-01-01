import { describe, expect, it, vi } from "vitest";
import {
  createPanels,
  isAtBottom,
  OLD_SHELLS_KEY,
  OLD_WIDTH_KEY,
  type PanelsState,
  parseKept,
  standing,
} from "./panels.ts";

/** A device's storage, held in a map. */
function memory() {
  const items = new Map<string, string>();
  return {
    read: (key: string) => items.get(key) ?? null,
    write: (key: string, value: string) => void items.set(key, value),
  };
}

const NO_WIDTHS = { details: null, changes: null, shells: null, task: null };
const SHELLS = { place: "bottom", isOpen: undefined, height: null } as const;
const NEW: PanelsState = { right: undefined, shells: SHELLS, widths: NO_WIDTHS, over: null };

const widthsIn = (widths: unknown) => parseKept({ panels: JSON.stringify({ widths }) }).widths;
const detailsIn = (panels: string | null, oldWidth: string) =>
  parseKept({ panels, oldWidth }).widths.details;
const shellsIn = (shells: unknown) => parseKept({ panels: JSON.stringify({ shells }) }).shells;

describe("parseKept", () => {
  it.each([
    ['{"right":"changes"}', "changes"],
    ['{"right":"details"}', "details"],
    ['{"right":"shells"}', "shells"],
    ['{"right":null}', null],
    ['{"right":"notes"}', undefined],
    ["{}", undefined],
    ["not json", undefined],
    ["7", undefined],
    [null, undefined],
  ])("reads what %s says is open as %s", (panels, right) => {
    expect(parseKept({ panels })).toEqual({ right, shells: SHELLS, widths: NO_WIDTHS });
  });

  it("takes a width that is a whole number of px no less than the panel's least", () => {
    expect([
      widthsIn({ details: 320, changes: 400, shells: 320, task: 280 }),
      widthsIn({ details: 319, changes: 399, shells: 319, task: 279 }),
      widthsIn({ details: 400.5, changes: "500" }),
      widthsIn("wide"),
    ]).toEqual([
      { details: 320, changes: 400, shells: 320, task: 280 },
      NO_WIDTHS,
      NO_WIDTHS,
      NO_WIDTHS,
    ]);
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

  it("reads what it can of how Shells stand", () => {
    expect([
      shellsIn({ place: "right", isOpen: false, height: 300 }),
      shellsIn({ place: "left", isOpen: 1, height: 0 }),
      shellsIn(null),
    ]).toEqual([{ place: "right", isOpen: false, height: 300 }, SHELLS, SHELLS]);
  });

  it.each([
    ['{"position":"bottom","hidden":true}', null, undefined, "bottom", false],
    ['{"position":"right","hidden":false}', null, "shells", "right", true],
    ['{"position":"right","hidden":null}', null, "shells", "right", undefined],
    ['{"position":"right","hidden":true}', null, undefined, "right", false],
    ['{"position":"right"}', '{"right":"changes"}', "changes", "right", undefined],
    ['{"position":"right"}', '{"right":null}', "shells", "right", undefined],
    ['{"position":"right"}', '{"right":null,"shells":{}}', null, "bottom", undefined],
    ["not json", null, undefined, "bottom", undefined],
  ])(
    "goes on from Shells kept before as %s, with %s",
    (oldShells, panels, right, place, isOpen) => {
      const kept = parseKept({ panels, oldShells });
      expect([kept.right, kept.shells]).toEqual([right, { place, isOpen, height: null }]);
    },
  );
});

const over = (how: "asked" | "full" | null, panel: "changes" | "shells" = "changes") =>
  how && { panel, how };

/** Whether Shells, and Changes, are open in `state`. */
const shown = (state: PanelsState) =>
  (["shells", "changes"] as const).map(
    (panel) => standing(state, panel, { hasRoom: true }).isShown,
  );

describe("standing", () => {
  it.each([
    [null, true, { isShown: true, isFull: false }],
    [null, false, { isShown: false, isFull: false }],
    ["asked", false, { isShown: true, isFull: true }],
    ["asked", true, { isShown: true, isFull: false }],
    ["full", true, { isShown: true, isFull: true }],
    ["full", false, { isShown: true, isFull: true }],
  ] as const)("is, over the terminal as %s and with room beside it %s, %o", (how, hasRoom, is) => {
    const state = { ...NEW, right: "changes", over: over(how) } as const;
    expect([
      standing(state, "changes", { hasRoom }),
      standing(state, "details", { hasRoom, isUsual: true }),
    ]).toEqual([is, { isShown: false, isFull: false }]);
  });

  it("is open, until the person has said, where it usually is", () => {
    const seen = [true, false].map((isUsual) =>
      [undefined, null].map(
        (right) => standing({ ...NEW, right }, "details", { hasRoom: true, isUsual }).isShown,
      ),
    );
    expect(seen).toEqual([
      [true, false],
      [false, false],
    ]);
  });

  it("is of Shells at the bottom whatever is at the right, and at the right theirs alone", () => {
    const right = { ...SHELLS, place: "right", isOpen: true } as const;
    expect([
      shown({ ...NEW, right: "changes", shells: { ...SHELLS, isOpen: true } }),
      shown({ ...NEW, right: "changes", shells: right }),
      shown({ ...NEW, right: "shells", shells: right }),
    ]).toEqual([
      [true, true],
      [false, true],
      [true, false],
    ]);
  });

  it("covers the terminal with the one panel that has it, and leaves the other as it was", () => {
    const state = {
      ...NEW,
      right: "changes",
      shells: { ...SHELLS, isOpen: true },
      over: over("full", "shells"),
    } as const;
    expect([
      standing(state, "shells", { hasRoom: true }),
      standing(state, "changes", { hasRoom: true }),
    ]).toEqual([
      { isShown: true, isFull: true },
      { isShown: true, isFull: false },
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
      NEW,
      { ...NEW, right: "details", over: { panel: "details", how: "full" } },
      { ...NEW, right: "changes" },
    ]);
  });

  it("opens and closes Shells at the bottom, and leaves what is at the right", () => {
    const panels = createPanels(memory());
    panels.open("changes", true);
    const seen = [];
    panels.open("shells", true);
    seen.push(panels.current());
    panels.close("shells");
    seen.push(panels.current());
    expect(seen).toEqual(
      [true, false].map((isOpen) => ({
        ...NEW,
        right: "changes",
        shells: { ...SHELLS, isOpen },
      })),
    );
  });

  it("moves Shells to the right in place of what is there, and back under the terminal", () => {
    const panels = createPanels(memory());
    panels.open("changes", true);
    const seen = [];
    for (const place of ["right", "bottom"] as const) {
      panels.move(place, true);
      const now = panels.current();
      seen.push([now.right, now.shells.place, isAtBottom(now, "shells")]);
    }
    expect(seen).toEqual([
      ["shells", "right", false],
      [null, "bottom", true],
    ]);
  });

  it("gives Shells their height at the bottom, and their width at the right", () => {
    const panels = createPanels(memory());
    panels.size("shells", 300);
    panels.move("right", true);
    panels.size("shells", 500);
    const { shells, widths } = panels.current();
    expect([shells.height, widths]).toEqual([300, { ...NO_WIDTHS, shells: 500 }]);
  });

  it("lets one with no room cover the terminal until that is brought back, and keeps it open", () => {
    const panels = createPanels(memory());
    panels.open("changes", false);
    const asked = panels.current();
    panels.uncover();
    expect([asked, panels.current()]).toEqual([
      { ...NEW, right: "changes", over: { panel: "changes", how: "asked" } },
      { ...NEW, right: "changes" },
    ]);
  });

  it("keeps what is open on the device, and not that it covered the terminal", () => {
    const storage = memory();
    const panels = createPanels(storage);
    panels.open("changes", true);
    panels.fill("changes");
    const open = createPanels(storage).current();
    panels.close("changes");
    expect([open, createPanels(storage).current()]).toEqual([
      { ...NEW, right: "changes" },
      { ...NEW, right: null },
    ]);
  });

  it("keeps how Shells stand on the device, over how they were kept before", () => {
    const storage = memory();
    storage.write(OLD_SHELLS_KEY, '{"position":"right","hidden":false}');
    const before = createPanels(storage);
    const seen = [before.current().right];
    before.move("bottom", true);
    before.size("shells", 300);
    const after = createPanels(storage).current();
    expect([...seen, after.right, after.shells]).toEqual([
      "shells",
      null,
      { place: "bottom", isOpen: true, height: 300 },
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
        { ...NO_WIDTHS, details: 404, changes: 700 },
        { ...NO_WIDTHS, details: 404, changes: 700 },
        { ...NO_WIDTHS, changes: 700 },
      ],
      "404",
    ]);
  });

  it("keeps the width of the column beside a task's text, and opens no panel for it", () => {
    const storage = memory();
    const panels = createPanels(storage);
    panels.sizeTask(420);
    const sized = [panels.current(), createPanels(storage).current()];
    panels.sizeTask(null);
    expect([...sized, createPanels(storage).current()]).toEqual([
      { ...NEW, widths: { ...NO_WIDTHS, task: 420 } },
      { ...NEW, widths: { ...NO_WIDTHS, task: 420 } },
      NEW,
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
    panels.close("details");
    stop();
    panels.open("changes", true);
    expect([opened, unchanged, wake.mock.calls.length]).toEqual([1, 1, 2]);
  });
});
