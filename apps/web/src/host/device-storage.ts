/**
 * What this device keeps for itself: a person's choices on it. With site data blocked, even
 * reaching the browser's storage throws, and the page goes on without it: a read that fails finds
 * nothing, and a write that fails is dropped.
 */
export interface DeviceStorage {
  read(key: string): string | null;
  /** Stores `value` under `key`, or forgets the key for `null`. */
  write(key: string, value: string | null): void;
}

/** What `win` stores for its origin: with `tabStorageOf`, all in the app that reaches a storage, on each call. */
export const deviceStorageOf = (win: { readonly localStorage: Kept }): DeviceStorage =>
  storageIn(() => win.localStorage);

/** What `win`'s tab alone stores, which goes with the tab, and stays over its reloads. */
export const tabStorageOf = (win: { readonly sessionStorage: Kept }): DeviceStorage =>
  storageIn(() => win.sessionStorage);

type Kept = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const storageIn = (kept: () => Kept): DeviceStorage => ({
  read: (key) => {
    try {
      return kept().getItem(key);
    } catch {
      return null;
    }
  },
  write: (key, value) => {
    try {
      if (value === null) kept().removeItem(key);
      else kept().setItem(key, value);
    } catch {
      // Nowhere to keep it.
    }
  },
});
