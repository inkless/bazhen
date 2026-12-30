import {
  Fragment,
  type RefObject,
  type SyntheticEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import {
  dropChartOver,
  isAnyOver,
  openChartOver,
  useChartOver,
  useGoTo,
  useIsAnyOver,
} from "../../shell/router.tsx";
import { type Route, pathOf } from "../../shell/routes.ts";
import { LargeChart } from "./charts/Chart.tsx";
import { isPicture } from "./files.ts";
import { startingAt } from "./framed.ts";
import { type Left, leavingFrom } from "./leaving.ts";
import type { Marks, Press } from "./marks.ts";
import {
  type InPage,
  type InPages,
  type Marked,
  addressOf,
  dataOf,
  filled,
  useLessMotion,
} from "./pictures.ts";
import { pressingIn } from "./pressing.ts";
import { NOTHING_SHOWN, type Shown, placesTo } from "./showing.ts";

export type FrameProps = {
  page: Marked;
  /** The file it is, which names it. */
  path: string;
  /** Its pictures, once all of them are read. */
  pictures: InPages | undefined;
  /** Whether the file at such a path is in the list beside the page. */
  isListed?: (path: string) => boolean;
  /** One of the app's marks in the page was pressed. */
  onPress?: (press: Press) => void;
  /** Presses on them aren't told any more: the page is to be marked anew. */
  onStuck?: () => void;
  /** What the page shows of the answers to it. */
  shown?: Shown;
};

const ALL_LISTED = () => true;
const NOTHING = () => undefined;

/**
 * Whether the browser puts a page of its own in a frame whose way it blocks. Only Chromium does, and
 * only it has this property, which `startingAt` draws such a page again by. Were it wrong, a click
 * would be waited for in vain and still go on, or the page be drawn again without its step undone.
 */
export const doesEmpty = () => CSS.supports("scroll-initial-target", "nearest");

/** What is drawn of the file at `path`, with its pictures in it, and what is said of the others. */
type Ready = {
  readonly path: string;
  readonly page: Marked;
  readonly html: string;
  readonly without: string | null;
};

/**
 * An HTML file in a frame closed off, its pictures that are files of the notebook written into it.
 * It is drawn once they are, so that it doesn't move under the reader, and what was drawn stands
 * meanwhile.
 */
export function Frame({
  page,
  path,
  pictures,
  isListed = ALL_LISTED,
  onPress = NOTHING,
  onStuck = NOTHING,
  shown = NOTHING_SHOWN,
}: FrameProps) {
  const [drawn, setDrawn] = useState<Ready | null>(null);
  const isStill = useLessMotion();
  const goTo = useGoTo();
  /** How often the browser emptied the frame. */
  const [emptied, setEmptied] = useState(0);
  /**
   * The address of the picture it was emptied for, or the name of the chart, whose address is another
   * each time the page is named anew. It is drawn again at that.
   */
  const [start, setStart] = useState<string | null>(null);
  const isOver = useIsAnyOver();
  /** It was drawn again while a picture or a chart stood over it, or is about to. */
  const [isUnder, setIsUnder] = useState(false);
  const follow = useCallback(
    (to: Route, left: Left) => {
      // One more click may come through before the picture stands over the page.
      if (!isAnyOver()) goTo(to, "into");
      const isLarge = to.name === "notebook-file" && isPicture(to.path);
      // A page that stays under a picture is drawn again only where the browser didn't bring it back.
      // Else it is for a link to the page itself. Another frame in place of one that still holds the
      // page has Safari's Back leave the app after a jump in it.
      if (left === "whole" || (isLarge && left === "back")) return;
      setStart(isLarge ? new URL(pathOf(to), window.location.origin).href : null);
      setIsUnder(isLarge);
      setEmptied((n) => n + 1);
    },
    [goTo],
  );
  const enlarge = useCallback((name: string, left: Left) => {
    if (!isAnyOver()) openChartOver(name);
    if (left !== "empty") return;
    setStart(name);
    setIsUnder(true);
    setEmptied((n) => n + 1);
  }, []);
  const over = useChartOver();
  const large = [...page.charts.values()].find(({ name }) => name === over);
  /** The page was made anew without the chart that was open over it. */
  const hasGone = over !== undefined && large === undefined && pictures !== undefined;
  useEffect(() => {
    if (hasGone) dropChartOver();
  }, [hasGone]);
  const drawAgain = useCallback(() => setEmptied((n) => n + 1), []);
  if (isUnder && !isOver) {
    setIsUnder(false);
    // The step that closed it led to one from before this frame, which knows none of the
    // frames of its marks: a step back after a press on one would fill nothing.
    if (drawn?.page.marks.ours.links.some((link) => link.frame !== null)) drawAgain();
  }
  const frame = useRef<HTMLIFrameElement>(null);
  const wasOver = useRef(isOver);
  useEffect(() => {
    const isClosed = wasOver.current && !isOver;
    wasOver.current = isOver;
    // What was clicked in it had the focus, which nothing outside can give back to that alone.
    if (isClosed) frame.current?.focus({ preventScroll: true });
  }, [isOver]);
  useEffect(() => {
    if (pictures === undefined) return undefined;
    let isGone = false;
    const run = async () => {
      const data = new Map<string, string>();
      const without: (InPage["is"] | undefined)[] = [];
      let areListed = true;
      for (const one of page.wanted.keys()) {
        const picture = pictures.get(one);
        const written = picture?.is === "shown" ? await dataOf(picture, isStill) : undefined;
        if (isGone) return;
        if (written !== undefined) data.set(one, written);
        else {
          without.push(picture?.is);
          areListed &&= isListed(one);
        }
      }
      for (const [address, { shown: chart }] of page.charts) {
        const written = await addressOf(chart.blob);
        if (isGone) return;
        if (written !== undefined) data.set(address, written);
      }
      setDrawn({ path, page, html: filled(page, data), without: missing(without, areListed) });
    };
    void run();
    return () => {
      isGone = true;
    };
  }, [page, path, pictures, isListed, isStill]);
  const hasNone = page.wanted.size === 0 && page.texts.length === 0;
  const ready =
    drawn?.path === path ? drawn : hasNone ? { page, html: page.html, without: null } : undefined;
  // What is answered goes by the page as it is now: one that still stands in its place shows no more.
  const isNow = ready?.page === page;
  const [last, setLast] = useState(shown);
  if (isNow && last !== shown) setLast(shown);
  if (ready === undefined) {
    const waits = page.texts.length > 0 ? "Drawing its charts…" : "Reading its pictures…";
    return <p className="reader-said reader-waits">{waits}</p>;
  }
  const { html, without } = ready;
  const startsAt = [...ready.page.charts].find(([, { name }]) => name === start)?.[0] ?? start;
  return (
    <>
      {without !== null && <p className="reader-said reader-waits">{without}</p>}
      {/* A frame given another page in place adds a step to the way back; a new one doesn't. */}
      <Fragment key={emptied}>
        <Closed
          key={html}
          frame={frame}
          html={startsAt === null ? html : startingAt(html, startsAt)}
          title={`${path}, as a page`}
          links={ready.page.links}
          marks={ready.page.marks}
          charts={ready.page.charts}
          shown={isNow ? shown : last}
          onFollow={follow}
          onPress={onPress}
          onChart={enlarge}
          onStuck={onStuck}
          onEmptied={drawAgain}
        />
      </Fragment>
      {large !== undefined && <LargeChart shown={large.shown} />}
    </>
  );
}

type ClosedProps = {
  frame: FrameRef;
  html: string;
  title: string;
  links: ReadonlyMap<string, Route>;
  marks: Marks;
  charts: Marked["charts"];
  shown: Shown;
  onFollow: (to: Route, left: Left) => void;
  onPress: (press: Press) => void;
  onChart: (name: string, left: Left) => void;
  onStuck: () => void;
  /** The browser emptied the frame for no click that is known of. */
  onEmptied: () => void;
};

/**
 * What the frame may do: open a site its page links to in a tab of its own, by a click, as nothing in
 * it runs. That tab is a page like any other, or most sites wouldn't work in it.
 */
const SANDBOX = "allow-popups allow-popups-to-escape-sandbox";

/**
 * A page in a frame that may do nothing but open a site. A click on a link to a file has the frame go
 * to an address of the app's, which `index.html`'s `frame-src 'none'` blocks: the browser tells the
 * app so, and `onFollow` takes the person there, or `onChart` shows them a chart large. A press on a mark
 * of the app's is told the same way, or where the browser would empty the page for it, by a frame of the
 * mark's own. Only an address the app gave a link of this page counts.
 */
function Closed({
  frame,
  html,
  title,
  links,
  marks,
  charts,
  shown,
  onFollow,
  onPress,
  onChart,
  onStuck,
  onEmptied,
}: ClosedProps) {
  const [leaving] = useState(() =>
    leavingFrom({ history: window.history, doesEmpty: doesEmpty(), onEmptied }),
  );
  // The page may be drawn again while a click is on its way, which goes on all the same.
  const latest = useRef({ onFollow, onPress, onChart, onStuck, onEmptied });
  useEffect(() => {
    latest.current = { onFollow, onPress, onChart, onStuck, onEmptied };
  }, [onFollow, onPress, onChart, onStuck, onEmptied]);
  useEffect(() => leaving.stop, [leaving]);
  useEffect(() => {
    const isEmpty = () => (frame.current?.contentWindow?.length ?? 0) === 0;
    const onBlocked = ({ blockedURI }: SecurityPolicyViolationEvent) => {
      const to = links.get(blockedURI);
      const press = marks.presses.get(blockedURI);
      const chart = charts.get(blockedURI);
      if (to !== undefined) leaving.leave((left) => latest.current.onFollow(to, left), isEmpty);
      else if (press !== undefined) {
        leaving.leave((left) => {
          latest.current.onPress(press);
          if (left === "empty") latest.current.onEmptied();
        }, isEmpty);
      } else if (chart !== undefined) {
        leaving.leave((left) => latest.current.onChart(chart.name, left), isEmpty);
      }
    };
    document.addEventListener("securitypolicyviolation", onBlocked);
    window.addEventListener("popstate", leaving.onMove);
    return () => {
      document.removeEventListener("securitypolicyviolation", onBlocked);
      window.removeEventListener("popstate", leaving.onMove);
    };
  }, [frame, links, marks, charts, leaving]);
  usePresses(frame, marks, latest);
  const showAgain = useShown(frame, marks, shown);
  /** The last frame in the page it shows, which another page has another one of. */
  const inside = useRef<Window | undefined | null>(null);
  const onLoad = ({ currentTarget }: SyntheticEvent<HTMLIFrameElement>) => {
    const page = currentTarget.contentWindow;
    if (!page) return;
    // `framed` has every page hold one frame, and what the browser puts in its place holds none.
    const isEmpty = page.length === 0;
    // A page that went to a place in itself says it was loaded, too.
    const now = isEmpty ? null : page[page.length - 1];
    if (!isEmpty && now === inside.current) return;
    inside.current = now;
    // That is grey with a sad face. Unlike hiding the frame, this leaves it the focus.
    currentTarget.style.opacity = isEmpty ? "0" : "";
    leaving.onLoad(isEmpty);
    if (!isEmpty) showAgain();
  };
  return (
    <iframe
      ref={frame}
      className="reader-frame"
      title={title}
      sandbox={SANDBOX}
      srcDoc={html}
      onLoad={onLoad}
    />
  );
}

type FrameRef = RefObject<HTMLIFrameElement | null>;

/** How often the frames of a page's marks are looked at, in milliseconds. */
const LOOKS_EACH_MS = 16;

/** What of the person's the browser counts as an act, and for how long at most. */
const ACTS = ["pointerdown", "pointerup", "keydown", "click"];
const ACTS_FOR_MS = 6000;

/** Tells of each press on a mark that has a frame of its own go somewhere. */
function usePresses(
  frame: FrameRef,
  { ours: { links }, presses }: Marks,
  latest: RefObject<Pick<ClosedProps, "onPress" | "onStuck">>,
) {
  useEffect(() => {
    if (!links.some((link) => link.frame !== null)) return undefined;
    /** When the person last acted in the app, outside the page. */
    let actedAt = Number.NEGATIVE_INFINITY;
    const onAct = () => {
      actedAt = performance.now();
    };
    const pressing = pressingIn({
      history: window.history,
      onPress: (at) => {
        const press = presses.get(links[at]?.href ?? "");
        if (press !== undefined) latest.current.onPress(press);
      },
      onStuck: () => latest.current.onStuck(),
      isActive: () => {
        // A screen reader may press without giving the page the focus. The browser counts that as an
        // act of the person's too, as it does one in the app, and nothing that Forward does.
        const isElsewhere = performance.now() - actedAt < ACTS_FOR_MS;
        const isIn = document.activeElement === frame.current;
        return isIn || (navigator.userActivation.isActive && !isElsewhere);
      },
    });
    for (const act of ACTS) window.addEventListener(act, onAct, true);
    const timer = setInterval(() => {
      const { current } = frame;
      const page = current?.contentWindow;
      // One more frame is at its end. A page that is loading, or was emptied itself, has fewer.
      if (!current || page?.length !== links.length + 1) return;
      const areEmpty = links.map((_, at) => page[at]?.length === 0);
      // As `onLoad` knows a page by.
      const inside = page[links.length];
      // No second press comes through before the step of the first is taken back.
      current.style.pointerEvents = areEmpty.includes(true) ? "none" : "";
      pressing.look(inside, areEmpty, performance.now());
    }, LOOKS_EACH_MS);
    return () => {
      clearInterval(timer);
      for (const act of ACTS) window.removeEventListener(act, onAct, true);
    };
  }, [frame, links, presses, latest]);
}

/** How long a page is left at one place before the next, so that the browser has drawn it there. */
const PLACE_MS = 40;

/**
 * Has the page show what is `shown`, and answers what has it show all of that again once the browser
 * loaded it anew. A frame closed off lets the app do only this: send it to a place in its page.
 */
function useShown(frame: FrameRef, marks: Marks, shown: Shown): () => void {
  const [loads, setLoads] = useState(0);
  const shows = useRef({ loads, shown: NOTHING_SHOWN });
  /** The person went there already, or did in the page before. */
  const went = useRef(shown.hand);
  const queue = useRef<string[]>([]);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    if (loads === 0) return;
    const isNew = shows.current.loads !== loads;
    if (isNew) queue.current = [];
    const was = isNew ? NOTHING_SHOWN : shows.current.shown;
    const { picks, hand } = shown;
    const isThere = hand === null || !hand.goes || (isNew && went.current === hand);
    const now = isThere && hand !== null ? { picks, hand: { ...hand, goes: false } } : shown;
    queue.current.push(...placesTo(was, now, marks));
    went.current = hand;
    shows.current = { loads, shown };
    const next = () => {
      timer.current = undefined;
      const page = frame.current?.contentWindow;
      const place = queue.current.shift();
      if (place === undefined || !page || page.length === 0) return;
      // In place, so that it adds no step to the way back.
      page.location.replace(`about:srcdoc#${place}`);
      timer.current = setTimeout(next, PLACE_MS);
    };
    if (timer.current === undefined) next();
  }, [frame, marks, shown, loads]);
  useEffect(() => () => clearTimeout(timer.current), []);
  return useCallback(() => setLoads((n) => n + 1), []);
}

/**
 * What is said of the pictures a page is without, each by why; the reason only if it is all's, and
 * where to find them only if all are in the list beside the page.
 */
function missing(why: readonly (InPage["is"] | undefined)[], areListed: boolean): string | null {
  if (why.length === 0) return null;
  const isSaid = why.every((is) => is === "too-large" || is === "damaged");
  const isOne = why.length === 1;
  const reason = isOne ? ": it is too large or damaged" : ": they are too large or damaged";
  const place = isOne ? " It is in the list of files." : " They are in the list of files.";
  const what = isOne ? "1 picture isn't shown" : `${why.length} pictures aren't shown`;
  return `${what}${isSaid ? reason : ""}.${areListed ? place : ""}`;
}
