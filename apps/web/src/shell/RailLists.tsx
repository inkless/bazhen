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

const HeadContext = createContext<ReactNode>(null);

/** What the shell puts in the head of the rail's first list, beside that list's own actions. */
export const useRailHead = () => useContext(HeadContext);

/** How long after a finger lifts its click may still come. */
const CLICK_MS = 300;

/** The box the rail's lists are in, which tells them whether a pointer is over it, and `head`. */
export function RailLists({ head, children }: { head?: ReactNode; children?: ReactNode }) {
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
      <HeadContext value={head}>
        <PointedContext value={pointed}>{children}</PointedContext>
      </HeadContext>
    </div>
  );
}
