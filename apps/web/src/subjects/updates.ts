import {
  CloseUpdateResponse,
  type Looking,
  SwitchLookResponse,
  type ThisBazhen,
  type Update,
  UpdatesFields,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader } from "./rows.ts";

export type { Looking, ThisBazhen, Update };

/** What the daemon's daily look for a newer Bazhen came to, and which one it is itself. */
export interface Updates {
  /** Whether it looks: `never`, whatever the switch says, where it runs in a checkout. */
  readonly looking: Looking;
  /** The newer version it knows of; none while it doesn't look. */
  readonly newer: Update | null;
  /** The Bazhen that runs; none where it can't tell where. */
  readonly this: ThisBazhen | null;
}

const VIEW = "updates";
const REF = viewRef(VIEW, {});

const fieldsOf = fieldsReader(VIEW, UpdatesFields);

const NOTHING: Updates = { looking: "never", newer: null, this: null };

/** What the daily look came to, rendering again as it changes. */
export function useUpdates(): Async<Updates> {
  const fields = fieldsOf(useStores());
  const select = useCallback((body: ViewBody): Updates => fields(body.fields) ?? NOTHING, [fields]);
  return useView(REF, select);
}

/** What the person sets of the look. Each rejects with a ProblemError. */
export interface UpdateActions {
  /** Has the daemon look once a day, or never. */
  readonly look: (on: boolean) => Promise<void>;
  /** Closes the line that says `version` is here, on every device. */
  readonly close: (version: string) => Promise<void>;
}

export function useUpdateActions(): UpdateActions {
  const { client } = useStores();
  return useMemo(
    () => ({
      look: async (on) => {
        await client.act("/v1/updates/look", { on }, client.newKey(), SwitchLookResponse);
      },
      close: async (version) => {
        await client.act("/v1/updates/close", { version }, client.newKey(), CloseUpdateResponse);
      },
    }),
    [client],
  );
}
