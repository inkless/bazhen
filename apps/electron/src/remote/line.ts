import type { Call, Ended, Forward, Hears } from "./ssh.ts";
import { type Greeting, MESSAGE_MAX, type Said, asks, reader, shownLine } from "./lines.ts";
import { VERSION } from "../version.ts";

/** How long the other side has to say who it is and give a pass, a slow login included. */
export const ANSWER_MS = 30_000;
/** How long a call that may be dead has to answer before another is made beside it. */
export const PROBE_MS = 1_000;
/** How long an ssh that was hung up may take to end before the person is told that it doesn't. */
export const ENDING_MS = 15_000;
/** How long a line has to stand before the pauses begin anew. */
export const STOOD_MS = 60_000;
/** The first pause before a call is made again, doubled each time up to the longest. */
export const FIRST_PAUSE_MS = 1_000;
export const LONGEST_PAUSE_MS = 30_000;
/** The pause for a computer nobody looks at that fell silent: a call may wake it from its sleep. */
export const ASLEEP_PAUSE_MS = 15 * 60_000;
/** The least time between two asks for a pass, for a page that is refused all the same. */
export const ASK_PAUSE_MS = 1_000;

/** ssh's own exit code: it reached nobody, wasn't let in, or lost the other side. */
const SSH_FAILED = 255;
/** A shell's exit code for a program it doesn't find. */
const NOT_FOUND = 127;
/** The exit code of a `bazhen` that doesn't know the command. */
const NOT_KNOWN = 2;

/** Refusals that may end by themselves, or by another call; any other waits for the person. */
const PASSING: ReadonlySet<string> = new Set(["not_running", "changed", "failed"]);

/** How it stands with another computer. `why` is text to show, from the other side in part. */
export type State =
  | { readonly kind: "connecting" }
  | { readonly kind: "up" }
  /** It is called again by itself. */
  | { readonly kind: "away"; readonly why: string }
  /** It isn't called again until the person says so. */
  | { readonly kind: "stopped"; readonly why: string; readonly isRemoved: boolean };

/** A computer the person added. */
export interface Computer {
  readonly destination: string;
  readonly daemonId: string;
  /** Where its Bazhen served its page last, on its own `127.0.0.1`. */
  readonly port: number;
  /** This app's id there: it is told to nobody but that Bazhen. */
  readonly appId: string;
  /** What the person knows it by. */
  readonly name: string;
}

/** What a line needs of the world. */
export interface World {
  call(destination: string, forward: Forward | null, hears: Hears): Call;
  /** A path for a socket no call had before. */
  socket(): string;
  /** Whether anything answers by the socket at `path`. */
  readonly answers: (path: string) => Promise<boolean>;
  /** Calls `run` in `ms`; what it gives stops that. */
  after(ms: number, run: () => void): () => void;
  now(): number;
}

/** What a line tells. */
export interface Tells {
  stands(state: State): void;
  /** Its Bazhen may be reached by the socket at `path` from now on; null for nowhere. */
  leads(path: string | null): void;
  /** What it says of itself now, where that is news. */
  greeted(greeting: Greeting): void;
}

/** What ssh says where another try would only fail again: the person has to do something first. */
const NOT_LET_IN =
  /^(?:\S+: )?Permission denied \(|^Host key verification failed|Too many authentication failures/;

/** What ssh complained of, a line each. */
const linesOf = ({ complaint }: Ended) =>
  complaint.split(/[\r\n]+/).map((line) => shownLine(line, MESSAGE_MAX));

/** Why ssh wasn't let in; undefined where it was, or never came so far. */
const whyNotLetIn = (how: Ended) =>
  how.code === SSH_FAILED ? linesOf(how).find((line) => NOT_LET_IN.test(line)) : undefined;

/** What to say of a call that `ended` before the other side said why. */
export function whyEnded(how: Ended, name: string): string {
  const { code, isMissing } = how;
  if (isMissing) return "ssh isn't installed on this computer.";
  if (code === NOT_FOUND) return `Bazhen wasn't found on ${name}. Install it there first.`;
  if (code === NOT_KNOWN) return `Bazhen on ${name} is older than this app. Update it there.`;
  // The person's own forwards may find their port taken: that ends no call.
  const said = linesOf(how).filter(
    (line) => line !== "" && !/^bind |cannot listen to port|local forwarding/i.test(line),
  );
  return whyNotLetIn(how) ?? said.at(-1) ?? `The connection to ${name} ended.`;
}

type Stops = Exclude<Said, { kind: "greeting" | "pass" }>;

/** What to say of a line after which there is no other. */
function whyStopped(said: Stops, name: string): string {
  if (said.kind === "refused") return said.message;
  if (said.kind === "unreadable") return `What Bazhen on ${name} said can't be read.`;
  return said.older === "app"
    ? `This app is older than Bazhen on ${name}. Update the app.`
    : `Bazhen on ${name} is older than this app. Update it there.`;
}

const TOO_LONG = "It took too long to answer.";
const isFinal = (how: Ended) =>
  how.isMissing ||
  how.code === NOT_FOUND ||
  how.code === NOT_KNOWN ||
  whyNotLetIn(how) !== undefined;

/** One call of a line's. */
interface Try {
  readonly socket: string;
  readonly call: Call;
  readonly port: number;
  /** The version its greeting settled on; null until then. */
  speaks: number | null;
  pass: string | null;
  /** Whether it was asked if anything answers by its socket. */
  isTried: boolean;
  /** Since when it is up; null until then. */
  upAt: number | null;
}

/**
 * The line to one other computer: it calls, says who this app is, keeps the newest pass, and calls
 * again when the line is lost. A new call is made beside one that may be dead, and takes its place
 * once it is up. While one that was hung up still runs, none is made but the one the person asks for,
 * so there are never more than two. `own` is the version this app speaks.
 */
export function lineTo(
  computer: Computer,
  appName: () => string,
  world: World,
  tells: Tells,
  own = VERSION,
) {
  let { port, name } = computer;
  /** The call that is up. */
  let up: Try | null = null;
  /** The call that is being made. */
  let next: Try | null = null;
  /** Those that were hung up and haven't ended. */
  const leaving = new Set<Try>();
  /** A call is due once they have; this stops telling of it. */
  let stopDue: (() => void) | null = null;
  let isShown = false;
  let isClosed = false;
  let pauses = 0;
  /** Its page was at another port than the one known, since the line last stood. */
  let hasMoved = false;
  let askedAt = -Infinity;
  let stopWaiting: (() => void) | null = null;
  let stopPatience: (() => void) | null = null;
  let isStopped = false;

  const settle = () => {
    stopWaiting?.();
    stopPatience?.();
    stopWaiting = null;
    stopPatience = null;
  };
  const hangUp = (one: Try) => {
    leaving.add(one);
    one.call.hangUp();
  };
  /** Gives up the call being made, or due. */
  const drop = () => {
    stopPatience?.();
    stopPatience = null;
    stopDue?.();
    stopDue = null;
    if (next !== null) hangUp(next);
    next = null;
  };
  const afresh = () => {
    pauses = 0;
    hasMoved = false;
  };
  /** The call that was up is so no longer. */
  const lose = (one: Try) => {
    up = null;
    // One that comes and goes is called no faster than one that doesn't come.
    if (one.upAt !== null && world.now() - one.upAt >= STOOD_MS) afresh();
  };
  const ask = (one: Try) => {
    if (one.speaks === null) return;
    askedAt = world.now();
    one.call.say(asks(one.speaks, computer.appId, appName()));
  };

  /** The line is lost, or the call for it failed: it is made again after a pause. */
  const away = (why: string, isSilent: boolean) => {
    drop();
    if (up !== null) return;
    tells.leads(null);
    tells.stands({ kind: "away", why });
    const pause = Math.min(FIRST_PAUSE_MS * 2 ** pauses, LONGEST_PAUSE_MS);
    pauses += 1;
    stopWaiting?.();
    stopWaiting = world.after(isSilent && !isShown ? ASLEEP_PAUSE_MS : pause, dial);
  };
  const stop = (why: string, isRemoved = false) => {
    drop();
    if (up !== null) hangUp(up);
    up = null;
    settle();
    isStopped = true;
    tells.leads(null);
    tells.stands({ kind: "stopped", why, isRemoved });
  };

  const greeted = (one: Try, greeting: Greeting) => {
    if (greeting.daemonId !== computer.daemonId) {
      stop(`Another Bazhen answers there now. Remove ${name}, then add it again.`);
      return;
    }
    tells.greeted(greeting);
    one.speaks = greeting.speaks;
    if (greeting.port === one.port) {
      ask(one);
      return;
    }
    ({ port } = greeting);
    if (hasMoved) {
      away(`Bazhen on ${name} is at another port each time.`, false);
      return;
    }
    hasMoved = true;
    drop();
    dial();
  };
  const passed = async (one: Try, pass: string) => {
    one.pass = pass;
    if (one.isTried) return;
    one.isTried = true;
    const answers = await world.answers(one.socket);
    if (one !== next) return;
    if (!answers) {
      away(`ssh to ${name} works, but it lets no connection through to Bazhen there.`, false);
      return;
    }
    one.upAt = world.now();
    next = null;
    settle();
    const before = up;
    up = one;
    tells.leads(one.socket);
    tells.stands({ kind: "up" });
    if (before !== null) hangUp(before);
  };
  const heard = (one: Try, said: Said) => {
    if (one !== up && one !== next) return;
    if (said.kind === "greeting") greeted(one, said.greeting);
    else if (said.kind === "pass") void passed(one, said.pass);
    else if (said.kind === "refused" && PASSING.has(said.code)) {
      if (one === up) {
        lose(one);
        hangUp(one);
      }
      away(said.message, false);
    } else {
      stop(whyStopped(said, name), said.kind === "refused" && said.code === "revoked");
    }
  };
  const ended = (one: Try, how: Ended) => {
    if (leaving.delete(one) && leaving.size === 0 && stopDue !== null) dial();
    if (one !== up && one !== next) return;
    if (one === up) lose(one);
    else next = null;
    if (next !== null) {
      // The one being made takes the place of the one lost.
      tells.leads(null);
      tells.stands({ kind: "connecting" });
    } else if (up === null && isFinal(how)) stop(whyEnded(how, name));
    else away(whyEnded(how, name), how.code === SSH_FAILED);
  };

  /** Calls the computer, `isAsked` where the person wants it now. */
  function dial(isAsked = false): void {
    if (isClosed || next !== null) return;
    stopWaiting?.();
    stopWaiting = null;
    isStopped = false;
    if (up === null) tells.stands({ kind: "connecting" });
    stopDue?.();
    stopDue = null;
    if (leaving.size > (isAsked && up === null ? 1 : 0)) {
      stopDue = world.after(ENDING_MS, () => {
        const why = `The last ssh to ${name} hasn't ended. Once it has, ${name} is called again.`;
        if (up === null) tells.stands({ kind: "away", why });
      });
      return;
    }
    const socket = world.socket();
    const take = reader(() => world.now(), own);
    const call = world.call(
      computer.destination,
      { socket, port },
      {
        said(bytes) {
          if (one !== up && one !== next) return;
          for (const said of take(bytes)) heard(one, said);
        },
        ended: (how) => ended(one, how),
      },
    );
    const one: Try = {
      socket,
      call,
      port,
      speaks: null,
      pass: null,
      isTried: false,
      upAt: null,
    };
    next = one;
    stopPatience = world.after(ANSWER_MS, () => away(TOO_LONG, true));
  }

  /** Makes sure of the line after this computer slept, or its network changed. */
  const check = async () => {
    const one = up;
    if (one === null) {
      if (next === null && !isStopped) dial();
      return;
    }
    ask(one);
    let isLate = false;
    const stopProbe = world.after(PROBE_MS, () => {
      isLate = true;
      if (one === up) dial();
    });
    const answers = await world.answers(one.socket);
    stopProbe();
    if (one !== up) return;
    if (answers && isLate) drop();
    if (!answers && !isLate) dial();
  };

  return {
    /** The person asked for a call: it is made also after a stop, and beside an ssh that doesn't end. */
    call() {
      afresh();
      dial(true);
    },
    /** What to call it from now on. */
    rename(called: string) {
      name = called;
    },
    /** The pass to add to what its page asks; null while there is none. */
    pass: () => up?.pass ?? null,
    /** Its page was refused: the pass before ended, as with a restart there. */
    refused() {
      if (up !== null && world.now() - askedAt >= ASK_PAUSE_MS) ask(up);
    },
    /** The person looks at it, or no longer does. */
    show(isSeen: boolean) {
      isShown = isSeen;
      if (!isSeen || stopWaiting === null) return;
      afresh();
      dial();
    },
    check: () => void check(),
    close() {
      isClosed = true;
      drop();
      settle();
      if (up !== null) hangUp(up);
      up = null;
      tells.leads(null);
    },
  };
}

/** Asks who the Bazhen at `destination` is, as a computer is added: no device is made of it there. */
export const greetingOf = (
  destination: string,
  world: Pick<World, "call" | "after" | "now">,
): Promise<{ readonly greeting: Greeting } | { readonly why: string }> =>
  new Promise((resolve) => {
    const take = reader(() => world.now());
    let isDone = false;
    const done = (answer: { greeting: Greeting } | { why: string }) => {
      if (isDone) return;
      isDone = true;
      stopPatience();
      call.hangUp();
      resolve(answer);
    };
    const call = world.call(destination, null, {
      said(bytes) {
        if (isDone) return;
        const [first] = take(bytes);
        if (first?.kind === "greeting") done({ greeting: first.greeting });
        else if (first !== undefined && first.kind !== "pass") {
          done({ why: whyStopped(first, destination) });
        }
      },
      ended: (how) => done({ why: whyEnded(how, destination) }),
    });
    const stopPatience = world.after(ANSWER_MS, () => done({ why: TOO_LONG }));
  });
