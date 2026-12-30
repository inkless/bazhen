import type { PageDecision } from "@bazhen/protocol/web";
import { type Token, walkTokens } from "marked";
import {
  createContext,
  useEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { type FolderFile, useAskingAgain, useReadFile } from "../../subjects/task-files.ts";
import type { Destination } from "../../shell/addresses.ts";
import { type Route, pathOf } from "../../shell/routes.ts";
import { LONGEST_LINK, pathFrom } from "./files.ts";
import type { Seen, Shown } from "./charts/charts.ts";
import { type ChartInPage, chartsIn } from "./charts/in-page.ts";
import { nameOf, whyOf, wordsOf } from "./charts/said.ts";
import { framed } from "./framed.ts";
import { type Marks, marksOf } from "./marks.ts";
import { type Page, withCharacters } from "./page.ts";

/**
 * The most pixels a picture may have, which lets a photo of 48 megapixels through: a file of a few
 * hundred kilobytes can be drawn as hundreds of millions.
 */
const MOST_PIXELS = 50_000_000;

/** The most pixels of a canvas on an iPhone before iOS 18: a larger one stays blank, with no error. */
const MOST_CANVAS_PIXELS = 4096 * 4096;

/** The most pictures one page shows, and the most bytes and pixels they may come to. */
const MOST_IN_PAGE = { pictures: 50, bytes: 20 * 1024 * 1024, pixels: 100_000_000 };

const onMotion = (changed: () => void) => {
  const query = matchMedia("(prefers-reduced-motion: reduce)");
  query.addEventListener("change", changed);
  return () => query.removeEventListener("change", changed);
};

/** Whether the person asked for less motion. */
export const useLessMotion = (): boolean =>
  useSyncExternalStore(onMotion, () => matchMedia("(prefers-reduced-motion: reduce)").matches);

/** A picture the browser has read, which it draws only once it is on the page. */
export type Opened = { readonly url: string; readonly image: HTMLImageElement };

/**
 * Has the browser read the picture `blob` is, and tells `done` of it, or that it is damaged or has
 * too many pixels to draw. What it gives frees it, and ends the reading if it goes on.
 */
export function openPicture(
  blob: Blob,
  done: (opened: Opened | "damaged" | "too-many") => void,
): () => void {
  const gone = new AbortController();
  const { signal } = gone;
  const url = URL.createObjectURL(blob);
  const image = new Image();
  const onLoad = () => {
    const pixels = image.naturalWidth * image.naturalHeight;
    done(pixels > MOST_PIXELS ? "too-many" : { url, image });
  };
  image.addEventListener("load", onLoad, { signal });
  image.addEventListener("error", () => done("damaged"), { signal });
  image.src = url;
  return () => {
    gone.abort();
    // One still loading would report its address gone, on the console.
    if (!image.complete) image.removeAttribute("src");
    URL.revokeObjectURL(url);
  };
}

/** Whether a picture of `type` may be an animated one. */
export const canMove = (type: string): boolean => type !== "image/jpeg";

/** The size `image` is drawn at on a canvas: its own, or smaller where that is too many pixels. */
export function canvasSize({ naturalWidth, naturalHeight }: HTMLImageElement) {
  const scale = Math.min(1, Math.sqrt(MOST_CANVAS_PIXELS / (naturalWidth * naturalHeight)));
  return {
    width: Math.max(1, Math.floor(naturalWidth * scale)),
    height: Math.max(1, Math.floor(naturalHeight * scale)),
  };
}

/** A picture of a page, or why it isn't shown there. */
export type InPage =
  | (Opened & { readonly is: "shown"; readonly blob: Blob })
  | { readonly is: "too-large" | "damaged" | "not-picture" | "unread" | "elsewhere" };

/** The pictures of a page by their paths; one that is still being read isn't among them. */
export type InPages = ReadonlyMap<string, InPage>;

/** The pictures of the page that is drawn. */
export const PicturesContext = createContext<InPages>(new Map());

type Holding = { readonly key: string; readonly got: Promise<InPage>; readonly free: () => void };

/** Opens `file` as a picture, and keeps in memory only one that can be shown. */
function hold(file: FolderFile, key: string, read: ReturnType<typeof useReadFile>): Holding {
  const gone = new AbortController();
  let close: (() => void) | undefined;
  const open = async (): Promise<InPage> => {
    try {
      const content = await read(file, gone.signal);
      if (content.is === "too-large") return { is: "too-large" };
      if (content.is !== "picture") return { is: "not-picture" };
      gone.signal.throwIfAborted();
      const { blob } = content;
      const opened = await new Promise<Opened | "damaged" | "too-many">((done) => {
        close = openPicture(blob, done);
      });
      if (typeof opened !== "string") return { is: "shown", blob, ...opened };
      close?.();
      return { is: opened === "damaged" ? "damaged" : "too-large" };
    } catch {
      return { is: "unread" };
    }
  };
  const free = () => {
    gone.abort();
    close?.();
  };
  return { key, got: open(), free };
}

const NONE: InPages = new Map();

/**
 * The pictures at `wanted`, each by its path and how often it counts, in the page's order, and
 * whether all are read. One that isn't of `files` is elsewhere, and isn't read, once `areListed`:
 * until then more of `files` may come. They are shown until one of the page's limits is met, and
 * none after. One written to again is read again, and what was read stands meanwhile; one that can't
 * be read is asked for again every so often.
 */
export function usePictures(
  files: readonly FolderFile[],
  wanted: ReadonlyMap<string, number>,
  areListed = true,
): { readonly pictures: InPages; readonly areRead: boolean } {
  const read = useReadFile();
  const holdings = useRef(new Map<string, Holding>());
  /** Those no longer wanted, which may still be on the page until a reading ends. */
  const retired = useRef(new Set<Holding>());
  const [held, setHeld] = useState<{ key: string; pictures: InPages }>({ key: "", pictures: NONE });
  const [round, askAgain] = useReducer((n: number) => n + 1, 0);
  const asked = useMemo(() => {
    const byPath = new Map(files.map((file) => [file.path, file]));
    return [...wanted].flatMap(([path, times]) => {
      const file = byPath.get(path);
      return file === undefined ? [] : [{ file, times, key: keyOf(file) }];
    });
  }, [files, wanted]);
  const key = JSON.stringify([round, ...asked.map((one) => [one.key, one.times])]);
  const latest = useRef(asked);
  useEffect(() => {
    latest.current = asked;
  }, [asked]);
  useEffect(() => {
    let isGone = false;
    const run = async () => {
      const now = latest.current;
      const paths = new Set(now.map(({ file }) => file.path));
      const found = new Map<string, InPage>();
      for (const [path, holding] of holdings.current) {
        if (paths.has(path)) continue;
        holdings.current.delete(path);
        retired.current.add(holding);
      }
      let count = 0;
      let bytes = 0;
      let pixels = 0;
      let isFull = false;
      for (const { file, times, key: fileKey } of now) {
        count += times;
        isFull ||= count > MOST_IN_PAGE.pictures || bytes + file.bytes * times > MOST_IN_PAGE.bytes;
        if (isFull) {
          found.set(file.path, { is: "too-large" });
          continue;
        }
        let holding = holdings.current.get(file.path);
        if (holding?.key !== fileKey) {
          if (holding !== undefined) retired.current.add(holding);
          holding = hold(file, fileKey, read);
          holdings.current.set(file.path, holding);
        }
        const got = await holding.got;
        if (isGone) return;
        if (got.is === "unread") holdings.current.delete(file.path);
        if (got.is === "shown") {
          bytes += got.blob.size * times;
          pixels += got.image.naturalWidth * got.image.naturalHeight * times;
          isFull = bytes > MOST_IN_PAGE.bytes || pixels > MOST_IN_PAGE.pixels;
        }
        found.set(file.path, isFull ? { is: "too-large" } : got);
        const soFar = new Map(found);
        setHeld((last) => ({ key: last.key, pictures: new Map([...last.pictures, ...soFar]) }));
      }
      if (isGone) return;
      setHeld({ key, pictures: found });
      for (const holding of retired.current) holding.free();
      retired.current.clear();
    };
    void run();
    return () => {
      isGone = true;
    };
  }, [key, read]);
  useAskingAgain(
    askAgain,
    [...held.pictures.values()].some(({ is }) => is === "unread"),
  );
  useEffect(() => {
    const [all, old] = [holdings.current, retired.current];
    return () => {
      for (const { free } of [...all.values(), ...old]) free();
      all.clear();
      old.clear();
    };
  }, []);
  const pictures = useMemo(() => {
    const paths = new Set(files.map(({ path }) => path));
    const others = [...wanted.keys()].filter((path) => !paths.has(path));
    if (others.length === 0 || !areListed) return held.pictures;
    const elsewhere = { is: "elsewhere" } as const;
    return new Map([...held.pictures, ...others.map((path) => [path, elsewhere] as const)]);
  }, [files, wanted, areListed, held.pictures]);
  return { pictures, areRead: areListed && (held.key === key || asked.length === 0) };
}

/**
 * The files of the notebook the pictures of `page`, the file at `path`, are, and how often each is
 * there: where less motion is asked for, each place is a canvas with pixels of its own.
 */
export function picturesOf(page: Page, path: string): ReadonlyMap<string, number> {
  const all = new Map<string, number>();
  void walkTokens([...page.blocks], (token: Token) => {
    if (token.type !== "image") return;
    const to = pathFrom(path, withCharacters(String(token.href)));
    if (to !== undefined) all.set(to, (all.get(to) ?? 0) + 1);
  });
  return all;
}

/** A page for a frame, with a mark where each of its pictures goes, and how often each is there. */
export interface Marked {
  readonly html: string;
  readonly mark: string;
  readonly paths: readonly string[];
  readonly wanted: ReadonlyMap<string, number>;
  /** Where each of its links leads, by the address the page has for it. */
  readonly links: ReadonlyMap<string, Route>;
  /** The app's own marks beside what it asks the person to decide. */
  readonly marks: Marks;
  /** What each chart in it is written as, in its order. */
  readonly texts: readonly string[];
  /** Those of them that are drawn, each by the address its picture leads to. */
  readonly charts: ReadonlyMap<string, ChartOf>;
}

/** A chart that is drawn, and its name in the page's history entry. */
export type ChartOf = { readonly name: string; readonly shown: Shown };

/** A word for the marks of one text, which none of its own are taken for. A UUID needs https. */
export function toMark(): string {
  const random = crypto.getRandomValues(new Uint32Array(4));
  return [...random].map((part) => part.toString(36)).join("-");
}

/**
 * `framed` of `text`, the file at `path`, with a mark for each picture that `mayBe` a file, and with
 * its links to the files `routeTo` has a route for, and to where `destinationOf` says a whole address
 * leads: a page of the app or a site. Each of `asked` is marked, to be answered in the page; `inFrames`
 * is as `marksOf` has it. Each chart in it is what `seen` has for it, in their order, or its text while
 * that is none. All of it is named by `unguessed`: the same text drawn again with the same one is the
 * same page.
 */
export function marked(
  text: string,
  path: string,
  mayBe: (path: string) => boolean,
  routeTo: (path: string) => Route | undefined = () => undefined,
  destinationOf: (address: string) => Destination | null = () => null,
  asked: readonly PageDecision[] = [],
  unguessed: string = toMark(),
  inFrames = false,
  seen: readonly Seen[] = [],
): Marked | undefined {
  const mark = `data:image/${unguessed}.`;
  const paths: string[] = [];
  const wanted = new Map<string, number>();
  const links = new Map<string, Route>();
  const srcOf = (src: string) => {
    const to = pathFrom(path, src);
    if (to === undefined || !mayBe(to)) return undefined;
    wanted.set(to, (wanted.get(to) ?? 0) + 1);
    return `${mark}${paths.push(to) - 1}.`;
  };
  const hrefOf = (href: string) => {
    if (href.length > LONGEST_LINK) return undefined;
    const to = pathFrom(path, href);
    const whole = destinationOf(href);
    const page = whole !== null && "route" in whole ? whole.route : undefined;
    const route = to === undefined ? page : routeTo(to);
    if (route === undefined) return undefined;
    // The browser reports it whole only as one of the app's own origin.
    const address = new URL(pathOf(route), window.location.origin).href;
    links.set(address, route);
    return address;
  };
  const siteOf = (href: string) => {
    const to = destinationOf(href);
    return to !== null && "outside" in to ? to.outside : undefined;
  };
  const marks = marksOf(asked, unguessed, inFrames);
  // Of the app's own origin too, so that the browser reports it whole. None is ever gone to.
  const chartAt = (number: number) =>
    new URL(`/chart/${unguessed}/${number}`, window.location.origin).href;
  const texts: string[] = [];
  const charts = new Map<string, ChartOf>();
  const chartOf = (written: string): ChartInPage | undefined => {
    const number = texts.push(written);
    const shown = seen[number - 1];
    if (shown === undefined) return undefined;
    if (shown.is !== "drawn") {
      return { why: whyOf(shown), line: shown.is === "mistake" ? shown.line : null };
    }
    const href = chartAt(number);
    charts.set(href, { name: nameOf(written, number), shown });
    const src = `${mark}${paths.push(href) - 1}.`;
    const { width, height } = shown;
    return { src, width, height, says: wordsOf(shown).says, href };
  };
  const toCharts = seen.map((_, n) => ({ href: chartAt(n + 1), frame: null }));
  // The marks first: they go by what heads a decision in the page's own words.
  const html = framed(text, srcOf, hrefOf, siteOf, marks.ours, chartsIn(toCharts, chartOf));
  if (html === undefined) return undefined;
  return { html, mark, paths, wanted, links, marks, texts, charts };
}

/**
 * The page `marked` made, with each picture's data at its mark, or nothing where it has none. None
 * of it can change how the page is read: a mark stands within quotes, and data has none.
 */
export function filled({ html, mark, paths }: Marked, data: ReadonlyMap<string, string>): string {
  const [first = "", ...rest] = html.split(mark);
  const parts = rest.map((part) => {
    const end = part.indexOf(".");
    return (data.get(paths[Number(part.slice(0, end))] ?? "") ?? "data:,") + part.slice(end + 1);
  });
  return first + parts.join("");
}

/**
 * `picture` written as an address of its own, still if `isStill` and it may be animated, or undefined
 * where the browser can't write it.
 */
export async function dataOf({ image, blob }: InPage & { is: "shown" }, isStill: boolean) {
  let shown = blob;
  if (isStill && canMove(blob.type)) {
    try {
      const { width, height } = canvasSize(image);
      const still = new OffscreenCanvas(width, height);
      still.getContext("2d")?.drawImage(image, 0, 0, width, height);
      shown = await still.convertToBlob();
    } catch {
      return undefined;
    }
  }
  return addressOf(shown);
}

/** `blob` written as an address of its own, or undefined where the browser can't read it. */
export async function addressOf(blob: Blob): Promise<string | undefined> {
  const reader = new FileReader();
  const read = new Promise((done) => reader.addEventListener("loadend", done));
  reader.readAsDataURL(blob);
  await read;
  return typeof reader.result === "string" ? reader.result : undefined;
}

const keyOf = ({ address, bytes, modifiedAt }: FolderFile) =>
  JSON.stringify([address, bytes, modifiedAt]);
