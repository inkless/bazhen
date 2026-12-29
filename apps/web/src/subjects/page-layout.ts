import { useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";

export type { PageLayout } from "../store/page-layout.ts";

/** How a page of the Notebook is laid out in this window, and what changes it. */
export function usePageLayout() {
  const { pageLayout } = useStores();
  const layout = useSyncExternalStore(pageLayout.watch, pageLayout.current);
  return { ...pageLayout, ...layout };
}
