// Whether a script was run directly rather than imported: `import.meta.main` where it is set, and
// where it isn't, the entry point compared with the module's own path.

import { realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

export function isMain(
  meta: { main?: boolean; url: string },
  entry: string | undefined = process.argv[1],
): boolean {
  return meta.main ?? (entry !== undefined && realpathSync(entry) === fileURLToPath(meta.url));
}
