import { useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";

export {
  LEAST_ANSWERS,
  LEAST_FILES,
  type ProjectView,
  type Shows,
} from "../store/notebook-view.ts";

/** How this device shows the Notebook, and what changes it. */
export function useNotebookView() {
  const { notebookView } = useStores();
  const { width, answersWidth } = useSyncExternalStore(notebookView.watch, notebookView.current);
  return { ...notebookView, width, answersWidth };
}
