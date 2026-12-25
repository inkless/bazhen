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

/** The box the rail's lists are in, which tells them whether a pointer is over it, and its `ways`. */
export function RailLists({ ways = NO_WAYS, children }: { ways?: Ways; children?: ReactNode }) {
  const [pointed, setPointed] = useState(false);
  const lifting = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(lifting.current), []);
  const enter = () => {
    clearTimeout(lifting.current);
    setPointed(true);
  };
  const leave = (event: PointerEvent) => {
    clearTimeout(lifting.current);
    if (event.pointerType === "mouse") setPointed(false);
    else lifting.current = setTimeout(() => setPointed(false), CLICK_MS);
  };
  return (
    <div className="bz-shell-fleet" onPointerEnter={enter} onPointerLeave={leave}>
      <WaysContext value={ways}>
        <PointedContext value={pointed}>{children}</PointedContext>
      </WaysContext>
    </div>
  );
}
