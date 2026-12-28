import type { Call, Ended, Forward, Hears } from "./ssh.ts";
import { type Greeting, MESSAGE_MAX, type Said, asks, reader, shownLine } from "./lines.ts";

/** How long the other side has to say who it is and give a pass, a slow login included. */
export const ANSWER_MS = 30_000;
/** How long a call that may be dead has to answer before another is made beside it. */
export const PROBE_MS = 1_000;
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

/** What to say of a call that `ended` before the other side said why. */
export function whyEnded({ code, complaint, isMissing }: Ended, name: string): string {
  if (isMissing) return "ssh isn't installed on this computer.";
  if (code === NOT_FOUND) return `Bazhen wasn't found on ${name}. Install it there first.`;
  if (code === NOT_KNOWN) return `Bazhen on ${name} is older than this app. Update it there.`;
  const said = complaint
    .split(/[\r\n]+/)
    .map((line) => shownLine(line, MESSAGE_MAX))
    // The person's own forwards may find their port taken: that ends no call.
    .filter((line) => line !== "" && !/^bind |cannot listen to port|local forwarding/i.test(line));
  return said.at(-1) ?? `The connection to ${name} ended.`;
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
const isFinal = ({ code, isMissing }: Ended) =>
  isMissing || code === NOT_FOUND || code === NOT_KNOWN;

/** One call of a line's. */
interface Try {
  readonly socket: string;
  readonly call: Call;
  readonly port: number;
  pass: string | null;
  isUp: boolean;
}

/**
 * The line to one other computer: it calls, says who this app is, keeps the newest pass, and calls
 * again when the line is lost. A new call is made beside one that may be dead, and takes its place
 * once it is up.
 */
export function lineTo(computer: Computer, appName: () => string, world: World, tells: Tells) {
  let { port } = computer;
  const { name } = computer;
  /** The call that is up. */
  let up: Try | null = null;
  /** The call that is being made. */
  let next: Try | null = null;
  let isShown = false;
  let isClosed = false;
  let pauses = 0;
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
  /** Gives up the call being made. */
  const drop = () => {
    stopPatience?.();
    stopPatience = null;
    next?.call.hangUp();
    next = null;
  };
  const ask = (one: Try) => {
    askedAt = world.now();
    one.call.say(asks(computer.appId, appName()));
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
    up?.call.hangUp();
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
    if (greeting.port === one.port) {
      ask(one);
      return;
    }
    ({ port } = greeting);
    drop();
    dial();
  };
  const passed = async (one: Try, pass: string) => {
    one.pass = pass;
    if (one.isUp) return;
    const answers = await world.answers(one.socket);
    if (one !== next || one.isUp) return;
    if (!answers) {
      away(`ssh to ${name} works, but it lets no connection through to Bazhen there.`, false);
      return;
    }
    one.isUp = true;
    next = null;
    settle();
    pauses = 0;
    const before = up;
    up = one;
    tells.leads(one.socket);
    tells.stands({ kind: "up" });
    before?.call.hangUp();
  };
  const heard = (one: Try, said: Said) => {
    if (one !== up && one !== next) return;
    if (said.kind === "greeting") greeted(one, said.greeting);
    else if (said.kind === "pass") void passed(one, said.pass);
    else if (said.kind === "refused" && PASSING.has(said.code)) {
      if (one === up) up = null;
      one.call.hangUp();
      away(said.message, false);
    } else {
      stop(whyStopped(said, name), said.kind === "refused" && said.code === "revoked");
    }
  };
  const ended = (one: Try, how: Ended) => {
    if (one !== up && one !== next) return;
    if (one === up) up = null;
    else next = null;
    if (next !== null) {
      // The one being made takes the place of the one lost.
      tells.leads(null);
      tells.stands({ kind: "connecting" });
    } else if (up === null && isFinal(how)) stop(whyEnded(how, name));
    else away(whyEnded(how, name), how.code === SSH_FAILED);
  };

  function dial(): void {
    if (isClosed || next !== null) return;
    stopWaiting?.();
    stopWaiting = null;
    isStopped = false;
    if (up === null) tells.stands({ kind: "connecting" });
    const socket = world.socket();
    const take = reader();
    const call = world.call(
      computer.destination,
      { socket, port },
      {
        said(bytes) {
          for (const said of take(bytes)) heard(one, said);
        },
        ended: (how) => ended(one, how),
      },
    );
    const one: Try = { socket, call, port, pass: null, isUp: false };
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
    /** Calls the computer, also one that was stopped. */
    call() {
      pauses = 0;
      dial();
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
      pauses = 0;
      dial();
    },
    check: () => void check(),
    close() {
      isClosed = true;
      drop();
      settle();
      up?.call.hangUp();
      up = null;
      tells.leads(null);
    },
  };
}

/** Asks who the Bazhen at `destination` is, as a computer is added: no device is made of it there. */
export const greetingOf = (
  destination: string,
  world: Pick<World, "call" | "after">,
): Promise<{ readonly greeting: Greeting } | { readonly why: string }> =>
  new Promise((resolve) => {
    const take = reader();
    const done = (answer: { greeting: Greeting } | { why: string }) => {
      stopPatience();
      call.hangUp();
      resolve(answer);
    };
    const call = world.call(destination, null, {
      said(bytes) {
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
