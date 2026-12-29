import type { Client } from "../client/client.ts";

/** Where it is kept: the host's storage, of which this layer sees no more than this. */
export interface KeptStorage {
  readonly read: (key: string) => string | null;
  readonly write: (key: string, value: string | null) => void;
}

/** Tells of what another tab stores. */
export interface StorageEvents {
  readonly addEventListener: (
    type: "storage",
    listener: (event: { readonly key: string | null }) => void,
  ) => void;
}

/** What is kept of each thing, by its id, and how it is written down. */
export interface Keeping<T> {
  /** Its own in the storage. */
  readonly key: string;
  /** What there is of one nothing is kept of. */
  readonly none: T;
  readonly isNone: (one: T) => boolean;
  /** What was stored, without what can't be read of it. */
  readonly parse: (stored: string | null) => ReadonlyMap<string, T>;
  readonly write: (all: ReadonlyMap<string, T>) => string;
}

export interface Kept<T> {
  /** The same object until it changes. */
  readonly of: (id: string) => T;
  /** Makes what is kept of `id` what `update` gives for it, or changes nothing where that is the same. */
  readonly change: (id: string, update: (was: T) => T) => void;
  /** Those of which something is kept, the one changed last at the end. */
  readonly ids: () => readonly string[];
  /** Whether what there is of it, if anything, is stored: it isn't where the device has no room. */
  readonly isKept: (id: string) => boolean;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/**
 * What a person wrote and hasn't sent, on this device until they do, or the daemon refuses this
 * browser. Each tab sees what another writes.
 */
export function createKept<T>(
  { key, none, isNone, parse, write }: Keeping<T>,
  storage: KeptStorage,
  events: StorageEvents,
  client: Pick<Client, "onUnpaired">,
): Kept<T> {
  let state = parse(storage.read(key));
  const wakes = new Set<() => void>();
  /** Those only this page has, as they couldn't be stored. */
  const unkept = new Set<string>();
  const show = (next: ReadonlyMap<string, T>) => {
    state = next;
    for (const wake of wakes) wake();
  };
  const of = (id: string) => state.get(id) ?? none;
  events.addEventListener("storage", ({ key: changed }) => {
    // A null key is another tab clearing all of storage.
    if (changed !== null && changed !== key) return;
    const next = new Map(parse(storage.read(key)));
    for (const id of unkept) next.set(id, of(id));
    show(next);
  });
  client.onUnpaired((why) => {
    // Only a browser that was cut off gives them up: one that lost its key pairs again and goes on.
    if (why !== "removed") return;
    storage.write(key, null);
    unkept.clear();
    show(new Map());
  });
  return {
    of,
    change(id, update) {
      const was = of(id);
      const now = update(was);
      if (now === was) return;
      const next = new Map(state);
      next.delete(id);
      if (!isNone(now)) next.set(id, now);
      const stored = next.size === 0 ? null : write(next);
      storage.write(key, stored);
      // A write that fails is dropped without a word.
      if (storage.read(key) === stored) unkept.clear();
      else unkept.add(id);
      show(next);
    },
    ids: () => [...state.keys()],
    isKept: (id) => !unkept.has(id) || isNone(of(id)),
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
