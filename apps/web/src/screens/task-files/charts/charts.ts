import type { Colours } from "@bazhen/protocol/web";
import { createContext, use, useLayoutEffect, useMemo, useState } from "react";
import { ColoursContext } from "../../../terminal/streams.ts";
import { type Drawer, type Means, type Outcome, openDrawer } from "./closed.ts";
import { type Looks, looksOf } from "./colours.ts";
import { LEAST_OF_ITS_SIZE } from "./drawing-says.ts";
import { pictureOf } from "./picture.ts";

type Drawn = Extract<Outcome, { is: "drawn" }>;

/** A chart's picture at an address of its own, which whoever asked for it frees. */
export type Shown = Pick<Drawn, "is" | "kind" | "words" | "written"> & {
  readonly url: string;
  readonly width: number;
  readonly height: number;
};

/** What a page shows of a chart: its picture, or why there is none. */
export type Seen = Shown | Exclude<Outcome, Drawn>;

/** What charts are drawn by; null where nothing draws them, as in most tests. */
export const MeansContext = createContext<Means | null>(null);

/** What draws the charts of one page. */
export interface Charts {
  /** Draws the chart `text` for a place `room` wide, after those asked for before it. */
  readonly ask: (text: string, room: number) => Promise<Seen>;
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

async function drawnBy(
  drawer: Drawer,
  looks: Looks | null,
  text: string,
  room: number,
): Promise<Seen> {
  if (looks === null) return { is: "unavailable" };
  const outcome = await drawer.draw({ text, light: looks.light, dark: looks.dark, room });
  if (outcome.is !== "drawn") return outcome;
  const { svg, width, height } = pictureOf(outcome, looks.grounds);
  const url = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
  const { is, kind, words, written } = outcome;
  return { is, kind, words, written, url, width, height };
}

function openCharts(means: Means, colours: Colours, onDrawn: () => void): Charts {
  let open: { readonly drawer: Drawer; readonly looks: Promise<Looks | null> } | null = null;
  let waiting = 0;
  const begin = () => ({
    drawer: openDrawer(means),
    // Null where the daemon is away, or has another build's by now.
    looks: looksOf(colours, matchMedia("(prefers-contrast: more)").matches).catch(() => null),
  });
  return {
    async ask(text, room) {
      open ??= begin();
      const { drawer, looks } = open;
      waiting += 1;
      const seen = await drawnBy(drawer, await looks, text, room);
      waiting -= 1;
      // Once the last picture is on the page, which whoever asked for it does first.
      if (waiting === 0) setTimeout(onDrawn, 0);
      return seen;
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
