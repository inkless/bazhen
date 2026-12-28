import type { ClientEnv, SocketEvents } from "./client.ts";
import { company } from "./reach.ts";

export const PAGE = "page-protocol";
/** The build the page is of. */
export const BUILD = "page-build";

interface FakeSocket {
  path: string;
  events: SocketEvents;
  /** Each frame sent: a text one as its JSON, a binary one as the text it holds. */
  sent: unknown[];
  closed: boolean;
}

/** A page with no network and no real time: timers run when `advance` reaches them. */
export function fakePage(health: () => Response = () => healthOf(PAGE)) {
  let clock = 1_000;
  let nextTimer = 0;
  const timers = new Map<number, { at: number; run: () => void }>();
  const sockets: FakeSocket[] = [];
  const requests: { path: string; init: RequestInit | undefined }[] = [];
  const visibility = new Set<() => void>();
  const online = new Set<() => void>();
  const attended = new Set<(isAttended: boolean) => void>();
  const page = {
    visible: true,
    random: 0,
    /** Whether a socket waits for a pass before it begins, which the test then says. */
    waitsForPass: false,
    /** Whether the daemon answers each ping, as one that is reached does. */
    answers: false,
    routes: new Map<string, () => Response>(),
  };
  page.routes.set("/v1/health", health);
  let keys = 0;
  const env: ClientEnv = {
    ...company(),
    fetch: (path, init) => {
      requests.push({ path, init });
      const route = page.routes.get(path);
      return route === undefined
        ? Promise.reject(new TypeError("fetch failed"))
        : Promise.resolve(route());
    },
    socket: (path, events) => {
      const socket: FakeSocket = { path, events, sent: [], closed: false };
      sockets.push(socket);
      if (!page.waitsForPass) events.begin();
      return {
        send: (data) => {
          socket.sent.push(
            typeof data === "string" ? JSON.parse(data) : new TextDecoder().decode(data),
          );
          if (page.answers && data === '{"type":"ping"}') events.message('{"type":"pong"}');
        },
        close: () => {
          socket.closed = true;
        },
      };
    },
    unpairedAs: () => "new",
    now: () => clock,
    random: () => page.random,
    setTimeout: (run, ms) => {
      timers.set(++nextTimer, { at: clock + ms, run });
      return nextTimer;
    },
    clearTimeout: (timer) => timers.delete(timer),
    visible: () => page.visible,
    onVisibility: (listener) => {
      visibility.add(listener);
      return () => visibility.delete(listener);
    },
    onOnline: (listener) => {
      online.add(listener);
      return () => online.delete(listener);
    },
    onAttended: (listener) => {
      attended.add(listener);
      return () => attended.delete(listener);
    },
    newKey: () => `key-${++keys}`,
    protocol: PAGE,
    build: BUILD,
    log: () => undefined,
  };
  /** Moves the clock on by `ms`, running each timer that falls due on the way, in order; one already overdue runs late. */
  const advance = (ms: number) => {
    const end = clock + ms;
    for (;;) {
      const due = [...timers]
        .filter(([, t]) => t.at <= end)
        .toSorted(([, a], [, b]) => a.at - b.at)[0];
      if (due === undefined) break;
      timers.delete(due[0]);
      clock = Math.max(clock, due[1].at);
      due[1].run();
    }
    clock = end;
  };
  /** Moves the clock on by `ms` with no timer running: the machine slept. */
  const sleep = (ms: number) => {
    clock += ms;
  };
  const at = (index: number) => {
    const socket = sockets.at(index);
    if (socket === undefined) throw new Error(`no socket at ${index}`);
    return socket;
  };
  const last = () => at(-1);
  return {
    env,
    page,
    sockets,
    requests,
    advance,
    sleep,
    last,
    at,
    show: (visible: boolean) => {
      page.visible = visible;
      for (const listener of visibility) listener();
    },
    attend: (isAttended: boolean) => {
      for (const listener of attended) listener(isAttended);
    },
    goOnline: () => {
      for (const listener of online) listener();
    },
    timers: () => timers.size,
  };
}

/** The health of a daemon; `build` is the one of the page it serves. */
export function healthOf(
  protocolId: string,
  page?: string,
  computerName?: string,
  build?: string,
): Response {
  const said = { appVersion: "1", protocolId, runtimes: [], status: "ok", page, computerName };
  return Response.json({ ...said, build });
}
