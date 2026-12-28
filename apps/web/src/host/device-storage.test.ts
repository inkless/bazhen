import { describe, expect, it } from "vitest";
import { deviceStorageOf, tabStorageOf } from "./device-storage.ts";

const refuse = () => {
  throw new DOMException("site data is blocked", "SecurityError");
};

/** A window that keeps what it is given in `items`. */
function keeping() {
  const items = new Map<string, string>();
  const kept = {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => void items.set(key, value),
    removeItem: (key: string) => void items.delete(key),
  };
  return { items, kept, win: { localStorage: kept } };
}

/** A window whose storage can't even be reached. */
const blocked = {
  get localStorage(): Storage {
    return refuse();
  },
};

/** A window whose storage is there, and refuses each call. */
const refused = { getItem: refuse, setItem: refuse, removeItem: refuse };
const refusing = { localStorage: refused };

describe("this device's storage", () => {
  it("reads back what it stored, and nothing once a key is forgotten", () => {
    const { items, win } = keeping();
    const storage = deviceStorageOf(win);
    storage.write("bazhen.k", "v");
    const stored = storage.read("bazhen.k");
    storage.write("bazhen.k", null);
    expect([stored, storage.read("bazhen.k"), items.has("bazhen.k")]).toEqual(["v", null, false]);
  });

  it.each([
    ["can't be reached", blocked],
    ["refuses each call", refusing],
  ])("finds nothing, and drops what it is given, when storage %s", (_, win) => {
    const storage = deviceStorageOf(win);
    expect(() => {
      storage.write("bazhen.k", "v");
      storage.write("bazhen.k", null);
    }).not.toThrow();
    expect(storage.read("bazhen.k")).toBeNull();
  });
});

describe("a tab's storage", () => {
  it("keeps what it is given apart from the device's, and finds nothing where it is blocked", () => {
    const device = keeping();
    const tab = keeping();
    const win = { ...device.win, sessionStorage: tab.kept };
    const storage = tabStorageOf(win);
    storage.write("bazhen.k", "v");
    const none = tabStorageOf({ sessionStorage: refused });
    none.write("bazhen.k", "v");
    expect([storage.read("bazhen.k"), tab.items.size, device.items.size, none.read("k")]).toEqual([
      "v",
      1,
      0,
      null,
    ]);
  });
});
