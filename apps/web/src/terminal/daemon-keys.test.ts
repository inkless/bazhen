import type { KeysResponse } from "@bazhen/protocol/web";
import { describe, expect, it, vi } from "vitest";
import { daemonKeysStore, watchDaemonKeys, type Page } from "./daemon-keys.ts";

const keys = (text: string): KeysResponse => ({
  app: [],
  terminal: [{ chord: "ctrl+a", text }],
  problems: [],
});

describe("the daemon's keys", () => {
  it("are null until read, then the last read, telling listeners only of a change", async () => {
    const fetch = vi
      .fn<() => Promise<KeysResponse>>()
      .mockResolvedValueOnce(keys("one"))
      .mockResolvedValueOnce(keys("one"))
      .mockRejectedValueOnce(new Error("down"))
      .mockResolvedValueOnce(keys("two"));
    const store = daemonKeysStore(fetch);
    let told = 0;
    store.subscribe(() => (told += 1));
    expect(store.read()).toBeNull();
    await store.refresh();
    expect([store.read(), told]).toEqual([keys("one"), 1]);
    await store.refresh();
    expect(told).toBe(1);
    await store.refresh();
    expect([store.read(), told]).toEqual([keys("one"), 1]);
    await store.refresh();
    expect([store.read(), told]).toEqual([keys("two"), 2]);
  });

  it("are read at once and again each time the page is shown, not when it is hidden", () => {
    let reads = 0;
    let shown: (() => void) | undefined;
    const page: { visibilityState: DocumentVisibilityState } & Page = {
      visibilityState: "visible",
      addEventListener: (_, listener) => {
        shown = listener;
      },
      removeEventListener: () => {
        shown = undefined;
      },
    };
    const stop = watchDaemonKeys(
      {
        refresh: async () => {
          reads += 1;
        },
      },
      page,
    );
    expect(reads).toBe(1);
    page.visibilityState = "hidden";
    shown?.();
    expect(reads).toBe(1);
    page.visibilityState = "visible";
    shown?.();
    expect(reads).toBe(2);
    stop();
    expect(shown).toBeUndefined();
  });
});
