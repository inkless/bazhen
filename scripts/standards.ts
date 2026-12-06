// The standards lists the TypeScript check reads, as the repository's standards/ holds them, read
// once on import. Kept apart from the parser (scripts/standards-lists.ts), so that what tests the
// parser loads no file.

import { readFileSync } from "node:fs";
import { STANDARDS_FILES, type StandardsLists, parseLists } from "./standards-lists.ts";

/**
 * The lists in the folder `dir`, each file of STANDARDS_FILES by its name. A file that isn't there
 * is missing, which parseLists refuses; any other failure to read one is thrown as it came.
 */
export function readLists(dir: URL): StandardsLists {
  return parseLists(
    Object.fromEntries(
      Object.keys(STANDARDS_FILES).map((file) => {
        let text: string | undefined;
        try {
          text = readFileSync(new URL(file, dir), "utf8");
        } catch (error) {
          if (!(error instanceof Error && "code" in error && error.code === "ENOENT")) throw error;
        }
        return [file, text];
      }),
    ),
  );
}

export const STANDARDS_LISTS: StandardsLists = readLists(new URL("../standards/", import.meta.url));
