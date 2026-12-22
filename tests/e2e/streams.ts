import type { Page } from "@playwright/test";

/**
 * Passes every terminal stream the page opens through the test. `silenceNewest` cuts the latest
 * both ways, as a laptop's socket is after it sleeps: open as far as the page can tell, reaching
 * nothing. `endNewest` ends the latest as the daemon does when it loses the terminal's stream
 * while the terminal lives on: an `ended` frame, `disconnected`, then the close. `holdNewest`
 * keeps what the daemon sends on the latest from the page, as a slow link would, and `holdNew`
 * does so on each stream opened from then on, until the newest's `release` lets it through in
 * order, all of it or up to and including its first frame of a type. `saidOnNewest` and
 * `heldOnNewest` are the types of the frames the page sent on the latest, and of those held on it.
 */
export async function routeStreams(page: Page) {
  type Message = string | Buffer;
  const typeOf = (message: Message) =>
    typeof message === "string" ? String(Reflect.get(Object(JSON.parse(message)), "type")) : "";
  const streams: {
    silent: boolean;
    held: Message[] | undefined;
    said: string[];
    end: () => Promise<void>;
    release: (through?: string) => void;
  }[] = [];
  let holdingNew = false;
  await page.routeWebSocket(/\/v1\/terminals\//, (ws) => {
    const server = ws.connectToServer();
    const stream = {
      silent: false,
      held: holdingNew ? ([] as Message[]) : undefined,
      said: [] as string[],
      end: async () => {
        stream.silent = true;
        ws.send(JSON.stringify({ type: "ended", reason: "disconnected" }));
        await Promise.all([ws.close(), server.close()]);
      },
      release: (through?: string) => {
        const held = stream.held ?? [];
        const upTo = through === undefined ? -1 : held.findIndex((m) => typeOf(m) === through);
        if (through !== undefined && upTo < 0) throw new Error(`no ${through} frame is held`);
        const passed = upTo < 0 ? held.splice(0) : held.splice(0, upTo + 1);
        if (upTo < 0) stream.held = undefined;
        for (const message of passed) ws.send(message);
      },
    };
    streams.push(stream);
    ws.onMessage((message) => {
      stream.said.push(typeOf(message));
      return stream.silent || server.send(message);
    });
    server.onMessage((message) => {
      if (stream.silent) return;
      if (stream.held === undefined) ws.send(message);
      else stream.held.push(message);
    });
    // A dead socket's close never reaches the daemon either: it keeps the attachment, whose
    // pings the test's own connection goes on answering.
    ws.onClose(() => stream.silent || server.close());
    server.onClose(() => ws.close());
  });
  const newest = () => {
    const stream = streams.at(-1);
    if (stream === undefined) throw new Error("the page opened no terminal stream");
    return stream;
  };
  return {
    count: () => streams.length,
    silenceNewest: () => {
      newest().silent = true;
    },
    endNewest: () => newest().end(),
    holdNewest: () => {
      newest().held = [];
      return newest().release;
    },
    holdNew: () => {
      holdingNew = true;
      return (through?: string) => {
        if (through === undefined) holdingNew = false;
        newest().release(through);
      };
    },
    saidOnNewest: () => (streams.length === 0 ? [] : newest().said),
    heldOnNewest: () => (newest().held ?? []).map(typeOf),
  };
}
