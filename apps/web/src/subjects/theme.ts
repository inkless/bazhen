import { ThemeFields, type ViewBody } from "@bazhen/protocol/web";
import { useCallback, useEffect, useSyncExternalStore } from "react";
import { useStores, useView } from "../store/hooks.ts";
import type { ThemeChoice, ThemeOutcome, Themed } from "../store/theme.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader } from "./rows.ts";

export type { ThemeOutcome } from "../store/theme.ts";

const THEME = viewRef("theme", {});

const themeReader = fieldsReader("theme", ThemeFields);

/** The theme choice, and what came of the last one made here. */
export function useThemeChoice(): {
  readonly choice: ThemeChoice;
  readonly outcome: ThemeOutcome | null;
} {
  const { theme: choice } = useStores();
  return { choice, outcome: useSyncExternalStore(choice.subscribe, choice.outcome) };
}

/** Has the page follow the daemon's theme. True once the daemon told it. */
export function useThemeFollowed(): boolean {
  const stores = useStores();
  const { theme: choice } = stores;
  const fields = themeReader(stores);
  const select = useCallback((body: ViewBody): Themed | null => fields(body.fields), [fields]);
  const now = useView(THEME, select);
  const themed = now.status === "loading" ? null : (now.data ?? null);
  useEffect(() => {
    if (themed !== null) choice.told(themed);
  }, [choice, themed]);
  return themed !== null;
}
