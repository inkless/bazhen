import { Button } from "@bazhen/web-ui/Button.tsx";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import "./fold.css";

/**
 * A text that is shown from its start where it is long, until the person asks for all of it. A find
 * in the page, a key or a link that goes to what is hidden opens it there too.
 */
export function Fold({ children }: { children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const text = useRef<HTMLDivElement>(null);
  const [isLong, setLong] = useState(false);
  const [isOpen, setOpen] = useState(false);
  /** How far into the text the browser had gone as it opened. */
  const reached = useRef(0);
  const wasPressed = useRef(false);
  useLayoutEffect(() => {
    const element = box.current;
    if (element === null || text.current === null) return undefined;
    if (isOpen) {
      // The button that had focus is gone.
      if (wasPressed.current) element.focus({ preventScroll: true });
      // What was reached moved down as the text above it came to show.
      const pane = element.closest(".bz-scroll-pane");
      if (pane !== null) pane.scrollTop += reached.current;
      return undefined;
    }
    const measure = () => setLong(element.scrollHeight > element.clientHeight);
    measure();
    const resized = new ResizeObserver(measure);
    resized.observe(element);
    resized.observe(text.current);
    return () => resized.disconnect();
  }, [isOpen]);
  const isFolded = isLong && !isOpen;
  return (
    <>
      <div
        ref={box}
        className="task-fold"
        data-open={isOpen || undefined}
        data-folded={isFolded || undefined}
        tabIndex={-1}
        onScroll={({ currentTarget }) => {
          if (!isFolded || currentTarget.scrollTop === 0) return;
          reached.current = currentTarget.scrollTop;
          setOpen(true);
        }}
      >
        <div ref={text}>{children}</div>
      </div>
      {isFolded && (
        <Button
          variant="link"
          onPress={() => {
            wasPressed.current = true;
            setOpen(true);
          }}
        >
          Show all of it
        </Button>
      )}
    </>
  );
}
