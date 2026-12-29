import { AskedPageRow, type ViewBody } from "@bazhen/protocol/web";
import { useCallback } from "react";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { rowReader } from "./rows.ts";

export type { AskedPageRow };

const VIEW = "work.asked_pages";
const REF = viewRef(VIEW, {});
const readerOf = rowReader(VIEW, AskedPageRow);
const NONE: ReadonlyMap<string, AskedPageRow> = new Map();

/** What the page asks that each open question is about, by the question's id; none until it is read. */
export function useAskedPages(): ReadonlyMap<string, AskedPageRow> {
  const stores = useStores();
  const select = useCallback(
    ({ lists: { pages = [] } }: ViewBody): ReadonlyMap<string, AskedPageRow> =>
      new Map(pages.flatMap((raw) => readerOf(stores)(raw) ?? []).map((row) => [row.id, row])),
    [stores],
  );
  const live = useView(REF, select);
  return live.status === "loading" ? NONE : (live.data ?? NONE);
}
