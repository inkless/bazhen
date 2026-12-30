import {
  createContext,
  type PointerEvent,
  type ReactNode,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import "./rail-lists.css";

const PointedContext = createContext(false);

/** Whether a pointer is over the rail's lists, when a line that moves could be pressed by mistake. */
export const useRailPointed = () => useContext(PointedContext);

/** What the shell puts in the rail's first list. */
interface Ways {
  /** The buttons in its head, but for the one that starts an agent. */
  readonly keys?: ReactNode;
  /** The button in its head that starts an agent. */
  readonly start?: ReactNode;
  /** The button that starts a project's first agent, in the list's own place. */
  readonly startFirst?: ReactNode;
}

const NO_WAYS: Ways = {};

const WaysContext = createContext(NO_WAYS);

/** The shell's buttons in the head of the rail's first list; `isEmpty` where that draws `useStartFirst`'s. */
export function RailHead({ isEmpty = false }: { isEmpty?: boolean }) {
  const { keys, start } = useContext(WaysContext);
  const starting = isEmpty ? undefined : start;
  if (keys === undefined && starting === undefined) return null;
  return (
    <span className="bz-shell-rail-keys">
      {starting}
      {keys}
    </span>
  );
}

/** The button that starts an agent where the rail's first list has none. */
export const useStartFirst = () => useContext(WaysContext).startFirst;

/** How long after a finger lifts its click may still come. */
const CLICK_MS = 300;

/**
 * Whether `element` is in the box on the page. React also tells the box of a pointer over a dialog
 * opened from its lists, and not that it left as the dialog closes under it.
 */
const isOver = ({ currentTarget }: PointerEvent, element: EventTarget | null) =>
  element instanceof Node && currentTarget.contains(element);

/** The box the rail's lists are in, which tells them whether a pointer is over it, and its `ways`. */
export function RailLists({ ways = NO_WAYS, children }: { ways?: Ways; children?: ReactNode }) {
  const [pointed, setPointed] = useState(false);
  const lifting = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(lifting.current), []);
  useEffect(() => {
    if (!pointed) return undefined;
    // A pointer may rest over the lists for as long as another window is worked in.
    const left = () => {
      if (document.hasFocus()) return;
      clearTimeout(lifting.current);
      setPointed(false);
    };
    window.addEventListener("blur", left);
    return () => window.removeEventListener("blur", left);
  }, [pointed]);
  const enter = (event: PointerEvent) => {
    if (!isOver(event, event.target)) return;
    clearTimeout(lifting.current);
    setPointed(true);
  };
  /** In a window left behind, lines that move under a pointer at rest are no use of them. */
  const comeOver = (event: PointerEvent) => {
    if (document.hasFocus()) enter(event);
  };
  const leave = (event: PointerEvent) => {
    if (isOver(event, event.relatedTarget)) return;
    clearTimeout(lifting.current);
    if (event.pointerType === "mouse") setPointed(false);
    else lifting.current = setTimeout(() => setPointed(false), CLICK_MS);
  };
  return (
    <div
      className="bz-shell-fleet"
      onPointerOver={comeOver}
      onPointerMove={enter}
      onPointerDown={enter}
      onPointerOut={leave}
    >
      <WaysContext value={ways}>
        <PointedContext value={pointed}>{children}</PointedContext>
      </WaysContext>
    </div>
  );
}
