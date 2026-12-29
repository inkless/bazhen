import {
  FileTicketResponse,
  HealthResponse,
  type PairRequest,
  PairResponse,
  VISIBILITY_HEARTBEAT_MS,
  type ViewClientFrame,
  ViewServerFrame,
  parseJson,
} from "@bazhen/protocol/web";
import {
  type FileContent,
  type Most,
  ProblemError,
  type Schema,
  UNREACHABLE,
  againInMs,
  readBody,
  readFile,
  refusal,
} from "./http.ts";
import type { Unpaired } from "./pass.ts";
import { type Company, type Reach, createReach } from "./reach.ts";
import { createRetry } from "./retry.ts";

/** What a socket carries: a text frame, or a binary one. */
export type SocketData = string | Uint8Array<ArrayBuffer>;

/** One open WebSocket, as the client uses it. */
export interface Socket {
  send(data: SocketData): void;
  close(): void;
}

/**
 * What a socket tells the client: it begins to open, once it has the pass it may need; it opened; a
 * message came; or it closed, with its code.
 */
export interface SocketEvents {
  begin(): void;
  open(): void;
  message(data: SocketData): void;
  close(code: number): void;
}

/**
 * Everything the client reaches outside itself, so a test runs it with no network and no real
 * time. The entry, `src/main.tsx`, builds the browser's.
 */
export interface ClientEnv extends Company {
  fetch(path: string, init?: RequestInit): Promise<Response>;
  /** Opens a WebSocket to `path` on the daemon, telling `events` what happens to it. */
  socket(path: string, events: SocketEvents): Socket;
  /** Why the daemon refuses this browser, once it does. */
  unpairedAs(): Unpaired;
  now(): number;
  /** A number from 0 up to 1, by chance. */
  random(): number;
  /** A timer, as the page's `window.setTimeout` gives one. */
  setTimeout(run: () => void, ms: number): number;
  clearTimeout(timer: number): void;
  /** Whether the page is shown. */
  visible(): boolean;
  /** Calls `listener` when the page is shown or hidden; answers a function that stops it. */
  onVisibility(listener: () => void): () => void;
  /** Calls `listener` when the device comes back online; answers a function that stops it. */
  onOnline(listener: () => void): () => void;
  /**
   * Calls `listener` as the desktop app says whether the person has it before them, though it shows
   * another computer's page than this one; answers a function that stops it.
   */
  onAttended(listener: (isAttended: boolean) => void): () => void;
  /** A fresh idempotency key. */
  newKey(): string;
  /** The protocol this page was built for. */
  protocol: string;
  /** The build this page is of; null where it is of none, as on the dev server. */
  build: string | null;
  log(message: string, detail?: unknown): void;
}

/** A frame of the views socket, or one that couldn't be read, with its subscription if known. */
export type ViewFrame =
  | Exclude<ViewServerFrame, { type: "pong" }>
  | { type: "unreadable"; sub: number | null };

/** What `open` asks for: a view by name, with its arguments. */
export interface ViewRequest {
  sub: number;
  gen: number;
  view: string;
  args: Record<string, unknown>;
}

/** How a read is asked. */
export interface ReadOptions {
  /** Once it aborts, the read asks no more and rejects with its reason. */
  readonly signal?: AbortSignal | undefined;
  /** Asks one time alone, where a late answer is worth less than none. */
  readonly once?: boolean;
}

export interface Client {
  /**
   * Reads `path`, and again a few times while nothing answers or the daemon says to ask later;
   * rejects with the last try's ProblemError.
   */
  get<T>(path: string, schema: Schema<T>, options?: ReadOptions): Promise<T>;
  /** Reads the file at `path`, as `get` reads, but no more of it than `most` says. */
  file(path: string, most: Most, options?: ReadOptions): Promise<FileContent>;
  /**
   * Posts `body` to `path` with the idempotency key `key`; rejects with a ProblemError. A retry of
   * the same action passes the same key, so an action that landed doesn't run twice.
   */
  act<T>(path: string, body: object, key: string, schema: Schema<T>): Promise<T>;
  /** A ticket, good for a minute, that a link to the file at `address` opens it with. */
  ticket(address: string): Promise<string>;
  /**
   * Pairs this browser with a code, which works once, so it takes no key; rejects with a
   * ProblemError. Once paired it starts a fresh socket at once, as the daemon refused the old one.
   */
  pair(asked: PairRequest): Promise<void>;
  /** A fresh idempotency key, for a new action. */
  newKey(): string;
  /** Asks the daemon for a view; a no-op while the socket is down, as `onUp` reopens it. */
  open(request: ViewRequest): void;
  close(sub: number): void;
  /** Hands every frame of the views socket to `listener`, the store; answers a function that stops it. */
  onFrame(listener: (frame: ViewFrame) => void): () => void;
  /** The socket is up, at start and after each reconnect. */
  onUp(listener: () => void): () => void;
  /**
   * The socket went down, or the first try to open it since start failed, as when the daemon isn't
   * running as the page loads: once, until it is up again.
   */
  onDown(listener: () => void): () => void;
  /** The daemon says this browser isn't paired, to a request or once a socket it refused closes. */
  onUnpaired(listener: (why: Unpaired) => void): () => void;
  /** This browser was just paired, before its fresh socket opens. */
  onPaired(listener: () => void): () => void;
  /** Whether the daemon speaks another protocol than this page's, each time its health answers. */
  onAnotherBuild(listener: (another: boolean) => void): () => void;
  /**
   * The build of the page the daemon serves, where it isn't this page's, or null where it is or the
   * daemon names none, each time its health answers: before `onAnotherBuild`.
   */
  onNewPage(listener: (build: string | null) => void): () => void;
  /**
   * The daemon's health answered or failed since the socket opened, or `CHECK_MS` went by: what
   * `onNewPage` and `onAnotherBuild` have to say of this connection, they have said by now.
   */
  onChecked(listener: () => void): () => void;
  /** Where the daemon serves the app on its own computer, each time its health says it. */
  onServed(listener: (address: string) => void): () => void;
  /** What the person calls the daemon's computer, or null, each time its health answers. */
  onComputer(listener: (name: string | null) => void): () => void;
  /**
   * Asks the daemon's health again: whether this browser is still paired, which `onUnpaired` tells,
   * as for a terminal's stream it cut off, and the computer's name, which `onComputer` tells. While
   * the views socket is down it is asked once.
   */
  askHealth(): void;
  /** Opens a socket at once, in place of one that is up, and soon again if it is refused. */
  tryNow(): void;
  /** Whether the socket is up. */
  isUp(): boolean;
  /** Checks the build and opens the socket. */
  start(): void;
  /** Closes the socket and stops every timer and listener. */
  stop(): void;
}

export const VIEWS_PATH = "/v1/views";
/** How long the desktop app's word holds that the person is at it: as long as a page's does. */
const ATTENDED_FOR_MS = 2 * VISIBILITY_HEARTBEAT_MS;
export const FIRST_RETRY_MS = 500;
/** How long a socket stays up before the waits start again from `FIRST_RETRY_MS`. */
export const STEADY_MS = 10_000;
/** The code the daemon closes a socket with when it cut the device, or it went past its limits. */
export const POLICY_CLOSE = 1008;
/** How long the daemon's health has to answer before the page goes on without its word. */
export const CHECK_MS = 1_000;

/** How long a read waits before each try after its first, or longer if the daemon says so. */
export const READ_PAUSES_MS = [500, 1000, 2000, 4000] as const;
/** The most a pause is lengthened by chance, so reads refused together don't come back together. */
export const READ_JITTER_MS = 250;
/** How long after its first try a read may still start another: a person waits on it. */
export const LAST_READ_MS = 8_000;

type Listeners<T> = Set<(value: T) => void>;

function emit<T>(listeners: Listeners<T>, value: T): void {
  for (const listener of listeners) listener(value);
}

/** Reads a body as the JSON `schema` takes. */
const bodyOf =
  <T>(schema: Schema<T>) =>
  async (res: Response) =>
    readBody(await res.text(), schema);

function adder<T>(listeners: Listeners<T>) {
  return (listener: (value: T) => void) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  };
}

/** The subscription a frame that failed to parse names, when it names one. */
function subOf(data: unknown): number | null {
  if (typeof data !== "object" || data === null || !("sub" in data)) return null;
  return typeof data.sub === "number" ? data.sub : null;
}

export function createClient(env: ClientEnv): Client {
  const frames: Listeners<ViewFrame> = new Set();
  const ups: Listeners<void> = new Set();
  const downs: Listeners<void> = new Set();
  const unpaired: Listeners<Unpaired> = new Set();
  const paired: Listeners<void> = new Set();
  const anotherBuild: Listeners<boolean> = new Set();
  const newPage: Listeners<string | null> = new Set();
  const checked: Listeners<void> = new Set();
  const served: Listeners<string> = new Set();
  const computer: Listeners<string | null> = new Set();

  let socket: Socket | null = null;
  /** Counts sockets, so a late event of an old one is ignored. */
  let socketId = 0;
  let up = false;
  /** Whether the listeners were told the socket is down since it was last up, or since start. */
  let saidDown = false;
  let running = false;
  let stopped = false;
  const retries = createRetry(FIRST_RETRY_MS, () => env.random());
  let retry: number | null = null;
  let heartbeat: number | null = null;
  /** Until when the person counts as sitting at the desktop app, with this page hidden in it. */
  let attendedUntil = 0;
  let steady: number | null = null;
  /** Ends the wait for the health asked as the socket opened. */
  let check: number | null = null;
  /** Whether the daemon's health was asked since the socket was last up. */
  let probedDown = false;
  /** Whether the daemon said this browser isn't paired, since a socket last opened. */
  let isRefused = false;
  let unlisten: (() => void) | null = null;
  /** Ends each read's wait for its next try. */
  const waits = new Set<() => void>();

  /** Tells `listeners`, unless the client was stopped. */
  function tell<T>(listeners: Listeners<T>, value: T): void {
    if (!stopped) emit(listeners, value);
  }

  async function request<T>(
    path: string,
    init: RequestInit | undefined,
    read: (res: Response) => Promise<T>,
    refused = (res: Response, text: string) => refusal(res.status, text),
  ) {
    let res: Response;
    try {
      res = await env.fetch(path, init);
    } catch (err) {
      init?.signal?.throwIfAborted();
      throw err instanceof ProblemError ? err : new ProblemError(UNREACHABLE);
    }
    if (!res.ok) {
      const problem = refused(res, await res.text());
      if (problem.code === "unpaired") {
        isRefused = true;
        tell(unpaired, env.unpairedAs());
      }
      throw new ProblemError(problem);
    }
    return read(res);
  }

  /** Waits `ms`, or until `signal` aborts or the client stops. */
  const wait = (ms: number, signal: AbortSignal | undefined) =>
    new Promise<void>((resolve) => {
      const end = () => {
        env.clearTimeout(timer);
        waits.delete(end);
        signal?.removeEventListener("abort", end);
        resolve();
      };
      const timer = env.setTimeout(end, ms);
      waits.add(end);
      signal?.addEventListener("abort", end);
    });

  async function reading<T>(
    path: string,
    read: (res: Response) => Promise<T>,
    { signal, once = false }: ReadOptions = {},
  ): Promise<T> {
    const init = signal === undefined ? undefined : { signal };
    const lastStart = env.now() + LAST_READ_MS;
    for (const pause of once ? [] : READ_PAUSES_MS) {
      /** The least wait before another try; null where one won't help. */
      let least: number | null = null;
      try {
        return await request(path, init, read, (res, text) => {
          least = againInMs(res);
          return refusal(res.status, text);
        });
      } catch (err) {
        signal?.throwIfAborted();
        if (err instanceof ProblemError && err.problem === UNREACHABLE) least = 0;
        if (least === null || stopped) throw err;
        const waited = Math.max(pause, least) + env.random() * READ_JITTER_MS;
        if (env.now() + waited > lastStart) throw err;
        await wait(waited, signal);
        signal?.throwIfAborted();
        if (stopped) throw err;
      }
    }
    return request(path, init, read);
  }

  const get = <T>(path: string, schema: Schema<T>, options?: ReadOptions) =>
    reading(path, bodyOf(schema), options);

  const act = <T>(path: string, body: object, key: string, schema: Schema<T>) =>
    request(
      path,
      {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ...body, idempotencyKey: key }),
      },
      bodyOf(schema),
    );

  /**
   * Asks the daemon's health: tells whether it is another build, and through `request` that this browser
   * isn't paired, which a socket's upgrade is told but the page can't see.
   */
  function probe(down = false): Promise<void> {
    /** A probe while the socket is down counts once it reached the daemon, whatever it said. */
    const reached = () => {
      if (down && !up) probedDown = true;
    };
    return request("/v1/health", undefined, bodyOf(HealthResponse)).then(
      (health) => {
        reached();
        const { build } = health;
        const isNew = env.build !== null && build !== undefined && build !== env.build;
        tell(newPage, isNew ? build : null);
        tell(anotherBuild, health.protocolId !== env.protocol);
        if (health.page !== undefined) tell(served, health.page);
        tell(computer, health.computerName ?? null);
      },
      (err: unknown) => {
        if (down && err instanceof ProblemError && err.problem === UNREACHABLE) return;
        reached();
        env.log("the daemon's health couldn't be read", err);
      },
    );
  }

  /** Asks the health of the daemon a socket just opened to, and says once its word is in. */
  function checkOpened(): void {
    const id = socketId;
    const done = () => {
      if (id !== socketId || check === null) return;
      env.clearTimeout(check);
      check = null;
      tell(checked, undefined);
    };
    check = env.setTimeout(done, CHECK_MS);
    void probe().then(done);
  }

  function send(frame: ViewClientFrame): void {
    if (up && socket !== null) socket.send(JSON.stringify(frame));
  }

  function sendVisibility(): void {
    send({ type: "visibility", visible: env.visible() || env.now() < attendedUntil });
  }

  function cameOrWent(): void {
    if (env.visible()) attendedUntil = 0;
    sendVisibility();
  }

  /**
   * The person sits at the app, which counts there as this page in sight: they see its number and
   * its notifications. All else goes on as out of sight.
   */
  function attended(isAttended: boolean): void {
    attendedUntil = isAttended ? env.now() + ATTENDED_FOR_MS : 0;
    if (!env.visible()) sendVisibility();
  }

  function beat(): void {
    heartbeat = env.setTimeout(() => {
      if (env.visible()) sendVisibility();
      beat();
    }, VISIBILITY_HEARTBEAT_MS);
  }

  function heard(text: string): void {
    const data = parseJson(text);
    const frame = ViewServerFrame.safeParse(data);
    reach.heard(frame.success && frame.data.type === "pong");
    if (frame.success) {
      if (frame.data.type !== "pong") tell(frames, frame.data);
      return;
    }
    env.log("dropped a views frame this page can't read", frame.error);
    tell(frames, { type: "unreadable", sub: subOf(data) });
  }

  function connect(): void {
    if (retry !== null) env.clearTimeout(retry);
    retry = null;
    const old = socket;
    const id = ++socketId;
    old?.close();
    const mine = () => id === socketId && running;
    let opened = false;
    reach.opening();
    retries.began(env.now());
    socket = env.socket(VIEWS_PATH, {
      begin() {
        if (mine()) reach.began();
      },
      open() {
        if (!mine()) return;
        opened = up = true;
        saidDown = probedDown = isRefused = false;
        reach.opened(false);
        retries.opened();
        steady = env.setTimeout(() => {
          steady = null;
          retries.reset();
        }, STEADY_MS);
        // Asked first, so a daemon that says anything before its answer is one that has none.
        send({ type: "ping" });
        sendVisibility();
        beat();
        checkOpened();
        tell(ups, undefined);
      },
      message(data) {
        if (!mine() || !up) return;
        if (typeof data === "string") heard(data);
      },
      close(code) {
        if (!mine()) return;
        if (reach.lost()) again();
        else lost(code === POLICY_CLOSE);
        if ((!opened || code === POLICY_CLOSE) && !probedDown) void probe(true);
      },
    });
  }

  /** The socket is gone: tell the store. */
  function drop(): void {
    socket = null;
    reach.lost();
    for (const timer of [heartbeat, steady, check]) if (timer !== null) env.clearTimeout(timer);
    heartbeat = steady = check = null;
    if (up || !saidDown) {
      up = false;
      saidDown = true;
      tell(downs, undefined);
    }
  }

  /**
   * The socket closed or was given up: tell the store, and try again soon while the page is shown,
   * unless the daemon closed it on purpose or doesn't know this browser.
   */
  function lost(isCut = false): void {
    drop();
    const seen = env.visible() && !isCut && !isRefused;
    retry = env.setTimeout(connect, retries.wait(env.now(), seen));
  }

  /** Lets go of the socket without waiting for its close, which a dead one's may take minutes. */
  function letGo(then: () => void): void {
    const old = socket;
    socketId++;
    then();
    old?.close();
  }

  /** Opens a fresh socket at once, telling the store if it takes the place of one that was up. */
  function again(): void {
    if (!running) return;
    if (up) letGo(drop);
    retries.reset();
    connect();
  }

  const reach: Reach = createReach(env, {
    ask: () => send({ type: "ping" }),
    late: () => undefined,
    again,
    stuck: () => letGo(() => lost()),
  });

  return {
    get,
    file: (path, most, options) => reading(path, (res) => readFile(res, most), options),
    act,
    async ticket(address) {
      const path = `/v1/files/${address}`;
      const { ticket } = await request(path, { method: "POST" }, bodyOf(FileTicketResponse));
      return ticket;
    },
    async pair(asked) {
      await request(
        "/v1/pairing",
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(asked),
        },
        bodyOf(PairResponse),
      );
      if (!running) return;
      if (up) letGo(drop);
      saidDown = probedDown = isRefused = false;
      retries.reset();
      tell(paired, undefined);
      connect();
    },
    newKey: () => env.newKey(),
    open: ({ sub, gen, view, args }) => send({ type: "open", sub, gen, view, args }),
    close: (sub) => send({ type: "close", sub }),
    onFrame: adder(frames),
    onUp: adder(ups),
    onDown: adder(downs),
    onUnpaired: adder(unpaired),
    onPaired: adder(paired),
    onAnotherBuild: adder(anotherBuild),
    onNewPage: adder(newPage),
    onChecked: adder(checked),
    onServed: adder(served),
    onComputer: adder(computer),
    askHealth() {
      if (up || !probedDown) void probe(!up);
    },
    tryNow: again,
    isUp: () => up,
    start() {
      if (running) return;
      running = true;
      stopped = false;
      saidDown = probedDown = isRefused = false;
      retries.reset();
      const stops = [env.onVisibility(cameOrWent), env.onAttended(attended)];
      unlisten = () => {
        for (const stop of stops) stop();
      };
      reach.start();
      connect();
    },
    stop() {
      if (!running) return;
      running = false;
      stopped = true;
      unlisten?.();
      unlisten = null;
      reach.stop();
      for (const timer of [retry, heartbeat, steady, check]) {
        if (timer !== null) env.clearTimeout(timer);
      }
      retry = heartbeat = steady = check = null;
      for (const end of waits) end();
      const old = socket;
      socket = null;
      if (up) {
        up = false;
        emit(downs, undefined);
      }
      old?.close();
    },
  };
}
