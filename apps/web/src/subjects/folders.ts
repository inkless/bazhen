import { RecentFolder, type ViewBody } from "@bazhen/protocol/web";
import { useCallback } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { rowReader } from "./rows.ts";

const VIEW = "recent_folders";
const reader = rowReader(VIEW, RecentFolder);
const REF = viewRef(VIEW, {});

/** The folders the person last started an agent or opened a shell in, whole, the latest first. */
export function useRecentFolders(): Async<readonly RecentFolder[]> {
  const read = reader(useStores());
  const select = useCallback(
    (body: ViewBody) => (body.lists.folders ?? []).flatMap((raw) => read(raw) ?? []),
    [read],
  );
  return useView(REF, select);
}
