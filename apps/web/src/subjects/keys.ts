import {
  KeyBindingRow,
  KeyProblemRow,
  KeysFields,
  KeyTextRow,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback } from "react";
import type { Async } from "../store/async.ts";
import { type Stores, useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { type RowSchema, fieldsReader } from "./rows.ts";

/** What `[keys]` in config.toml says, as the daemon serves it. */
export interface ServedKeys {
  /** The actions it binds, by any name of an action's form: the app knows which it has. */
  readonly app: readonly KeyBindingRow[];
  /** The chords it binds in terminals, each to its text, or to null to unbind it. */
  readonly terminal: readonly KeyTextRow[];
  /** The first problems found, of `problemCount`. */
  readonly problems: readonly KeyProblemRow[];
  /** Null when this build can't read it. */
  readonly problemCount: number | null;
  /** Whether a keys.toml is still there, which isn't read any more. */
  readonly keysFileLeft: boolean;
}

const KEYS = viewRef("keys", {});

const countReader = fieldsReader("keys", KeysFields);

/**
 * The rows of `list` that `schema` reads. One this build can't read is left out and logged by where
 * it failed alone: its id may be a key the person wrote.
 */
function rows<T>(body: ViewBody, list: string, schema: RowSchema<T>, log: Stores["log"]): T[] {
  return (body.lists[list] ?? []).flatMap((raw) => {
    const parsed = schema.safeParse(raw);
    if (parsed.success) return [parsed.data];
    log("a row of keys couldn't be read; it's left out", {
      issues: parsed.error.issues.map(({ path, code }) => ({ path, code })),
    });
    return [];
  });
}

/** The person's keys, rendering again as they change. */
export function useKeys(): Async<ServedKeys> {
  const stores = useStores();
  const { log } = stores;
  const fields = countReader(stores);
  const select = useCallback(
    (body: ViewBody): ServedKeys => ({
      app: rows(body, "app", KeyBindingRow, log),
      terminal: rows(body, "terminal", KeyTextRow, log),
      problems: rows(body, "problems", KeyProblemRow, log),
      problemCount: fields(body.fields)?.problemCount ?? null,
      keysFileLeft: fields(body.fields)?.keysFileLeft ?? false,
    }),
    [log, fields],
  );
  return useView(KEYS, select);
}
