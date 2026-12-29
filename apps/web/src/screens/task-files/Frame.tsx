import { Fragment, useCallback, useEffect, useRef, useState } from "react";
import { currentOver, useGoTo, useOver } from "../../shell/router.tsx";
import { type Route, pathOf } from "../../shell/routes.ts";
import { isPicture } from "./files.ts";
import { startingAt } from "./framed.ts";
import { type Left, leavingFrom } from "./leaving.ts";
import {
  type InPage,
  type InPages,
  type Marked,
  dataOf,
  filled,
  useLessMotion,
} from "./pictures.ts";

export type FrameProps = {
  page: Marked;
  /** The file it is, which names it. */
  path: string;
  /** Its pictures, once all of them are read. */
  pictures: InPages | undefined;
  /** Whether the file at such a path is in the list beside the page. */
  isListed?: (path: string) => boolean;
  /** The link beside the page's decision of that number was clicked. */
  onAnswer?: (number: number) => void;
  /** The decision the person asked to see in the page; another object each time they do. */
  shown?: { readonly number: number } | null;
};

const ALL_LISTED = () => true;
const NOTHING = () => undefined;

/**
 * Whether the browser puts a page of its own in a frame whose way it blocks. Only Chromium does, and
 * only it has this property, which `startingAt` draws such a page again by. Were it wrong, a click
 * would be waited for in vain and still go on, or the page be drawn again without its step undone.
 */
const doesEmpty = () => CSS.supports("scroll-initial-target", "nearest");

/** What is drawn of the file at `path`, with its pictures in it, and what is said of the others. */
type Ready = { readonly path: string; readonly html: string; readonly without: string | null };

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
  onAnswer = NOTHING,
  shown = null,
}: FrameProps) {
  const [drawn, setDrawn] = useState<Ready | null>(null);
  const isStill = useLessMotion();
  const goTo = useGoTo();
  /** How often the browser emptied the frame. */
  const [emptied, setEmptied] = useState(0);
  /** The address of the picture or the answer it was emptied for, which it is drawn again at. */
  const [start, setStart] = useState<string | null>(null);
  const follow = useCallback(
    (to: Route, left: Left) => {
      // One more click may come through before the picture stands over the page.
      if (currentOver() === undefined) goTo(to, "into");
      const isOver = to.name === "notebook-file" && isPicture(to.path);
      // A page that stays under a picture is drawn again only where the browser didn't bring it back.
      // Else it is for a link to the page itself. Another frame in place of one that still holds the
      // page has Safari's Back leave the app after a jump in it.
      if (left === "whole" || (isOver && left === "back")) return;
      setStart(isOver ? new URL(pathOf(to), window.location.origin).href : null);
      setEmptied((n) => n + 1);
    },
    [goTo],
  );
  const answer = useCallback(
    (address: string, number: number, left: Left) => {
      onAnswer(number);
      if (left !== "empty") return;
      setStart(address);
      setEmptied((n) => n + 1);
    },
    [onAnswer],
  );
  const drawAgain = useCallback(() => setEmptied((n) => n + 1), []);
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
      setDrawn({ path, html: filled(page, data), without: missing(without, areListed) });
    };
    void run();
    return () => {
      isGone = true;
    };
  }, [page, path, pictures, isListed, isStill]);
  const hasNone = page.wanted.size === 0;
  const ready =
    drawn?.path === path ? drawn : hasNone ? { html: page.html, without: null } : undefined;
  if (ready === undefined) return <p className="reader-said reader-waits">Reading its pictures…</p>;
  const { html, without } = ready;
  return (
    <>
      {without !== null && <p className="reader-said reader-waits">{without}</p>}
      {/* A frame given another page in place adds a step to the way back; a new one doesn't. */}
      <Fragment key={emptied}>
        <Closed
          key={html}
          html={start === null ? html : startingAt(html, start)}
          title={`${path}, as a page`}
          links={page.links}
          answers={page.answers}
          shown={shown}
          onFollow={follow}
          onAnswer={answer}
          onEmptied={drawAgain}
        />
      </Fragment>
    </>
  );
}

type ClosedProps = {
  html: string;
  title: string;
  links: ReadonlyMap<string, Route>;
  answers: Marked["answers"];
  shown: { readonly number: number } | null;
  onFollow: (to: Route, left: Left) => void;
  onAnswer: (address: string, number: number, left: Left) => void;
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
 * app so, and `onFollow` takes the person there, or `onAnswer` to the answer of a decision. Only an
 * address the app gave a link of this page counts.
 */
function Closed({
  html,
  title,
  links,
  answers,
  shown,
  onFollow,
  onAnswer,
  onEmptied,
}: ClosedProps) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [leaving] = useState(() =>
    leavingFrom({ history: window.history, doesEmpty: doesEmpty(), onEmptied }),
  );
  const over = useOver();
  const wasOver = useRef(over);
  useEffect(() => {
    const isClosed = wasOver.current !== undefined && over === undefined;
    wasOver.current = over;
    // What was clicked in it had the focus, which nothing outside can give back to that alone.
    if (isClosed) frame.current?.focus({ preventScroll: true });
  }, [over]);
  // The page may be drawn again while a click is on its way, which goes on all the same.
  const latest = useRef({ onFollow, onAnswer });
  useEffect(() => {
    latest.current = { onFollow, onAnswer };
  }, [onFollow, onAnswer]);
  useEffect(() => leaving.stop, [leaving]);
  useEffect(() => {
    const onBlocked = ({ blockedURI }: SecurityPolicyViolationEvent) => {
      const to = links.get(blockedURI);
      const asked = answers.get(blockedURI);
      if (to !== undefined) leaving.leave((left) => latest.current.onFollow(to, left));
      else if (asked !== undefined) {
        leaving.leave((left) => latest.current.onAnswer(blockedURI, asked.number, left));
      }
    };
    document.addEventListener("securitypolicyviolation", onBlocked);
    window.addEventListener("popstate", leaving.onMove);
    return () => {
      document.removeEventListener("securitypolicyviolation", onBlocked);
      window.removeEventListener("popstate", leaving.onMove);
    };
  }, [links, answers, leaving]);
  const goneTo = useRef(shown);
  useEffect(() => {
    if (shown === null || goneTo.current === shown) return;
    goneTo.current = shown;
    const at = [...answers.values()].find(({ number }) => number === shown.number);
    // In place, so that it adds no step to the way back. A frame closed off lets the app do only this.
    if (at !== undefined) frame.current?.contentWindow?.location.replace(`about:srcdoc#${at.id}`);
  }, [shown, answers]);
  const onLoad = () => {
    if (frame.current === null) return;
    // `framed` has every page hold one frame, and what the browser puts in its place holds none.
    const isEmpty = frame.current.contentWindow?.length === 0;
    // That is grey with a sad face. Unlike hiding the frame, this leaves it the focus.
    frame.current.style.opacity = isEmpty ? "0" : "";
    leaving.onLoad(isEmpty);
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
