import { useCallback } from "react";
import { useNotebookPins } from "../subjects/notebook-pins.ts";
import { refusalOf } from "../subjects/refusal.ts";
import type { FolderFile } from "../subjects/task-files.ts";
import { failedFor, useToast } from "./toasts.tsx";

/** Pins a file, or unpins it, then has its list read again by `readAgain`; a failure is a toast. */
export function usePinFile(readAgain: () => void) {
  const pin = useNotebookPins();
  const { show } = useToast();
  return useCallback(
    ({ address, path }: FolderFile, pinned: boolean) => {
      pin(address, pinned).then(readAgain, (error: unknown) => {
        const detail = refusalOf(error).message;
        show(failedFor(pinned ? "Pin" : "Unpin", path), {
          failure: true,
          ...(detail !== undefined && { detail }),
        });
      });
    },
    [pin, readAgain, show],
  );
}
