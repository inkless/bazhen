import { KeyBindingRow, KeyProblemRow, type ViewBody } from "@bazhen/protocol/web";
import { useCallback } from "react";
import type { Async } from "../store/async.ts";
import { type Stores, useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";

/** What keys.toml says of the app's keys, as the daemon serves it. */
export interface ServedKeys {
  /** The actions it binds, by any name of an action's form: the app knows which it has. */
  readonly app: readonly KeyBindingRow[];
  /** The first problems found, of `problemCount`. */
  readonly problems: readonly KeyProblemRow[];
  readonly problemCount: number;
}

const KEYS = viewRef("keys", {});

/** What a row's schema answers, as far as reading one goes. */
interface RowSchema<T> {
  safeParse(
    raw: unknown,
  ):
    | { success: true; data: T }
    | { success: false; error: { issues: readonly { path: PropertyKey[]; code?: string }[] } };
}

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

/** The person's app keys, rendering again as keys.toml changes. */
export function useKeys(): Async<ServedKeys> {
  const { log } = useStores();
  const select = useCallback(
    (body: ViewBody): ServedKeys => {
      const count = body.fields.problemCount;
      return {
        app: rows(body, "app", KeyBindingRow, log),
        problems: rows(body, "problems", KeyProblemRow, log),
        problemCount: typeof count === "number" ? count : 0,
      };
    },
    [log],
  );
  return useView(KEYS, select);
}
