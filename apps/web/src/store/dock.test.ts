import { describe, expect, it, vi } from "vitest";
import { DOCK_KEY, createDock, parseLayout } from "./dock.ts";

/** A device's storage, held in a map. */
function memory() {
  const items = new Map<string, string>();
  return {
    read: (key: string) => items.get(key) ?? null,
    write: (key: string, value: string) => void items.set(key, value),
  };
}

const DEFAULT = { position: "bottom", expanded: false, hidden: null };

describe("parseLayout", () => {
  it.each([
    [
      '{"position":"right","expanded":true,"hidden":false}',
      { position: "right", expanded: true, hidden: false },
    ],
    ['{"position":"left","expanded":1,"hidden":"no"}', DEFAULT],
    ["not json", DEFAULT],
    [null, DEFAULT],
  ])("reads what it can of %s, and the default for the rest", (stored, layout) => {
    expect(parseLayout(stored)).toEqual(layout);
  });
});

describe("createDock", () => {
  it("keeps each change of the layout on the device, telling its watchers", () => {
    const storage = memory();
    const dock = createDock(storage);
    const wake = vi.fn<() => void>();
    const stop = dock.watch(wake);
    dock.arrange({ position: "right" });
    dock.arrange({ hidden: true });
    stop();
    dock.arrange({ expanded: true });
    expect([
      createDock(storage).current().layout,
      storage.read(DOCK_KEY) === null,
      wake.mock.calls.length,
    ]).toEqual([{ position: "right", expanded: true, hidden: true }, false, 2]);
  });

  it("still changes for this page where the device refuses to keep it", () => {
    const dock = createDock({ read: () => null, write: () => undefined });
    dock.arrange({ position: "right" });
    expect(dock.current().layout.position).toBe("right");
  });

  it("keeps each agent's last two picks, the latest first, and none once none is picked", () => {
    const dock = createDock(memory());
    for (const id of ["a", "b", "c", "b"]) dock.pick("agent_1", id);
    dock.pick("agent_2", "d");
    const picked = [...dock.current().picks];
    dock.pick("agent_1", null);
    expect([picked, dock.current().picks.get("agent_1")]).toEqual([
      [
        ["agent_1", ["b", "c"]],
        ["agent_2", ["d"]],
      ],
      [],
    ]);
  });

  it("awaits a shell it picks until it is settled", () => {
    const dock = createDock(memory());
    dock.await({ agentId: "agent_1", shellId: "a", since: 3 });
    const { awaited, picks } = dock.current();
    dock.settle();
    expect([awaited, picks.get("agent_1"), dock.current().awaited]).toEqual([
      { agentId: "agent_1", shellId: "a", since: 3 },
      ["a"],
      null,
    ]);
  });
});
