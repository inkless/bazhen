import { PinNotebookResponse } from "@bazhen/protocol/web";
import { useCallback } from "react";
import { useStores } from "../store/hooks.ts";

/** Pins the file at an address of the notebook, or unpins it, on every device; rejects where it couldn't. */
export function useNotebookPins(): (address: string, pinned: boolean) => Promise<unknown> {
  const { client } = useStores();
  return useCallback(
    (address, pinned) =>
      client.act("/v1/notebook-pins", { address, pinned }, client.newKey(), PinNotebookResponse),
    [client],
  );
}
