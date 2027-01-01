import { describe, expect, it, vi } from "vitest";
import { createSends } from "./sends.ts";

describe("createSends", () => {
  it("takes one send of an agent at a time, and another agent's beside it", () => {
    const sends = createSends();
    const begun = [sends.begin("a"), sends.begin("a"), sends.begin("b")];
    sends.end("a", { status: "refused", why: "No.", key: "k", body: "" });
    expect([begun, sends.begin("a")]).toEqual([[true, false, true], true]);
  });

  it("keeps what came of the last one until it is cleared", () => {
    const sends = createSends();
    sends.begin("a");
    sends.end("a", { status: "sent", count: 3, at: 5 });
    const kept = sends.of("a");
    sends.clear("a");
    expect([kept, sends.of("a")]).toEqual([{ status: "sent", count: 3, at: 5 }, null]);
  });

  it("clears none that is on its way", () => {
    const sends = createSends();
    sends.begin("a");
    sends.clear("a");
    expect([sends.of("a"), sends.begin("a")]).toEqual([{ status: "sending" }, false]);
  });

  it("wakes its watchers on each change, and only then, until they stop", () => {
    const sends = createSends();
    const wake = vi.fn<() => void>();
    const stop = sends.watch(wake);
    sends.clear("a");
    sends.begin("a");
    sends.begin("a");
    sends.end("a", { status: "refused", why: "No.", key: "k", body: "" });
    stop();
    sends.clear("a");
    expect(wake.mock.calls.length).toBe(2);
  });
});
