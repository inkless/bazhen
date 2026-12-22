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

/** What `win` stores for its origin: the one place in the app that reaches it, on each call. */
export function deviceStorageOf(win: {
  readonly localStorage: Pick<Storage, "getItem" | "setItem" | "removeItem">;
}): DeviceStorage {
  return {
    read: (key) => {
      try {
        return win.localStorage.getItem(key);
      } catch {
        return null;
      }
    },
    write: (key, value) => {
      try {
        if (value === null) win.localStorage.removeItem(key);
        else win.localStorage.setItem(key, value);
      } catch {
        // Nowhere to keep it.
      }
    },
  };
}
