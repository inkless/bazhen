import { createContext, useContext, type ComponentType, type ReactNode } from "react";
import type { Scheme } from "./token-sheet.ts";
import "./story-kit.css";

/**
 * A story file's default export, in the Component Story Format's shape. `component` is the
 * component the file covers; it is left out only by a story of no component, such as the colour
 * tokens.
 */
export interface StoryMeta {
  readonly title: string;
  readonly component?: ComponentType<never>;
}

/** The scheme a story is drawn in: its pane's on the index, its page's alone. */
export const SchemeContext = createContext<Scheme>("light");

export const useScheme = () => useContext(SchemeContext);

/** One labelled row of a story: what it shows, then the component in that state. */
export function Case({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="story-case">
      <span>{label}</span>
      {children}
    </div>
  );
}
