import {
  type Answer,
  type Ask,
  MOST_PICTURE,
  MOST_TEXT,
  MOST_WORDS,
  READY,
} from "./drawing-says.ts";
import { isPlain } from "./plain.ts";
import { BROKEN, type Told } from "./relay.ts";

/** How long one chart may take, and its worker to start, which reads all of the library. */
const MOST_MS = 4_000;
const MOST_MS_TO_START = 10_000;
/** The most charts a page may have drawn, and after how long, in all, none is begun any more. */
const MOST_IN_PAGE = { charts: 50, ms: 10_000 };
/** The longest side of a picture. */
const LONGEST = 1_000_000;

/** A chart, as a page asks for it. */
export type Chart = Omit<Ask, "id">;

type Drawn = Extract<Answer, { is: "drawn" }>;
type Mistake = Extract<Answer, { is: "mistake" }>;

/**
 * What came of a chart. `stopped`: it took too long. `too-many`: the page has had its share.
 * `failed`: what came back isn't a chart's picture. `unavailable`: none can be drawn here.
 */
export type Outcome =
  | Omit<Drawn, "id">
  | Omit<Mistake, "id">
  | { readonly is: "too-large" | "stopped" | "too-many" | "failed" | "unavailable" };

/** The closed place, once it can be told something. */
export interface Place {
  readonly say: (told: Told) => void;
  /** Takes it away, with the worker in it, whatever that does. */
  readonly close: () => void;
}

/** What charts are drawn by. */
export interface Means {
  /** The library's own text. */
  readonly library: () => Promise<string>;
  readonly open: (heard: (said: unknown) => void) => Promise<Place>;
  readonly now: () => number;
  /** Calls `go` after `ms`, unless what it gives is called first. */
  readonly after: (ms: number, go: () => void) => () => void;
}

const isText = (value: unknown, most: number): value is string =>
  typeof value === "string" && value.length <= most;
const isSide = (value: unknown): value is number =>
  typeof value === "number" && value > 0 && value <= LONGEST;

/** `said` as an answer, each part of it checked, or null: whoever runs in the worker wrote it. */
function read(said: unknown): Outcome | null {
  const of = (name: string): unknown => Reflect.get(Object(said), name);
  const [is, message, line] = [of("is"), of("message"), of("line")];
  if (is === "too-large") return { is };
  if (is === "mistake") {
    const isLine = line === null || (Number.isInteger(line) && Number(line) > 0);
    if (!isText(message, MOST_WORDS) || !isLine) return null;
    return { is, message, line: line === null ? null : Number(line) };
  }
  const [light, dark, width, height] = [of("light"), of("dark"), of("width"), of("height")];
  const [kind, words, written] = [of("kind"), of("words"), of("written")];
  if (is !== "drawn" || typeof light !== "string" || typeof dark !== "string") return null;
  if (!isSide(width) || !isSide(height) || !isSide(written)) return null;
  if (!isText(kind, MOST_WORDS) || !isText(words, MOST_WORDS)) return null;
  if (Math.max(light.length, dark.length) > MOST_PICTURE) return { is: "too-large" };
  if (!isPlain(light) || !isPlain(dark)) return null;
  return { is, light, dark, width, height, written, kind, words };
}

/** What draws the charts of one page. */
export interface Drawer {
  /** Fetches the library ahead of the first chart, which then needn't, and says whether it came. */
  readonly load: () => Promise<boolean>;
  /** Draws it once its turn comes, unless `isFull` says then that the page has its share. */
  readonly draw: (chart: Chart, isFull?: () => boolean) => Promise<Outcome>;
  /** The page is gone: what isn't drawn yet never is. */
  readonly close: () => void;
}

const LATE = Symbol("late");

/**
 * Draws a page's charts one after another in a closed place of its own, which is taken away with the
 * page, and as soon as one takes too long or answers with anything but a chart's picture. The next is
 * drawn in a new one, and so is one that was asked for just as its place broke.
 */
export function openDrawer({ library, open, now, after }: Means): Drawer {
  let place: Place | null = null;
  let hears: ((said: unknown) => void) | null = null;
  let isGone = false;
  let canDraw = true;
  let count = 0;
  let last = 0;
  let spent = 0;
  let line: Promise<unknown> = Promise.resolve();

  const shut = () => {
    place?.close();
    place = null;
  };
  /** The next message, or `LATE` once `ms` have passed. */
  const next = (ms: number) =>
    new Promise<unknown>((done) => {
      const cancel = after(ms, () => hears?.(LATE));
      hears = (said) => {
        hears = null;
        cancel();
        done(said);
      };
    });
  // One that nothing waits for comes from a worker that has ended.
  const heard = (said: unknown) => (hears === null ? shut() : hears(said));

  /** The library's text, or null: the daemon is away, or has another build's by now. */
  const load = () => library().catch(() => null);
  /** The same, asked for ahead, until the first chart takes it: it is large. */
  let ahead: Promise<string | null> | null = null;

  async function start(text: string): Promise<Place | null> {
    const opened = await open(heard);
    place = opened;
    if (isGone) return null;
    const ready = next(MOST_MS_TO_START);
    opened.say({ library: text });
    return (await ready) === READY ? opened : null;
  }

  /** What comes of `chart` in `ready`, or null where its worker had ended before it answered. */
  async function drawIn(ready: Place, chart: Chart): Promise<Outcome | null> {
    last += 1;
    const answer = next(MOST_MS);
    ready.say({ ...chart, id: last });
    const said = await answer;
    if (said === BROKEN) return null;
    if (said === LATE) return { is: "stopped" };
    return read(said) ?? { is: "failed" };
  }

  async function drawNext(chart: Chart, isFull: () => boolean, isAgain = false): Promise<Outcome> {
    if (isGone || !canDraw) return { is: "unavailable" };
    if (spent >= MOST_IN_PAGE.ms || isFull()) return { is: "too-many" };
    const before = place;
    // A slow line isn't a chart's doing, so what it takes isn't counted.
    const text = before === null ? await (ahead ?? load()) : "";
    ahead = null;
    const began = now();
    const ready = before ?? (text === null || isGone ? null : await start(text));
    if (ready === null) {
      canDraw = false;
      shut();
      return { is: "unavailable" };
    }
    const outcome = await drawIn(ready, chart);
    spent += now() - began;
    if (outcome === null || outcome.is === "stopped" || outcome.is === "failed") shut();
    // It may be the chart before that broke its worker: this one is asked for once more, in a new place.
    if (outcome === null && before !== null && !isAgain) return drawNext(chart, isFull, true);
    return outcome ?? { is: "failed" };
  }

  return {
    load() {
      ahead ??= load();
      return ahead.then((text) => text !== null);
    },
    draw(chart, isFull = () => false) {
      if (chart.text.length > MOST_TEXT) return Promise.resolve({ is: "too-large" });
      count += 1;
      if (count > MOST_IN_PAGE.charts) return Promise.resolve({ is: "too-many" });
      const drawn = line.then(() => drawNext(chart, isFull));
      line = drawn;
      return drawn;
    },
    close() {
      isGone = true;
      shut();
      hears?.(BROKEN);
    },
  };
}
