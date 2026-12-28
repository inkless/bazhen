import type { ClientEnv } from "./client.ts";

/**
 * How long an open connection gets to answer as the page comes back, and a first try to open. A
 * phone's page is frozen while it is away, and its connection may die with neither side telling it.
 */
export const ANSWER_MS = 1_000;
/** The longest a try to open gets at first: each gets twice the last, so a slow network gets through. */
export const LAST_OPENING_MS = 8_000;
/** After how many tries that failed in a row that is doubled, as the line may be slower still. */
const LONGER_AFTER = 6;
/** What it comes to in the end, as on a line where only this helps. */
const LONGEST_OPENING_MS = 30_000;
/** How many times a slow line's answer opening takes: TCP, TLS and the upgrade go to and fro. */
const ROUND_TRIPS = 5;
/** How long a connection in sight may be quiet before it is asked. */
export const QUIET_MS = 5_000;
/** How long it then gets to answer: longer than on return, as nothing says that it was lost. */
export const QUIET_ANSWER_MS = 4_000;
/** The part of that time after which the connection is late, as what is typed may go nowhere. */
export const LATE_AFTER = 0.75;
/** The longest that gets, where questions went unanswered before. */
export const LAST_ANSWER_MS = 30_000;
/** What is left of a slow line's time with each quicker answer. */
const FADES_BY = 0.8;
/** How often it looks at the clock, to notice that the machine slept. */
export const WATCH_MS = 5_000;
/** How much later than due a look may come, while the page stays shown, before the machine slept. */
export const SLEPT_MS = 15_000;

/** The longest a try to open may take after `failed` in a row that weren't enough. */
const longest = (failed: number) =>
  Math.min(LONGEST_OPENING_MS, LAST_OPENING_MS * 2 ** Math.floor(failed / LONGER_AFTER));

/** How long a try to open may take on a line nothing is known of. */
export const openingMs = (failed: number) => Math.min(longest(failed), ANSWER_MS * 2 ** failed);

/** What one connection has to tell: it doesn't answer yet, it didn't in time, or it opened. */
export type News = "silent" | "dead" | "opened";

/** What a page's connections tell each other, so that all find out as soon as one does. */
export interface Company {
  tell(news: News): void;
  /** Calls `listener` with what any of them tells; answers a function that stops it. */
  onNews(listener: (news: News) => void): () => void;
}

export function company(): Company {
  const listeners = new Set<(news: News) => void>();
  return {
    tell(news) {
      for (const listener of listeners) listener(news);
    },
    onNews(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

type ReachEnv = Pick<
  ClientEnv,
  "now" | "setTimeout" | "clearTimeout" | "visible" | "onVisibility" | "onOnline" | keyof Company
>;

/** What a connection does when its reach tells it to. */
export interface ReachActs {
  /** Asks the daemon something it answers at once. */
  ask(): void;
  /** No answer came for a while, in sight. */
  late(): void;
  /** Opens a fresh socket at once, in place of any. */
  again(): void;
  /** Gives up a socket that hasn't opened in time, and tries again after the usual wait. */
  stuck(): void;
}

/** Whether a connection still reaches the daemon, as its socket tells and the page comes and goes. */
export interface Reach {
  /** Follows the page and the clock, until `stop`. */
  start(): void;
  stop(): void;
  /** A socket is wanted, though it may wait for its pass before it begins to open. */
  opening(): void;
  /** It begins to open. */
  began(): void;
  /**
   * It opened, and asks at once what `ask` asks, which tells how long this line takes. `answers`:
   * whether the daemon is known to answer that; otherwise one that says anything else first isn't.
   */
  opened(answers: boolean): void;
  /** Anything came from the daemon; `isAnswer` where it is the answer to what was asked. */
  heard(isAnswer: boolean): void;
  /** The socket is gone. Answers whether it was being asked, so another is to open at once. */
  lost(): boolean;
}

/** Why a connection is asked: the page came back, it was quiet in sight, or another is suspect. */
type Cause = "back" | "quiet" | "suspect";

/**
 * Finds out whether a connection still reaches the daemon. As the page is shown again, the device
 * is back online, or the machine slept with the page shown, an open socket is asked, and replaced
 * unless something comes within `ANSWER_MS`; one still opening begins again, as its try may be from
 * before the network was back; and one that is down tries now. In sight, a socket that is quiet for
 * `QUIET_MS` is asked too, as a network can go with no word of it. A line known to be slow gets
 * twice the time it took. While the page is hidden nothing is asked and nothing given up.
 */
export function createReach(env: ReachEnv, acts: ReachActs): Reach {
  let state: "down" | "opening" | "open" | "asked" = "down";
  let cause: Cause = "back";
  /** The end of the wait for an answer, or for a socket to open. */
  let due: number | null = null;
  /** When to tell the others that this one doesn't answer, and when to call it late. */
  let telling: number | null = null;
  let lateness: number | null = null;
  let quiet: number | null = null;
  let watch: number | null = null;
  let lookAt = Infinity;
  let heardAt = 0;
  /** When what is being timed began: a try to open, then the first question with no answer yet. */
  let timedFrom: number | null = null;
  /** How long an answer takes: a longer one counts at once, shorter ones bit by bit. */
  let took = 0;
  /** The same as far as opening tells, until the first answer: it may have waited for the network. */
  let guess = 0;
  /** How many tries to open, and questions in sight, went without an answer since the last one. */
  let unopened = 0;
  let unanswered = 0;
  let answers = false;
  /** Whether the daemon said something else than an answer, so it may not know the question. */
  let isMute = false;
  let unlisten: (() => void)[] = [];

  const clear = (timer: number | null) => {
    if (timer !== null) env.clearTimeout(timer);
    return null;
  };

  /** What a wait of `least` comes to on this line, after `failed` that weren't enough. */
  const patience = (least: number, failed: number, most: number) =>
    Math.min(most, Math.max(least, took * 2, guess * 2) * 2 ** failed);

  function settle(next: typeof state): void {
    due = clear(due);
    telling = clear(telling);
    lateness = clear(lateness);
    quiet = clear(quiet);
    state = next;
    if (next === "open" && env.visible() && !isMute) awaitQuiet();
  }

  function awaitQuiet(): void {
    const left = heardAt + QUIET_MS - env.now();
    if (left <= 0) {
      ask("quiet", patience(QUIET_ANSWER_MS, unanswered, LAST_ANSWER_MS));
      return;
    }
    quiet = env.setTimeout(awaitQuiet, left);
  }

  function ask(why: Cause, wait: number): void {
    settle("asked");
    cause = why;
    timedFrom ??= env.now();
    due = env.setTimeout(() => {
      due = null;
      if (why !== "back") {
        unanswered++;
        // It may be slow and not dead, and then a fresh socket needs that time too.
        took = Math.max(took, wait / 2);
      }
      env.tell("dead");
      acts.again();
    }, wait);
    if (why === "quiet") telling = env.setTimeout(() => env.tell("silent"), ANSWER_MS);
    // Not in the second a return gets: it is over before anyone reads that.
    if (wait > ANSWER_MS) lateness = env.setTimeout(() => acts.late(), wait * LATE_AFTER);
    acts.ask();
  }

  function back(): void {
    unopened = 0;
    if (state === "asked" && cause === "back") return;
    if (state === "open" || state === "asked") ask("back", patience(ANSWER_MS, 0, LAST_ANSWER_MS));
    else acts.again();
  }

  /** Gives a socket its time to open, from now. */
  function awaitOpen(): void {
    timedFrom = env.now();
    due = env.setTimeout(
      () => {
        due = null;
        unopened++;
        acts.stuck();
      },
      patience(
        ANSWER_MS,
        unopened,
        Math.max(
          longest(unopened),
          Math.min(LONGEST_OPENING_MS, Math.max(took, guess) * ROUND_TRIPS),
        ),
      ),
    );
  }

  /**
   * One that doesn't answer has this one asked. One that opened gives this one its time anew where
   * it is opening too: a browser opens the sockets to one host one after the other (RFC 6455 §4.1).
   */
  function told(news: News): void {
    if (news === "opened") {
      if (state !== "opening" || due === null) return;
      due = clear(due);
      awaitOpen();
    } else if (news === "silent" && state === "open" && env.visible() && !isMute) {
      ask("suspect", patience(QUIET_ANSWER_MS, unanswered, LAST_ANSWER_MS));
    }
  }

  /** How much later than due the next look at the clock is: more than a moment only after a sleep. */
  const overdue = () => env.now() - lookAt;

  function look(): void {
    clear(watch);
    lookAt = env.now() + WATCH_MS;
    watch = env.setTimeout(() => {
      const slept = overdue() > SLEPT_MS;
      if (overdue() > ANSWER_MS) timedFrom = null;
      look();
      if (slept && env.visible()) back();
    }, WATCH_MS);
  }

  function seen(): void {
    if (env.visible()) {
      look();
      back();
    } else {
      timedFrom = null;
      settle(state === "asked" ? "open" : state);
    }
  }

  /** A hidden page's open socket is asked on return, but one that is down needn't wait for that. */
  function online(): void {
    if (env.visible() || state === "down") back();
  }

  /** How long what was being timed took; null where nothing was, or the machine slept meanwhile. */
  function timed(): number | null {
    const from = timedFrom;
    timedFrom = null;
    return from === null || overdue() > ANSWER_MS ? null : env.now() - from;
  }

  return {
    start() {
      unlisten = [env.onOnline(online), env.onVisibility(seen), env.onNews(told)];
      look();
    },
    stop() {
      for (const stop of unlisten) stop();
      unlisten = [];
      watch = clear(watch);
      settle("down");
    },
    opening() {
      timedFrom = null;
      settle("opening");
    },
    began() {
      if (state === "opening" && env.visible()) awaitOpen();
    },
    opened(isKnown) {
      guess = (timed() ?? 0) / ROUND_TRIPS;
      timedFrom = env.now();
      unopened = 0;
      answers = isKnown;
      isMute = false;
      heardAt = env.now();
      settle("open");
      env.tell("opened");
    },
    heard(isAnswer) {
      heardAt = env.now();
      if (isAnswer) {
        const ms = timed();
        if (ms !== null) took = Math.max(ms, took * FADES_BY);
        guess = 0;
        unanswered = 0;
        answers = true;
      }
      isMute = !answers;
      if (state === "asked" || (state === "open" && quiet === null)) settle("open");
      if (isMute) quiet = clear(quiet);
    },
    lost() {
      const asked = state === "asked";
      timedFrom = null;
      settle("down");
      return asked;
    },
  };
}
