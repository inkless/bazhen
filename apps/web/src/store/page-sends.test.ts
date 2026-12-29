import { describe, expect, it } from "vitest";
import { createPageSends } from "./page-sends.ts";

function made() {
  let keys = 0;
  return createPageSends(() => `key-${++keys}`);
}

describe("the sends of pages' answers", () => {
  it("go one at a time for a page, and keep no other page's waiting", () => {
    const sends = made();
    expect(["a", "a", "b"].map((page) => sends.begin(page, "x"))).toEqual(["key-1", null, "key-2"]);
  });

  it("have the same key for the same again until it arrived", () => {
    const sends = made();
    const unsure = { status: "unsure", why: "no answer" } as const;
    const tries = [
      ["x", unsure],
      ["y", unsure],
      ["y", { status: "none" }],
      ["y", unsure],
    ] as const;
    const keys = tries.map(([body, came]) => {
      const key = sends.begin("a", body);
      sends.end("a", came);
      return key;
    });
    expect(keys).toEqual(["key-1", "key-2", "key-2", "key-3"]);
  });

  it("keep whom each page's go to through a send, until that is taken back", () => {
    const sends = made();
    const to = { id: "agent_1", label: "@LK-1", isUsual: false };
    sends.choose("a", to);
    sends.begin("a", "x");
    sends.end("a", { status: "none" });
    const seen = [sends.to("a"), sends.to("b")];
    sends.choose("a", null);
    expect([...seen, sends.to("a")]).toEqual([to, null, null]);
  });

  it("tell of how each went, and wake who watches", () => {
    const sends = made();
    const seen: string[] = [];
    const stop = sends.watch(() => seen.push(sends.of("a").status));
    sends.begin("a", "x");
    sends.end("a", { status: "refused", why: "no", isOther: false });
    stop();
    sends.begin("a", "x");
    expect([seen, sends.of("b").status]).toEqual([["sending", "refused"], "none"]);
  });
});
