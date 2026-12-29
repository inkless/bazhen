import { type StreamServerFrame, parseJson, withoutEventReports } from "@bazhen/protocol/web";
import { SAY_WHY_AFTER_MS, type StreamEnv } from "../client/terminal-stream.ts";

const PROTOCOL = "a-story";
const ATTACHMENT = "att_0123456789ab7000800000000000000a";

/** What a fake daemon does with the one terminal it holds. */
export interface Scene {
  /** What is on the terminal's screen as a view attaches. */
  readonly screen: string;
  /** The terminal's grid, its driver's; without it, the size the view says hello with. */
  readonly grid?: { readonly cols: number; readonly rows: number };
  /** The device of another view that drives, or null when none does; without it, this view drives. */
  readonly drivenFrom?: string | null;
  /**
   * What comes after the view has attached: its socket lost for good, or a last frame, which an
   * `unavailable` error also answers every later try with.
   */
  readonly after?: "lost" | StreamServerFrame;
}

const typeOf = (data: string): unknown => Reflect.get(Object(parseJson(data)), "type");

/** Every size asked for, with the path of the stream it was asked on. */
const rooms: { path: string; room: string }[] = [];

const asked = (path: string, frame: unknown) => {
  const { cols, rows } = Object(frame);
  const room = `${cols}x${rows}`;
  rooms.push({ path, room });
  Reflect.set(globalThis, "storyRooms", rooms);
  Reflect.set(globalThis, "storyRoom", room);
};

/** What ends each timer that a stream of a fake daemon has running. */
const running = new Map<number, () => void>();

/**
 * A view off the page keeps its stream for minutes, so unmounting it ends none of these. After each
 * test `tests/support/fast-check-setup.ts` does, by `storyEnds`: a story loads this file in a
 * browser, where there is no Vitest to ask.
 */
Reflect.set(globalThis, "storyEnds", () => {
  for (const end of running.values()) end();
  running.clear();
});

function startTimer(run: () => void, ms: number): number {
  // The clock it was started on, which a test may since have put back.
  const clear = window.clearTimeout.bind(window);
  const timer = window.setTimeout(() => {
    running.delete(timer);
    run();
  }, ms);
  running.set(timer, () => clear(timer));
  return timer;
}

function endTimer(timer: number): void {
  running.delete(timer);
  window.clearTimeout(timer);
}

/**
 * Streams over a fake daemon, as a real one answers: a hello with a snapshot, an engage with the
 * lease, which a view that is hidden gives up, and what a driver types with its echo. A test reads
 * what a view sent the program, and when it asked for the lease, from `storySent`, the size it last
 * asked for from `storyRoom`, and how many streams were opened and closed from `storyStreams`.
 * `storyPrints` has every program print, and `storyDrops` loses every socket, which a view opens
 * again. `storyTaken` has another view take the lease.
 */
export function fakeStreams(scene: Scene): StreamEnv {
  const streams = { opened: 0, closed: 0 };
  const prints = new Set<(text: string) => void>();
  const drops = new Set<() => void>();
  const sent: string[] = [];
  let clock = 0;
  return {
    socket(path, events) {
      // A stuck view's wait is over by its second try, so a story needn't sit it out.
      if (streams.opened > 0 && scene.after !== undefined) clock += SAY_WHY_AFTER_MS;
      Reflect.set(globalThis, "storySent", sent);
      Reflect.set(globalThis, "storyStreams", streams);
      const say = (...frames: StreamServerFrame[]) => {
        for (const frame of frames) events.message(JSON.stringify(frame));
      };
      let driver = scene.drivenFrom === undefined;
      let epoch = 1;
      const lease = (): StreamServerFrame => {
        const from = driver ? null : (scene.drivenFrom ?? null);
        return {
          type: "lease",
          driver,
          epoch,
          driven: from !== null,
          ...(from === null ? {} : { driverDevice: from }),
        };
      };
      const greet = (hello: unknown) => {
        asked(path, hello);
        const { after } = scene;
        if (streams.opened > 1 && typeof after === "object" && after.type === "error") {
          return say(after);
        }
        const { cols, rows } = scene.grid ?? {
          cols: Number(Reflect.get(Object(hello), "cols")),
          rows: Number(Reflect.get(Object(hello), "rows")),
        };
        say(
          { type: "snapshot_start", historyLines: 500 },
          { type: "geometry", cols, rows },
          lease(),
        );
        events.message(new TextEncoder().encode(scene.screen));
        say(
          { type: "snapshot_end" },
          { type: "attached", attachmentId: ATTACHMENT, resumeToken: "again" },
        );
        if (scene.after === "lost") events.close(1006);
        else if (scene.after !== undefined) say(scene.after);
      };
      const print = (text: string) => events.message(new TextEncoder().encode(text));
      prints.add(print);
      Reflect.set(globalThis, "storyPrints", (text: string) => {
        for (const each of prints) each(text);
      });
      const drop = () => {
        prints.delete(print);
        events.close(1006);
      };
      drops.add(drop);
      Reflect.set(globalThis, "storyDrops", () => {
        const open = [...drops];
        drops.clear();
        for (const each of open) each();
      });
      Reflect.set(globalThis, "storyTaken", () => {
        driver = false;
        epoch += 1;
        say(lease());
      });
      streams.opened += 1;
      // One that was lost is lost for good.
      if (scene.after !== "lost" || streams.opened === 1) queueMicrotask(() => events.open());
      return {
        send(data) {
          if (typeof data !== "string") {
            sent.push(new TextDecoder().decode(data));
            // A program reads a focus report and doesn't echo it.
            const typed = withoutEventReports(new TextDecoder().decode(data));
            if (driver && typed !== "") events.message(new TextEncoder().encode(typed));
            return;
          }
          const type = typeOf(data);
          if (type === "hello") greet(parseJson(data));
          else if (type === "resize") asked(path, parseJson(data));
          else if (type === "ping") say({ type: "pong" });
          else if (type === "shown") {
            if (Reflect.get(Object(parseJson(data)), "shown") === true || !driver) return;
            driver = false;
            say(lease());
          } else if (type === "engage") {
            sent.push("<engage>");
            driver = true;
            epoch += 1;
            const granted = lease();
            // A socket answers no sooner than its send returns.
            queueMicrotask(() => say(granted));
          }
        },
        close() {
          drops.delete(drop);
          if (prints.delete(print)) streams.closed += 1;
        },
      };
    },
    now: () => clock,
    random: () => 0,
    setTimeout: startTimer,
    clearTimeout: endTimer,
    visible: () => true,
    onVisibility: () => () => undefined,
    onOnline: () => () => undefined,
    tell: () => undefined,
    onNews: () => () => undefined,
    cutOff: () => undefined,
    protocol: PROTOCOL,
    log: () => undefined,
  };
}

/** `text` in UTF-8, or bytes, in base64. */
export function base64(text: string | Uint8Array): string {
  const bytes = typeof text === "string" ? new TextEncoder().encode(text) : text;
  return btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""));
}
