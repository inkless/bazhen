import { type ReactNode, useCallback, useLayoutEffect, useRef, useState } from "react";
import { watchCut } from "../tasks/cut.ts";
import "./peek.css";

/** Whether any of the texts that tell `onCut` of themselves is cut. */
export function useCuts() {
  const [cuts, setCuts] = useState<Readonly<Record<string, boolean>>>({});
  const onCut = useCallback(
    (name: string, isCut: boolean) =>
      setCuts((was) => (was[name] === isCut ? was : { ...was, [name]: isCut })),
    [],
  );
  return { isCut: Object.values(cuts).includes(true), onCut };
}

export type PeekProps = {
  /** About how many lines of it are shown. */
  lines: 2 | 3;
  /** Which text it is, to `onCut`. */
  name: string;
  /** Told whether there is more of it than is shown; the same function at each draw. */
  onCut: (name: string, isCut: boolean) => void;
  children?: ReactNode;
};

/** The start of a text. What is below it shows only while focus is on a link there. */
export function Peek({ lines, name, onCut, children }: PeekProps) {
  const box = useRef<HTMLDivElement>(null);
  const text = useRef<HTMLDivElement>(null);
  const [isCut, setCut] = useState(false);
  useLayoutEffect(
    () =>
      box.current === null || text.current === null
        ? undefined
        : watchCut(box.current, text.current, (now) => {
            setCut(now);
            onCut(name, now);
          }),
    [name, onCut],
  );
  return (
    <div
      ref={box}
      className="agent-peek"
      data-lines={lines}
      data-cut={isCut || undefined}
      onBlur={({ currentTarget }) => {
        currentTarget.scrollTop = 0;
      }}
    >
      <div ref={text}>{children}</div>
    </div>
  );
}
