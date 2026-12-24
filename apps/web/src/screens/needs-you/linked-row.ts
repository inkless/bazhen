import { useLayoutEffect, useState, useSyncExternalStore } from "react";
import { typesText } from "../../shell/keys/match.ts";
import type { DrawnRow } from "./drawn-rows.ts";

function subscribe(listener: () => void): () => void {
  window.addEventListener("hashchange", listener);
  window.addEventListener("popstate", listener);
  return () => {
    window.removeEventListener("hashchange", listener);
    window.removeEventListener("popstate", listener);
  };
}

/** The request the address names after its `#`, which may hold something else's place instead. */
function linked(): string {
  const name = window.location.hash.slice(1);
  return name.startsWith("attn_") ? name : "";
}

/**
 * Follows the link an alert gave, whose `#` names a row: once `rows` have loaded, the row gets focus
 * in the middle of the view, unless the person is typing. The address loses the name then, so
 * neither a row that comes later nor a return to the screen moves focus. Answers whether the row
 * wasn't there, and still isn't. `link` pins the row, whatever the address says.
 */
export function useLinkedRow(rows: readonly DrawnRow[] | undefined, link?: string): boolean {
  const named = useSyncExternalStore(subscribe, linked);
  const id = link ?? named;
  const [missing, setMissing] = useState("");
  const has = (name: string) => rows?.some(({ row }) => row.id === name) === true;
  const isLoaded = rows !== undefined;
  const isDrawn = has(id);
  const isMissing = id !== "" && isLoaded && !isDrawn;
  if (isMissing && missing !== id) setMissing(id);
  if (isDrawn && missing !== "") setMissing("");
  useLayoutEffect(() => {
    if (id === "" || !isLoaded) return;
    if (link === undefined) {
      const { pathname, search } = window.location;
      window.history.replaceState(window.history.state, "", pathname + search);
    }
    const active = document.activeElement;
    if (!isDrawn || (active instanceof HTMLElement && typesText(active))) return;
    const row = document.querySelector<HTMLElement>(`[data-need="${CSS.escape(id)}"]`);
    row?.focus({ preventScroll: true });
    row?.scrollIntoView({ block: "center" });
  }, [id, isDrawn, isLoaded, link]);
  return missing !== "" && !has(missing);
}
