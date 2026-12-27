import { Button } from "@bazhen/web-ui/Button.tsx";
import { useEffect, useRef } from "react";
import type { Paged } from "../../subjects/paged.ts";

/** How far below what is in sight the end of a list is when the page after it is asked for. */
const AHEAD_PX = 900;

export type ListEndProps = {
  /** The list it ends, as far as it has been read. */
  list: Paged<unknown>;
  /** What couldn't be read, when it can't be: "the rest of the tasks". */
  rest: string;
  onMore: () => void;
};

/** The end of a list read a page at a time: asks for the next one as it comes near. */
export function ListEnd({ list: { next, more }, rest, onMore }: ListEndProps) {
  if (next === null || more === "reading") return null;
  // Gone while a page is read, so it is watched anew after one too short to move it away.
  if (more === "idle") return <Near onNear={onMore} />;
  return (
    <p role="alert">
      {`Couldn't read ${rest}: ${more.why} `}
      <Button variant="link" onPress={onMore}>
        Retry
      </Button>
    </p>
  );
}

function Near({ onNear }: { onNear: () => void }) {
  const mark = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (mark.current === null) return undefined;
    const near = new IntersectionObserver(
      (seen) => {
        if (seen.some(({ isIntersecting }) => isIntersecting)) onNear();
      },
      { root: mark.current.closest(".bz-scroll-pane"), rootMargin: `${AHEAD_PX}px 0px` },
    );
    near.observe(mark.current);
    return () => near.disconnect();
  }, [onNear]);
  return <div ref={mark} className="list-end" />;
}
