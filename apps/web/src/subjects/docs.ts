import { useUpdates } from "./updates.ts";

/**
 * Where the docs of the Bazhen of `version` are. One built between two releases has no tag, so its docs
 * are main's, and so are those of one whose version isn't known.
 */
export function docsOf(version: string | undefined): string {
  const at = version === undefined || version.endsWith("-dev") ? "main" : `v${version}`;
  return `https://github.com/inkless/bazhen/blob/${at}/docs`;
}

/** Where the docs of the Bazhen that runs are. */
export function useDocs(): string {
  const updates = useUpdates();
  return docsOf(updates.status === "ready" ? updates.data.this?.version : undefined);
}
