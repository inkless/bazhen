import { describe, expect, it, vi } from "vitest";
import type { Unpaired } from "../client/pass.ts";
import { createKept } from "./kept.ts";

/** A browser whose storage has room for `room.now` characters, and which another tab writes to as well. */
function browser() {
  const items = new Map<string, string>();
  const room = { now: Infinity };
  const stores = new Set<(event: { readonly key: string | null }) => void>();
  const unpaireds = new Set<(why: Unpaired) => void>();
  /** Words by their id; none are kept of what has no words. */
  const open = () =>
    createKept<string>(
      {
        key: "words",
        none: "",
        isNone: (words) => words === "",
        parse: (stored) => new Map(Object.entries(Object(JSON.parse(stored ?? "{}")))),
        write: (all) => JSON.stringify(Object.fromEntries(all)),
      },
      {
        read: (key) => items.get(key) ?? null,
        write(key, value) {
          if (value === null) items.delete(key);
          else if (value.length <= room.now) items.set(key, value);
        },
      },
      { addEventListener: (_, listener) => stores.add(listener) },
      {
        onUnpaired: (listener) => {
          unpaireds.add(listener);
          return () => unpaireds.delete(listener);
        },
      },
    );
  /** Another tab stores `all`, and this one is told. */
  const elsewhere = (all: Record<string, string>) => {
    items.set("words", JSON.stringify(all));
    for (const tell of stores) tell({ key: "words" });
  };
  const unpair = (why: Unpaired) => {
    for (const tell of unpaireds) tell(why);
  };
  return { items, room, open, elsewhere, unpair };
}

describe("createKept", () => {
  it("has what was written once the page is opened anew, the one changed last at the end", () => {
    const { items, open } = browser();
    const kept = open();
    kept.change("a", () => "one");
    kept.change("b", () => "two");
    kept.change("a", (was) => `${was}, more`);
    const again = open();
    expect([again.ids(), again.of("a"), again.of("c")]).toEqual([["b", "a"], "one, more", ""]);
    again.change("a", () => "");
    again.change("b", () => "");
    expect([again.ids(), items.size]).toEqual([[], 0]);
  });

  it("wakes nobody where a change makes the same", () => {
    const kept = browser().open();
    const wake = vi.fn<() => void>();
    const stop = kept.watch(wake);
    kept.change("a", () => "one");
    kept.change("a", (was) => was);
    stop();
    kept.change("a", () => "two");
    expect(wake).toHaveBeenCalledTimes(1);
  });

  it("keeps what there was no room for as another tab stores its own, and says so", () => {
    const { room, open, elsewhere } = browser();
    const kept = open();
    room.now = 5;
    kept.change("a", () => "too long for it");
    elsewhere({ b: "theirs" });
    expect([kept.of("a"), kept.of("b")]).toEqual(["too long for it", "theirs"]);
    expect([kept.isKept("a"), kept.isKept("b")]).toEqual([false, true]);
    room.now = Infinity;
    kept.change("b", () => "ours");
    expect([kept.isKept("a"), open().of("a")]).toEqual([true, "too long for it"]);
  });

  it("gives all up once the daemon cut this browser off, not where it only has to pair again", () => {
    const { items, open, unpair } = browser();
    const kept = open();
    kept.change("a", () => "one");
    unpair("new");
    const before = kept.of("a");
    unpair("removed");
    expect([before, kept.of("a"), items.size]).toEqual(["one", "", 0]);
  });
});
