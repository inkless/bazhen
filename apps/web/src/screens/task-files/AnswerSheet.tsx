import { Button } from "@bazhen/web-ui/Button.tsx";
import { keepFieldShown } from "@bazhen/web-ui/show-field.ts";
import {
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
  createContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import {
  type Height,
  type Stops,
  LOW,
  afterHandle,
  isSheets,
  restsAt,
  stopsIn,
} from "./sheet-heights.ts";
import type { Hand } from "./showing.ts";

/** How high the sheet around it stands; null where there is none. */
export const HeightContext = createContext<Height | null>(null);

export type AnswerSheetProps = {
  /** The page and what is around it, which the sheet stands over. */
  room: RefObject<HTMLElement | null>;
  /** How far the person is, said at each of its heights. */
  count: string;
  /** What the button that opens it says. */
  opens: string;
  /** All is answered and not sent, so that its button leads to what sends it, in the full one. */
  isReady: boolean;
  /** The decision at hand: one pressed in the page brings the sheet up, one gone to shows the page. */
  hand: Hand | null;
  /** How much of the page's foot the sheet covers now, in px. */
  onCover: (px: number) => void;
  onKeyDownCapture?: (event: KeyboardEvent) => void;
  /** The decision at hand, which the half sheet shows. */
  middle: ReactNode;
  /** What more the full one shows, and what stays at its foot. */
  rest: ReactNode;
  foot: ReactNode;
};

/** What takes a finger's moves for its own, as text to select or a list to scroll sideways. */
const TAKES_MOVES = "textarea, input[type='text'], [role='listbox']";

/**
 * The answers over a page too narrow to have them beside it: a bar at its foot that a finger, or its
 * handle, brings up to the decision at hand, and to all of them. It isn't modal: the page is read, and
 * pressed, above it. It follows the finger by its own hand, as a page that scrolls to slide it has
 * Safari on a phone lose the finger.
 */
export function AnswerSheet({
  room,
  count,
  opens,
  isReady,
  hand,
  onCover,
  onKeyDownCapture,
  middle,
  rest,
  foot,
}: AnswerSheetProps) {
  const sheet = useRef<HTMLElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const top = useRef<HTMLDivElement>(null);
  const [measured, setStops] = useState<Stops | null>(null);
  const stops = measured ?? stopsIn(0, 0);
  const [height, setHeight] = useState<Height>("low");
  useLayoutEffect(() => {
    const [around, inside] = [room.current, top.current];
    if (around === null || inside === null) return undefined;
    const measure = () => setStops(stopsIn(around.clientHeight, inside.offsetHeight));
    measure();
    const observer = new ResizeObserver(measure);
    // What the sheet covers is the room's padding: its content may be 0 high and stay so.
    observer.observe(around, { box: "border-box" });
    observer.observe(inside);
    return () => observer.disconnect();
  }, [room]);
  const goTo = (to: Height) => {
    if (to !== "full" && list.current !== null) {
      list.current.scrollTop = 0;
      // Its keyboard goes with it, and the next tap on it brings both back.
      list.current.querySelector<HTMLElement>("textarea:focus")?.blur();
    }
    setHeight(to);
  };
  const [had, setHad] = useState(hand);
  if (had !== hand) {
    setHad(hand);
    if (hand !== null && !hand.goes && height === "low") setHeight("half");
    if (hand?.goes === true && height === "full") setHeight("half");
  }
  // The full one covers all of it, and the page doesn't move for that.
  const covers = height === "low" ? LOW : stops.block - stops.down.half;
  useLayoutEffect(() => {
    onCover(covers);
    return () => onCover(0);
  }, [covers, onCover]);
  useEffect(() => {
    if (list.current !== null) return keepFieldShown(list.current.parentElement ?? list.current);
    return undefined;
  }, []);
  const held = useHeld(sheet, list, { height, stops, onRest: goTo });
  return (
    <HeightContext value={height}>
      <div className="answers-over">
        <section
          ref={sheet}
          className="answers-sheet"
          aria-label="Your answers"
          data-at={height}
          data-held={held === null ? undefined : ""}
          style={{
            blockSize: stops.block,
            translate: `0 ${held ?? stops.down[height]}px`,
            // Else it would slide to its place from the top as the page opens.
            display: measured === null ? "none" : undefined,
          }}
          onKeyDownCapture={onKeyDownCapture}
          onKeyDown={(event) => {
            if (event.key === "Escape") goTo("low");
          }}
        >
          <button
            type="button"
            className="answers-handle"
            aria-expanded={height !== "low"}
            aria-label={height === "full" ? "Back to the page" : "More of your answers"}
            onClick={() => goTo(afterHandle(height))}
          />
          <div className="answers-low">
            <span className="answers-count" role="status">
              {count}
            </span>
            {isReady && height !== "full" ? (
              <Button variant="primary" onPress={() => goTo("full")}>
                Review and send
              </Button>
            ) : height === "low" ? (
              <Button variant="primary" onPress={() => goTo("half")}>
                {opens}
              </Button>
            ) : (
              <Button onPress={() => goTo("low")}>Close</Button>
            )}
          </div>
          <div
            ref={list}
            className="answers-list"
            onFocus={({ target }) => {
              if (target.matches("textarea")) setHeight("full");
            }}
          >
            <div ref={top} className="answers-middle" inert={height === "low"}>
              {middle}
            </div>
            <div className="answers-rest" inert={height !== "full"}>
              {rest}
            </div>
          </div>
          <div className="answers-foot" inert={height !== "full"}>
            {foot}
          </div>
        </section>
      </div>
    </HeightContext>
  );
}

/** A finger on the sheet: where it came down, and where it was last, in px and milliseconds. */
interface Finger {
  readonly x: number;
  readonly y: number;
  /** Whether it moves the sheet, once it moved. */
  readonly isOurs: boolean | null;
  readonly lastY: number;
  readonly lastAt: number;
  /** In px a millisecond. */
  readonly speed: number;
}

type Holding = {
  readonly height: Height;
  readonly stops: Stops;
  readonly onRest: (height: Height) => void;
};

/** How far down a finger has the `sheet`, whose `list` may scroll, while one moves it, else null. */
function useHeld(
  sheet: RefObject<HTMLElement | null>,
  list: RefObject<HTMLElement | null>,
  holding: Holding,
): number | null {
  const [held, setHeld] = useState<number | null>(null);
  const latest = useRef(holding);
  useEffect(() => {
    latest.current = holding;
  });
  useEffect(() => {
    const element = sheet.current;
    if (element === null) return undefined;
    let finger: Finger | null = null;
    const within = ({ stops }: Holding, down: number) =>
      Math.max(0, Math.min(stops.down.low, down));
    const onStart = ({ touches, timeStamp }: TouchEvent) => {
      const [touch] = touches;
      finger =
        touch === undefined || touches.length > 1
          ? null
          : {
              x: touch.clientX,
              y: touch.clientY,
              isOurs: null,
              lastY: touch.clientY,
              lastAt: timeStamp,
              speed: 0,
            };
    };
    const onMove = (event: TouchEvent) => {
      const [touch] = event.touches;
      if (finger === null || touch === undefined) return;
      const { height, stops } = latest.current;
      const move = { right: touch.clientX - finger.x, down: touch.clientY - finger.y };
      let { isOurs } = finger;
      if (isOurs === null) {
        if (move.right === 0 && move.down === 0) return;
        const { target } = event;
        const on = target instanceof Element ? target : null;
        const isInList = list.current?.contains(on) === true;
        const scrolled = isInList ? (list.current?.scrollTop ?? 0) : null;
        isOurs = on?.closest(TAKES_MOVES) == null && isSheets(move, { height, scrolled });
      }
      const took = Math.max(1, event.timeStamp - finger.lastAt);
      const speed = (touch.clientY - finger.lastY) / took;
      finger = { ...finger, isOurs, lastY: touch.clientY, lastAt: event.timeStamp, speed };
      if (!isOurs) return;
      event.preventDefault();
      setHeld(within(latest.current, stops.down[height] + move.down));
    };
    const onEnd = () => {
      if (finger?.isOurs === true) {
        const { height, stops, onRest } = latest.current;
        const down = within(latest.current, stops.down[height] + finger.lastY - finger.y);
        onRest(restsAt(stops, down, finger.speed));
      }
      finger = null;
      setHeld(null);
    };
    element.addEventListener("touchstart", onStart, { passive: true });
    // React's own listener can't stop the browser from scrolling.
    element.addEventListener("touchmove", onMove, { passive: false });
    element.addEventListener("touchend", onEnd);
    element.addEventListener("touchcancel", onEnd);
    return () => {
      element.removeEventListener("touchstart", onStart);
      element.removeEventListener("touchmove", onMove);
      element.removeEventListener("touchend", onEnd);
      element.removeEventListener("touchcancel", onEnd);
    };
  }, [sheet, list]);
  return held;
}
