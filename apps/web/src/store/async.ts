import type { Problem } from "../client/problem.ts";

export type { FileContent, Schema } from "../client/http.ts";

/**
 * What every subject hook returns: one shape for loading, ready and failed. `stale` data was kept
 * from before the connection dropped, and shows under the offline banner.
 */
export type Async<T> =
  | { readonly status: "loading" }
  | { readonly status: "ready"; readonly data: T; readonly stale: boolean }
  | { readonly status: "error"; readonly error: Problem; readonly data?: T };
