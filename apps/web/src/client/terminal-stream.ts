import {
  STREAM_FRAME_MAX_BYTES,
  type StreamClientFrame,
  StreamServerFrame,
  parseJson,
} from "@bazhen/protocol/web";
import { type ClientEnv, POLICY_CLOSE, type Socket } from "./client.ts";
import { Heartbeat } from "./heartbeat.ts";
import { type Reach, createReach } from "./reach.ts";
import { createRetry } from "./retry.ts";

export interface StreamEnv extends Pick<
  ClientEnv,
  | "socket"
  | "now"
  | "random"
  | "setTimeout"
  | "clearTimeout"
  | "visible"
  | "onVisibility"
  | "onOnline"
  | "tell"
  | "onNews"
  | "protocol"
  | "log"
> {
  /** The daemon cut this browser off, so the client is to ask whether it is still paired. */
  cutOff(): void;
}

export interface GridSize {
  cols: number;
  rows: number;
}

export type StreamStatus =
  | { kind: "connecting" }
  | {
      kind: "attached";
      /** Whether this view drives: its input reaches the program, which has its size. */
      driving: boolean;
      /** The other view that drives, if one does, with its device's name when it has one. */
      driven: { device: string | null } | null;
      /** Whether the daemon has yet to answer the last ping, so what is typed may go nowhere. */
      late: boolean;
    }
  | {
      kind: "reconnecting";
      /** Why the daemon last couldn't open the view, once it has gone without its screen a while. */
      why: string | null;
    }
  /** It won't come back by itself: the terminal closed, or the view can't go on. */
  | { kind: "ended"; why: "closed" }
  | { kind: "ended"; why: "refused"; message: string }
  | { kind: "ended"; why: "unreadable" };

/** What a stream tells the view that opened it, in the order the daemon sent it. */
export interface StreamEvents {
  status(status: StreamStatus): void;
  /** The output that follows redraws the terminal from the top of its history. */
  snapshot(historyLines: number | null): void;
  output(bytes: Uint8Array<ArrayBuffer>): void;
  /** The terminal's size, which is its driver's and so may not be this view's. */
  geometry(size: GridSize): void;
  /** Nobody can see the view now. What it reports before this returns still goes out if it drives. */
  hiding(): void;
  /** Something went wrong that the view can live with. */
  notice(message: string): void;
}

export interface TerminalStream {
  /**
   * Sends what the person did on purpose: a key, a paste, a click the program asked for. It takes
   * the lease if this view doesn't drive. Answers whether it was sent: while the socket is down it
   * is dropped, never queued, as it would land on a screen the person hasn't seen.
   */
  type(bytes: Uint8Array<ArrayBuffer>): boolean;
  /**
   * Sends what xterm.js reports by itself or the person did in passing, such as focus or the
   * wheel. It is dropped unless this view drives, and never takes the lease.
   */
  report(bytes: Uint8Array<ArrayBuffer>): boolean;
  /**
   * Asks for the lease, unless this view drives or has asked already, and answers whether it asked.
   * A report sent next reaches the program before the input that takes the lease.
   */
  take(): boolean;
  /** The size this view has room for, which the terminal takes while the view drives. */
  resize(size: GridSize): void;
  /**
   * Whether the view is on the page, as it is until told otherwise. One that nobody can see, being
   * off the page or on a page in the background, gives up the lease.
   */
  show(onPage: boolean): void;
  close(): void;
}

export const PING_EVERY_MS = 10_000;
export const FIRST_REATTACH_MS = 250;
/** How long a view tries to get its screen back before it says why the daemon can't open it. */
export const SAY_WHY_AFTER_MS = 30_000;

/** Opens a view of a terminal, and reattaches it whenever its socket is lost, until it ends. */
export function openTerminalStream(
  env: StreamEnv,
  terminalId: string,
  initial: GridSize,
  events: StreamEvents,
): TerminalStream {
  let size = initial;
  let socket: Socket | null = null;
  /** Counts sockets, so a late event of an old one is ignored. */
  let socketId = 0;
  let over = false;
  const retries = createRetry(FIRST_REATTACH_MS, () => env.random());
  /**
   * Whether the daemon cut this browser off since the view last had its screen. It goes on trying,
   * as the browser may be paired again, but as rarely as the client does.
   */
  let cut = false;
  /** When the view first failed to get its screen since it last had it. */
  let failingSince: number | null = null;
  let retry: number | null = null;
  let beating: number | null = null;
  let heart = new Heartbeat();
  /** This view's latest attachment, which a reattach names so the daemon ends it. */
  let previous: { attachmentId: string; token: string } | undefined;

  let attached = false;
  let driving = false;
  let driven: { device: string | null } | null = null;
  let late = false;
  /**
   * Whether this view asked for the lease and hasn't heard that it has it. The daemon applies what
   * is sent after an engage under the epoch it grants, so input goes out meanwhile. No `epoch` is
   * ever declared: every lease this view holds came from its own engage, and declaring the one a
   * lease frame names could overwrite the grant of an engage that frame crossed on the way.
   */
  let claiming = false;
  let onPage = true;
  /** Whether the daemon counts this attachment as shown, as it does each new one. */
  let toldShown = true;
  /**
   * Whether this view gave up the lease and hasn't asked for it since, so a grant that comes now is
   * of an ask the daemon has yet to hear it gave up.
   */
  let gaveUp = false;

  /** A timer, unless the view closed the stream as it was told of the change that needs one. */
  const arm = (run: () => void, ms: number) => (over ? null : env.setTimeout(run, ms));

  const send = (frame: StreamClientFrame) => socket?.send(JSON.stringify(frame));

  const tellAttached = () => {
    if (attached) events.status({ kind: "attached", driving, driven, late });
  };

  function drop(): void {
    socketId++;
    socket = null;
    reach.lost();
    attached = driving = claiming = gaveUp = late = false;
    toldShown = true;
    driven = null;
    if (beating !== null) env.clearTimeout(beating);
    beating = null;
  }

  /**
   * Says whether anyone can see the view, if that isn't what the daemon was last told. Hidden it
   * can't drive, and shown it has yet to ask to.
   */
  function tellShown(): void {
    const shown = onPage && env.visible();
    if (!attached || shown === toldShown) return;
    if (!shown) events.hiding();
    toldShown = shown;
    send({ type: "shown", shown });
    driving = claiming = false;
    gaveUp = true;
    tellAttached();
  }

  /** Tries again later: the socket was lost, or the daemon can't open the view now and says `why`. */
  function lost(why: string | null = null): void {
    drop();
    failingSince ??= env.now();
    const long = env.now() - failingSince >= SAY_WHY_AFTER_MS;
    events.status({ kind: "reconnecting", why: long ? why : null });
    retry = arm(connect, retries.wait(env.now(), env.visible() && !cut));
  }

  function stop(): void {
    over = true;
    const old = socket;
    drop();
    if (retry !== null) env.clearTimeout(retry);
    retry = null;
    unlisten();
    reach.stop();
    old?.close();
  }

  function end(status: StreamStatus & { kind: "ended" }): void {
    stop();
    events.status(status);
  }

  /** Gives up the socket without waiting for its close. */
  function abandon(why: string | null = null): void {
    const old = socket;
    lost(why);
    old?.close();
  }

  function tellLate(): void {
    late = true;
    tellAttached();
  }

  /** A dead socket's close can take minutes to come, so missed pongs reattach without it. */
  function beat(): void {
    beating = arm(() => {
      const found = heart.beat();
      if (found === "dead") {
        abandon();
        return;
      }
      if (found === "late") tellLate();
      send({ type: "ping" });
      beat();
    }, PING_EVERY_MS);
  }

  function heard(frame: StreamServerFrame, greeted: GridSize): void {
    switch (frame.type) {
      case "snapshot_start":
        return events.snapshot(frame.historyLines ?? null);
      case "snapshot_end":
        retries.reset();
        cut = false;
        failingSince = null;
        return;
      case "geometry":
        return events.geometry({ cols: frame.cols, rows: frame.rows });
      case "lease":
        driving = frame.driver && !gaveUp;
        if (driving) claiming = false;
        driven = frame.driven === true ? { device: frame.driverDevice ?? null } : null;
        return tellAttached();
      case "attached":
        attached = true;
        previous =
          frame.resumeToken === undefined
            ? undefined
            : { attachmentId: frame.attachmentId, token: frame.resumeToken };
        if (size.cols !== greeted.cols || size.rows !== greeted.rows) {
          send({ type: "resize", ...size });
        }
        tellAttached();
        return tellShown();
      case "notice":
        return events.notice(frame.message);
      case "error":
        if (frame.code === "unavailable") return abandon(frame.message);
        return end({ kind: "ended", why: "refused", message: frame.message });
      case "closed":
        return end({ kind: "ended", why: "closed" });
      // The daemon closes the socket after `ended`, and that close reattaches. `exited` is a
      // process's end, not its terminal's, and only an observer is told its input was dropped.
      case "ended":
      case "exited":
      case "input_dropped":
      case "pong":
        return;
    }
  }

  function connect(): void {
    if (retry !== null) env.clearTimeout(retry);
    retry = null;
    const old = socket;
    drop();
    old?.close();
    const id = socketId;
    const mine = () => id === socketId && !over;
    let greeted = size;
    heart = new Heartbeat();
    reach.opening();
    retries.began(env.now());
    socket = env.socket(`/v1/terminals/${terminalId}/stream`, {
      begin() {
        if (mine()) reach.began();
      },
      open() {
        if (!mine()) return;
        greeted = size;
        reach.opened(true);
        send({
          type: "hello",
          protocolId: env.protocol,
          mode: "interactive",
          ...greeted,
          resumes: previous,
        });
        send({ type: "ping" });
        beat();
      },
      message(data) {
        if (!mine()) return;
        heart.heard();
        if (late) {
          late = false;
          tellAttached();
          if (!mine()) return;
        }
        if (typeof data !== "string") {
          reach.heard(false);
          return events.output(data);
        }
        const frame = StreamServerFrame.safeParse(parseJson(data));
        reach.heard(frame.success && frame.data.type === "pong");
        if (frame.success) return heard(frame.data, greeted);
        env.log("a terminal's stream sent a frame this page can't read", frame.error);
        end({ kind: "ended", why: "unreadable" });
      },
      close(code) {
        if (!mine()) return;
        if (code === POLICY_CLOSE) {
          cut = true;
          env.cutOff();
        }
        if (reach.lost()) again();
        else lost();
      },
    });
  }

  /** Opens a fresh socket at once: the daemon may be reachable now, or the old one is dead. */
  function again(): void {
    retries.reset();
    if (attached) {
      const old = socket;
      drop();
      events.status({ kind: "reconnecting", why: null });
      old?.close();
    }
    if (!over) connect();
  }

  /** Asks whether the socket still reaches the daemon, in place of the next beat. */
  function ask(): void {
    if (beating !== null) env.clearTimeout(beating);
    heart = new Heartbeat();
    heart.beat();
    send({ type: "ping" });
    beat();
  }

  const reach: Reach = createReach(env, {
    ask,
    late: tellLate,
    again,
    stuck: () => abandon(),
  });

  function input(bytes: Uint8Array<ArrayBuffer>): boolean {
    for (let at = 0; at < bytes.length; at += STREAM_FRAME_MAX_BYTES) {
      socket?.send(bytes.subarray(at, at + STREAM_FRAME_MAX_BYTES));
    }
    return true;
  }

  function take(): boolean {
    if (!attached || driving || claiming) return false;
    send({ type: "engage" });
    claiming = true;
    gaveUp = false;
    return true;
  }

  const unlisten = env.onVisibility(tellShown);
  reach.start();
  events.status({ kind: "connecting" });
  connect();

  return {
    type(bytes) {
      if (!attached) return false;
      take();
      return input(bytes);
    },
    take,
    report: (bytes) => attached && (driving || claiming) && input(bytes),
    resize(next) {
      if (next.cols === size.cols && next.rows === size.rows) return;
      size = next;
      if (attached) send({ type: "resize", ...size });
    },
    show(isOnPage) {
      onPage = isOnPage;
      tellShown();
    },
    close() {
      if (!over) stop();
    },
  };
}
