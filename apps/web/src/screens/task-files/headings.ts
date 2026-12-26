import { useCallback, useId } from "react";

/** The ids of a drawn text's headings, which no other text on the page has, and the way to one. */
export function useHeadings() {
  const id = useId();
  const idOf = useCallback((slug: string) => `${id}-${slug}`, [id]);
  const goTo = useCallback(
    (slug: string) => {
      const heading = document.getElementById(idOf(slug));
      heading?.focus({ preventScroll: true });
      heading?.scrollIntoView();
    },
    [idOf],
  );
  return { idOf, goTo };
}
