/**
 * The search of one page for the words in its bar: what is searched when, and what the bar says of it.
 * It knows no window: `find-in-page.ts` gives it the page.
 */

/**
 * How long the typing rests before the page is searched. Chromium waits 0.4 s by itself before it
 * looks for one to three letters, and all but the document can't be pressed meanwhile. So these rest
 * longer: a word typed at any usual pace is looked for once, whole, and never has that wait.
 */
export const REST_MS = 200;
export const SHORT_REST_MS = 400;
const SHORT = 3;
/** After this a search counts as without an answer. */
export const ANSWERS_MS = 2_000;

/** What Chromium says of a search, some of it before it is through. */
export interface Found {
  readonly requestId: number;
  readonly matches: number;
  readonly activeMatchOrdinal: number;
  readonly finalUpdate: boolean;
}

/** Which way a search goes: anew from the top, or on from the match at hand. */
export type Step = "new" | "next" | "previous";

/** The page that is searched, and the bar over it. */
export interface Searched {
  /** Has the page keep all but the document out, as Chromium counts the whole window otherwise. */
  look(): Promise<unknown>;
  /** Has it let that back. */
  looked(): void;
  /** Begins a search, whose answers carry the number given. */
  find(words: string, step: Step): number;
  /** Takes the marks off the page. */
  clear(): void;
  /** Puts `count` in the bar. */
  say(count: string): void;
  /** Runs `run` in `ms`, unless what it answers is called before. */
  after(ms: number, run: () => void): () => void;
}

const countOf = ({ matches, activeMatchOrdinal: at }: Found) =>
  matches === 0 ? "None" : `${at} of ${matches}`;

/** Whether it found some and is at none of them. */
const isAtNone = (found: Found | null) =>
  found !== null && found.matches > 0 && found.activeMatchOrdinal === 0;

const nothing = () => {};

/** The search of `page`, one at a time: of what is asked meanwhile the last alone comes next. */
export function finding(page: Searched) {
  /** What is in the bar. */
  let words = "";
  /** What the page has marks for. */
  let marked = "";
  let next: Step | null = null;
  let isLooking = false;
  /** Grows as the marks are taken off: a search begun before that is of no use then. */
  let turn = 0;
  let endRest = nothing;
  let hears: (found: Found) => void = nothing;
  /** Has a search wait no longer, as Chromium doesn't answer one that was cleared. */
  let giveUp = nothing;

  /** Has the page say what `step` leads to; null where it takes too long, or was cleared. */
  const answered = (step: Step) =>
    new Promise<Found | null>((resolve) => {
      const early: Found[] = [];
      hears = (said) => void early.push(said);
      const enough = page.after(ANSWERS_MS, () => resolve(null));
      giveUp = () => {
        enough();
        resolve(null);
      };
      const request = page.find(words, step);
      hears = (said) => {
        if (said.requestId !== request || !said.finalUpdate) return;
        enough();
        resolve(said);
      };
      for (const said of early) hears(said);
    });
  /** Waits for the page to have all but the document out, but not for ever. */
  const isApart = () =>
    new Promise<void>((resolve) => {
      const enough = page.after(ANSWERS_MS, resolve);
      const go = () => {
        enough();
        resolve();
      };
      page.look().then(go, go);
    });

  const search = async (step: Step) => {
    const [at, wanted] = [turn, words];
    const isStale = () => at !== turn || wanted !== words;
    // A page that doesn't answer is searched all the same: its count is then of the whole window.
    await isApart();
    if (isStale()) return;
    marked = wanted;
    let found = await answered(step);
    // The first search of a page in a frame marks what it finds, and Chromium is at none of it until
    // it is asked to go on. Once: it may stay there.
    if (step === "new" && isAtNone(found) && !isStale()) {
      // The person asked for a step meanwhile, which goes on and has its own count.
      if (next !== null) return;
      found = await answered("next");
    }
    if (!isStale()) page.say(found === null ? "" : countOf(found));
  };
  const go = async (step: Step) => {
    next = step;
    if (isLooking) return;
    isLooking = true;
    while (next !== null) {
      const now: Step = words === marked ? next : "new";
      next = null;
      await search(now);
      page.looked();
    }
    isLooking = false;
  };
  const clear = () => {
    endRest();
    turn += 1;
    next = null;
    marked = "";
    giveUp();
    page.clear();
    page.say("");
  };

  return {
    /** The bar holds `now`. */
    typed(now: string) {
      words = now;
      endRest();
      if (now === "") clear();
      else {
        const rest = now.length > SHORT ? REST_MS : SHORT_REST_MS;
        endRest = page.after(rest, () => void go("new"));
      }
    },
    /** The person asked for the next match, or the one before. */
    step(to: "next" | "previous") {
      endRest();
      if (words !== "") void go(to);
    },
    /** Chromium said something of a search. */
    found: (said: Found) => hears(said),
    /** The bar closed, or what was searched has gone. The words stay, for when it opens again. */
    ended() {
      clear();
      page.looked();
    },
  };
}
