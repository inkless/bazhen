import type { ViewBody } from "@bazhen/protocol/web";
import type { ConfigMistake } from "./config.ts";

/** The config view of a file whose mistakes are at `places`, or whose settings `waiting` wait. */
export function configBody(
  places: readonly Pick<ConfigMistake, "line" | "setting">[],
  waiting: readonly string[] = [],
  fields: {
    mayReload?: boolean;
    unread?: boolean;
    mistakeCount?: number;
    waitingCount?: number;
  } = {},
): ViewBody {
  return {
    fields: {
      mayReload: true,
      unread: false,
      mistakeCount: places.length,
      waitingCount: waiting.length,
      ...fields,
    },
    lists: {
      mistakes: places.map((place, at) => ({ id: String(at), ...place })),
      waiting: waiting.map((setting, at) => ({ id: String(at), setting })),
    },
  };
}
