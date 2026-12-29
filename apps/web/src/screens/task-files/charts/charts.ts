import type { Colours } from "@bazhen/protocol/web";
import { createContext, use, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ColoursContext } from "../../../terminal/streams.ts";
import { type Drawer, type Means, type Outcome, openDrawer } from "./closed.ts";
import { type Looks, looksOf } from "./colours.ts";
import { LEAST_OF_ITS_SIZE } from "./drawing-says.ts";
import { pictureOf } from "./picture.ts";

type Drawn = Extract<Outcome, { is: "drawn" }>;

/** A chart's picture at an address of its own. */
export type Shown = Pick<Drawn, "is" | "kind" | "words" | "written"> & {
  readonly url: string;
  readonly blob: Blob;
  readonly width: number;
  readonly height: number;
  /** Lets go of it, which whoever asked for it does once: it takes up memory until then. */
  readonly free: () => void;
};

/** The other charts of its page took all the time there is. */
const LATE = { is: "late" } as const;

/** What a page shows of a chart: its picture, or why there is none. */
export type Seen = Shown | Exclude<Outcome, Drawn> | typeof LATE;

/** What charts are drawn by; null where nothing draws them, as in most tests. */
export const MeansContext = createContext<Means | null>(null);

/** What draws the charts of one page. */
export interface Charts {
  /**
   * Draws the chart `text` for a place `room` wide, after those asked for before it. `instead` is the
   * picture it is to take the place of, if there is one.
   */
  readonly ask: (text: string, room: number, instead?: Shown | null) => Promise<Seen>;
  /** Fetches what draws them, ahead of the first, and says whether it came. */
  readonly load: () => Promise<boolean>;
  readonly close: () => void;
}

/** The charts of the page around, or null, where a chart is only its text. */
export const ChartsContext = createContext<Charts | null>(null);

const isTooWide = (width: number, room: number) => width * LEAST_OF_ITS_SIZE > room;

/** A chart that can't be arranged to fit its place is still shown whole there down to this much of its size. */
const LEAST_WHOLE = 0.5;

/**
 * The least a chart `width` wide is shown at, as a length of CSS: as wide as its place, down to half its
 * size. In a place narrower still it is 60% of it, and scrolls: what is missing there, however little,
 * counts a thousandfold.
 */
export const leastSize = (width: number): string =>
  `min(${width * LEAST_OF_ITS_SIZE}px, 100% + max(0px, ${width * LEAST_WHOLE}px - 100%) * 1000)`;

/** Whether a chart drawn for a place `asked` wide would be drawn otherwise for one `room` wide. */
export function isDrawnOtherwise(
  { width, written }: Pick<Shown, "width" | "written">,
  asked: number,
  room: number,
): boolean {
  const wasArranged = isTooWide(written, asked);
  if (wasArranged !== isTooWide(written, room)) return true;
  return wasArranged && room < asked && isTooWide(width, room);
}

/**
 * The most bytes of its charts' pictures that a page holds at one time, as a browser needs many times
 * that to show them. It is 9 of the largest, or 50 of about 55 lines each.
 */
const MOST_HELD = 3_000_000;

/** The pictures a page holds. */
function holding() {
  const sizes = new Map<Blob, number>();
  let isFull = false;
  /** Holds one more, in place of `instead` if there is one, and gives what frees it, or null where that is too much. */
  const hold = (blob: Blob, instead: Blob | undefined): (() => void) | null => {
    const { size } = blob;
    let bytes = size;
    for (const [one, its] of sizes) if (one !== instead) bytes += its;
    isFull ||= bytes > MOST_HELD;
    if (bytes > MOST_HELD) return null;
    sizes.set(blob, size);
    return () => sizes.delete(blob);
  };
  /** Whether one was too much, after which only one in place of another is drawn. */
  return { hold, isFull: () => isFull };
}

async function drawnBy(
  drawer: Drawer,
  looks: Looks | null,
  { hold, isFull }: ReturnType<typeof holding>,
  ...[text, room, instead]: Parameters<Charts["ask"]>
): Promise<Seen> {
  if (looks === null) return { is: "unavailable" };
  const outcome = await drawer.draw(
    { text, light: looks.light, dark: looks.dark, room },
    () => !instead && isFull(),
  );
  if (outcome.is !== "drawn") return outcome;
  const { svg, width, height } = pictureOf(outcome, looks.grounds);
  const blob = new Blob([svg], { type: "image/svg+xml" });
  const letGo = hold(blob, instead?.blob);
  if (letGo === null) return { is: "too-many" };
  const url = URL.createObjectURL(blob);
  const free = () => {
    letGo();
    URL.revokeObjectURL(url);
  };
  const { is, kind, words, written } = outcome;
  return { is, kind, words, written, url, blob, width, height, free };
}

function openCharts(means: Means, colours: Colours, onDrawn: () => void): Charts {
  let open: { readonly drawer: Drawer; readonly looks: Promise<Looks | null> } | null = null;
  let waiting = 0;
  const held = holding();
  const begin = () => ({
    drawer: openDrawer(means),
    // Null where the daemon is away, or has another build's by now.
    looks: looksOf(colours, matchMedia("(prefers-contrast: more)").matches).catch(() => null),
  });
  return {
    async ask(...asked) {
      open ??= begin();
      const { drawer, looks } = open;
      waiting += 1;
      const seen = await drawnBy(drawer, await looks, held, ...asked);
      waiting -= 1;
      // Once the last picture is on the page, which whoever asked for it does first.
      if (waiting === 0) setTimeout(onDrawn, 0);
      return seen;
    },
    load() {
      open ??= begin();
      return open.drawer.load();
    },
    close() {
      open?.drawer.close();
      open = null;
    },
  };
}

/**
 * What draws the charts of `page`, for `ChartsContext`, in a closed place that goes with it, and
 * whether all it was asked for are drawn. Another page, or other colours, have one of their own.
 */
export function useCharts(page: unknown): {
  readonly charts: Charts | null;
  readonly areDrawn: boolean;
} {
  const means = use(MeansContext);
  const colours = use(ColoursContext);
  const [drawnOf, setDrawnOf] = useState<unknown>(null);
  const of = useMemo(() => ({ page, colours }), [page, colours]);
  const charts = useMemo(
    () => (means === null ? null : openCharts(means, of.colours, () => setDrawnOf(of))),
    [means, of],
  );
  useLayoutEffect(() => () => charts?.close(), [charts]);
  return { charts, areDrawn: charts === null || drawnOf === of };
}

/** How long one waits for all its charts together: what isn't drawn by then stays its text. */
const MOST_MS = 5_000;

/**
 * What is seen of each of the charts `texts` of a web page, once all are drawn or their time is up, or
 * undefined until then. Where the time went by before the library came, they are drawn when it has.
 * They are drawn once, for a place as wide as `roomOf` says: a page drawn again for another width
 * would lose its place. Where nothing draws charts there are none.
 */
export function useAllDrawn(
  texts: readonly string[],
  roomOf: () => number,
): readonly Seen[] | undefined {
  // The same while they say the same, though the page around them is made anew.
  const key = JSON.stringify(texts);
  const means = use(MeansContext);
  const { charts } = useCharts(key);
  const [drawn, setDrawn] = useState<{ of: Charts; seen: readonly Seen[] } | null>(null);
  const latest = useRef(roomOf);
  useLayoutEffect(() => {
    latest.current = roomOf;
  });
  // Gone at once with `charts`, or it would ask those for one more, in a new place that nobody closes.
  useLayoutEffect(() => {
    if (charts === null || means === null) return undefined;
    let isGone = false;
    let stop = () => {};
    const seen: Seen[] = [];
    const run = async (): Promise<void> => {
      const room = latest.current();
      const all: string[] = JSON.parse(key);
      if (all.length === 0) return;
      let isLate = false;
      let isLoaded = false;
      const late = new Promise<typeof LATE>((done) => {
        stop = means.after(MOST_MS, () => {
          isLate = true;
          done(LATE);
          // With the one that is being drawn, whatever that does.
          if (isLoaded) charts.close();
        });
      });
      const loaded = charts.load();
      if ((await Promise.race([loaded, late])) === LATE) {
        // A slow line isn't the charts' doing: the page stands without them, and is drawn once more
        // when they can be drawn.
        setDrawn({ of: charts, seen: all.map(() => LATE) });
        if ((await loaded) && !isGone) await run();
        return;
      }
      if (isGone) return;
      isLoaded = true;
      for (const text of all) {
        const asked = isLate ? late : charts.ask(text, room);
        const got = await Promise.race([asked, late]);
        if (isGone) {
          freed(got);
          return;
        }
        seen.push(got);
      }
      stop();
      setDrawn({ of: charts, seen });
    };
    void run();
    return () => {
      isGone = true;
      stop();
      for (const one of seen) freed(one);
    };
  }, [charts, means, key]);
  if (charts === null || texts.length === 0) return NONE;
  return drawn?.of === charts ? drawn.seen : undefined;
}

const NONE: readonly Seen[] = [];

/** Lets go of what is seen of a chart that no page shows. */
function freed(seen: Seen): void {
  if (seen.is === "drawn") seen.free();
}
