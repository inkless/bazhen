import { createContext, useContext, type ReactNode } from "react";
import type { Scheme } from "../ui/token-sheet.ts";

/** The scheme a story is drawn in: its pane's on the index, its page's alone. */
export const SchemeContext = createContext<Scheme>("light");

export const useScheme = () => useContext(SchemeContext);

/** One labelled row of a story: what it shows, then the component in that state. */
export function Case({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="gallery-case">
      <span>{label}</span>
      {children}
    </div>
  );
}
