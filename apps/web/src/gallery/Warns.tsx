import { createElement } from "react";

/** The frame that isn't a story, so no index lists it: `?frame=warns`. */
export const WARNS = "warns";

/**
 * Draws a list whose items have no key, which React warns of on the console in its development
 * build alone. The gallery's tests open it to show that such a warning still fails a story.
 */
export function Warns() {
  return createElement(
    "ul",
    null,
    ["One", "Two"].map((name) => createElement("li", null, name)),
  );
}
