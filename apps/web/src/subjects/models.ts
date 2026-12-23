import { type HarnessId, type HarnessModel, HarnessModelsResponse } from "@bazhen/protocol/web";
import { useEffect, useState } from "react";
import { useStores } from "../store/hooks.ts";

/** The models a harness offers now, or why it can't be asked. */
export type OfferedModels =
  | { readonly status: "reading" }
  | { readonly status: "ready"; readonly models: readonly HarnessModel[] }
  | { readonly status: "failed"; readonly error: unknown };

/**
 * The models `harness` offers, asked of it as this is first drawn and on each change of harness.
 * The daemon asks the harness itself each time, which can take seconds.
 */
export function useModels(harness: HarnessId): OfferedModels {
  const { client } = useStores();
  const [answer, setAnswer] = useState<{ of: HarnessId; found: OfferedModels } | null>(null);
  useEffect(() => {
    let current = true;
    const land = (found: OfferedModels) => {
      if (current) setAnswer({ of: harness, found });
    };
    client.get(`/v1/harnesses/${harness}/models`, HarnessModelsResponse).then(
      ({ models }) => land({ status: "ready", models }),
      (error: unknown) => land({ status: "failed", error }),
    );
    return () => {
      current = false;
    };
  }, [client, harness]);
  return answer?.of === harness ? answer.found : { status: "reading" };
}
