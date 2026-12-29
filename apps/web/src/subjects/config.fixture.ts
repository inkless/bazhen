import type { ViewBody } from "@bazhen/protocol/web";
import type { ConfigMistake } from "./config.ts";

/** The config view of a file whose mistakes are at `places`, whose settings `waiting` wait, or `unused` do nothing. */
export function configBody(
  places: readonly Pick<ConfigMistake, "line" | "setting">[],
  waiting: readonly string[] = [],
  fields: {
    unread?: boolean;
    mistakeCount?: number;
    waitingCount?: number;
  } = {},
  unused: readonly string[] = [],
): ViewBody {
  return {
    fields: {
      unread: false,
      mistakeCount: places.length,
      waitingCount: waiting.length,
      ...fields,
    },
    lists: {
      mistakes: places.map((place, at) => ({ id: String(at), ...place })),
      waiting: waiting.map((setting, at) => ({ id: String(at), setting })),
      unused: unused.map((id) => ({ id })),
    },
  };
}
