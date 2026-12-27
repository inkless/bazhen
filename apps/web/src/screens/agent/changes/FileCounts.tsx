import type { Counts } from "./files.ts";

/** Lines added and removed, as "+27 −5"; nothing for a side with none. */
export const FileCounts = ({ added, removed }: Pick<Counts, "added" | "removed">) => (
  <span className="changes-counts">
    {added > 0 && (
      <span className="changes-added">
        +{added.toLocaleString("en")}
        <span className="visually-hidden"> lines added</span>
      </span>
    )}{" "}
    {removed > 0 && (
      <span className="changes-removed">
        −{removed.toLocaleString("en")}
        <span className="visually-hidden"> lines removed</span>
      </span>
    )}
  </span>
);
