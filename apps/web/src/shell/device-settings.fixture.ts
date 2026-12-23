import { DEFAULT_KEY_MAP } from "../terminal/keymap.ts";
import { createDeviceStore, type DevicePage } from "./device-settings.ts";

/** A page over `stored` that no browser is behind; one that is `blocked` keeps nothing written. */
export function fakePage(stored: Record<string, string> = {}, { blocked = false } = {}) {
  const items = new Map(Object.entries(stored));
  const listeners: Parameters<DevicePage["events"]["addEventListener"]>[1][] = [];
  const root: { dataset: Record<string, string> } = { dataset: {} };
  const page: DevicePage = {
    storage: {
      read: (key) => items.get(key) ?? null,
      write: (key, value) => {
        if (blocked) return;
        if (value === null) items.delete(key);
        else items.set(key, value);
      },
    },
    root,
    events: { addEventListener: (_, listener) => void listeners.push(listener) },
    keyMap: DEFAULT_KEY_MAP,
  };
  /** Another tab of the device stores `value`, or forgets the key for null; a null key is them all. */
  const otherTab = (key: string | null, value: string | null) => {
    if (key !== null && value === null) items.delete(key);
    else if (key !== null && value !== null) items.set(key, value);
    for (const listener of listeners) listener({ key, newValue: value });
  };
  return { page, items, root, otherTab };
}

/** A store over a `fakePage`. */
export function fakeDevice(...args: Parameters<typeof fakePage>) {
  const fake = fakePage(...args);
  return { ...fake, store: createDeviceStore(fake.page) };
}
