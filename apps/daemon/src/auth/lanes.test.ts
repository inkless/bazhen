import { describe, expect, it } from "vitest";
import { MAX_READING, pinTurns, turns } from "./lanes.ts";

describe("the peer reader's lanes", () => {
  it("runs a pin at once though every reading's turn is taken", async () => {
    const releases: (() => void)[] = [];
    const readings = Array.from({ length: MAX_READING }, () =>
      turns.run(() => new Promise<void>((release) => releases.push(release)), undefined),
    );
    // A pin that would have to wait for a turn is late at once.
    const pinned = await pinTurns.run(() => Promise.resolve("pinned"), "late", 0);
    for (const release of releases) release();
    await Promise.all(readings);
    expect(pinned).toBe("pinned");
  });
});
