import type { Stores } from "../store/hooks.ts";

/** What a row's schema answers, as far as reading one goes. */
export interface RowSchema<T> {
  safeParse(
    raw: unknown,
  ):
    | { success: true; data: T }
    | { success: false; error: { issues: readonly { path: PropertyKey[]; code?: string }[] } };
}

/** A row, or a view's fields, as the daemon sent it. */
type Raw = Readonly<Record<string, unknown>>;

/** Reads one as the daemon sent it, or gives null for one this build can't read. */
export type Read<T> = (raw: Raw) => T | null;

/**
 * How each app reads the rows of `view` that `schema` describes, once each: a row no change touched
 * stays the same object. A row this build can't read, of a kind from another build say, is logged to
 * that app's log once. The log names the row's id and where it failed, never what it holds: a
 * person typed some of it. Each app keeps its own, so none holds rows for another.
 */
export const rowReader = <T>(view: string, schema: RowSchema<T>) =>
  readerOf(`a row of ${view} couldn't be read; it's left out`, schema);

/** How each app reads the fields of `view`, as `rowReader` reads its rows: null if it can't. */
export const fieldsReader = <T>(view: string, schema: RowSchema<T>) =>
  readerOf(`the fields of ${view} couldn't be read`, schema);

function readerOf<T>(unread: string, schema: RowSchema<T>): (stores: Stores) => Read<T> {
  const readers = new WeakMap<Stores, Read<T>>();
  return (stores) => {
    const held = readers.get(stores);
    if (held !== undefined) return held;
    const known = new WeakMap<Raw, { row: T | null }>();
    const reader: Read<T> = (raw) => {
      const before = known.get(raw);
      if (before !== undefined) return before.row;
      const parsed = schema.safeParse(raw);
      const row = parsed.success ? parsed.data : null;
      if (!parsed.success)
        stores.log(unread, {
          id: typeof raw.id === "string" ? raw.id : undefined,
          issues: parsed.error.issues.map(({ path, code }) => ({ path, code })),
        });
      known.set(raw, { row });
      return row;
    };
    readers.set(stores, reader);
    return reader;
  };
}
