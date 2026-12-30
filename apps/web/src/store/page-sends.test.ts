import { describe, expect, it } from "vitest";
import { createPageSends } from "./page-sends.ts";

/** What sends the answer `pick` with `open` left. */
const asked = (pick: string, ...open: string[]) => ({
  address: "a.html",
  agentId: "agent_1",
  answers: [{ shown: "1", pick }],
  open,
});
const UNSURE = { status: "unsure", why: "no answer" } as const;

function made() {
  let keys = 0;
  return createPageSends(() => `key-${++keys}`);
}

describe("the sends of pages' answers", () => {
  it("go one at a time for a page, and keep no other page's waiting", () => {
    const sends = made();
    expect(["a", "a", "b"].map((page) => sends.begin(page, asked("x"))?.key)).toEqual([
      "key-1",
      undefined,
      "key-2",
    ]);
  });

  it("have the same key for the same again until it arrived", () => {
    const sends = made();
    const tries = [
      ["x", UNSURE],
      ["y", UNSURE],
      ["y", { status: "none" }],
      ["y", UNSURE],
    ] as const;
    const keys = tries.map(([pick, came]) => {
      const begun = sends.begin("a", asked(pick));
      sends.end("a", came);
      return begun?.key;
    });
    expect(keys).toEqual(["key-1", "key-2", "key-2", "key-3"]);
  });

  it("are once more what they were while they may have arrived, whatever is open by then", () => {
    const sends = made();
    sends.begin("a", asked("x", "2"));
    sends.end("a", UNSURE);
    expect(sends.begin("a", asked("x", "2", "3"))).toMatchObject({
      key: "key-1",
      asked: asked("x", "2"),
    });
    sends.end("a", { status: "refused", why: "no", isOther: true });
    expect(sends.begin("a", asked("x", "3"))).toEqual({ key: "key-2", asked: asked("x", "3") });
  });

  it("keep whom each page's go to through a send, until that is taken back", () => {
    const sends = made();
    const to = { id: "agent_1", label: "@LK-1", isUsual: false };
    sends.choose("a", to);
    sends.begin("a", asked("x"));
    sends.end("a", { status: "none" });
    const seen = [sends.to("a"), sends.to("b")];
    sends.choose("a", null);
    expect([...seen, sends.to("a")]).toEqual([to, null, null]);
  });

  it("tell of how each went, and wake who watches", () => {
    const sends = made();
    const seen: string[] = [];
    const stop = sends.watch(() => seen.push(sends.of("a").status));
    sends.begin("a", asked("x"));
    sends.end("a", { status: "refused", why: "no", isOther: false });
    stop();
    sends.begin("a", asked("x"));
    expect([seen, sends.of("b").status]).toEqual([["sending", "refused"], "none"]);
  });
});
