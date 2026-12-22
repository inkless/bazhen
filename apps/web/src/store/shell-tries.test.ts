import { describe, expect, it, vi } from "vitest";
import { createShellTries } from "./shell-tries.ts";

const seen = { state: "failed", generation: 3 };

describe("createShellTries", () => {
  it("takes one action on a shell at a time, and another once that one is over", () => {
    const tries = createShellTries();
    const first = tries.take("a", seen);
    const during = [tries.take("a", seen), tries.take("b", seen)];
    tries.land("a");
    const landed = tries.current().get("a");
    expect([first, during, landed, tries.take("a", seen)]).toEqual([
      true,
      [false, true],
      { flying: false, seen },
      true,
    ]);
  });

  it("holds nothing of an action refused, telling its watchers until they stop", () => {
    const tries = createShellTries();
    const wake = vi.fn<() => void>();
    const stop = tries.watch(wake);
    tries.take("a", seen);
    tries.drop("a");
    stop();
    tries.take("b", seen);
    expect([[...tries.current().keys()], wake.mock.calls.length]).toEqual([["b"], 2]);
  });
});
