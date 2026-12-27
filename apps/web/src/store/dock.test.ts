import { describe, expect, it, vi } from "vitest";
import { createDock } from "./dock.ts";

describe("createDock", () => {
  it("keeps each agent's last two picks, the latest first, and none once none is picked", () => {
    const dock = createDock();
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
    const dock = createDock();
    dock.await({ agentId: "agent_1", shellId: "a", since: 3 });
    const { awaited, picks } = dock.current();
    dock.settle();
    expect([awaited, picks.get("agent_1"), dock.current().awaited]).toEqual([
      { agentId: "agent_1", shellId: "a", since: 3 },
      ["a"],
      null,
    ]);
  });

  it("tells its watchers of each change until they stop", () => {
    const dock = createDock();
    const wake = vi.fn<() => void>();
    const stop = dock.watch(wake);
    dock.pick("agent_1", "a");
    dock.settle();
    stop();
    dock.pick("agent_1", "b");
    expect(wake.mock.calls.length).toBe(2);
  });
});
