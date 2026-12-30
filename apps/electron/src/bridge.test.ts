import type { DesktopComputers } from "./desktop-bridge.ts";
import { describe, expect, it } from "vitest";
import { type BridgedPage, bridgeTo, isPages } from "./bridge.ts";

const HOME = "http://127.0.0.1:7900";
const NONE: DesktopComputers = { home: { name: "PC", isNamed: true }, others: [] };
const BOX = { id: "box", name: "dev box", destination: "my-box", isAway: false };
const WITH_BOX: DesktopComputers = { ...NONE, others: [BOX] };

type Handler = Parameters<BridgedPage["ipc"]["handle"]>[1];
interface Frame {
  readonly url: string;
  readonly parent: Frame | null;
}
const TOP: Frame = { url: `${HOME}/settings`, parent: null };

/** This computer's page at `origin`, showing `url`, with what it was sent and what was asked of the app. */
function bridged({ origin = HOME, url = `${HOME}/` } = {}) {
  const sent: unknown[] = [];
  const asked: unknown[] = [];
  const handlers = new Map<string, Handler>();
  const events = new Map<string, () => void>();
  const due: (() => void)[] = [];
  const at = { url, origin };
  const page: BridgedPage = {
    ipc: { handle: (channel, handler) => void handlers.set(channel, handler) },
    mainFrame: {
      get url() {
        return at.url;
      },
      send: (channel, what) => void sent.push([channel, what]),
    },
    on: (event, listener) => events.set(event, listener),
  };
  const bridge = bridgeTo(
    page,
    () => at.origin,
    {
      add: (...said) => {
        asked.push(["add", ...said]);
        return Promise.resolve({ kind: "done" });
      },
      edit: (...said) => {
        asked.push(["edit", ...said]);
        return Promise.resolve({ kind: "done" });
      },
      giveUp: () => void asked.push(["give-up"]),
      move: (...said) => void asked.push(["move", ...said]),
      remove: (...said) => void asked.push(["remove", ...said]),
    },
    {
      appVersion: "0.2.0",
      isOld: () => void asked.push("old"),
      after: (_ms, run) => void due.push(run),
    },
  );
  /** Asks as the page's script does, from `frame`; gives what the app throws. */
  const ask = (channel: string, said: readonly unknown[] = [], frame: unknown = TOP) => {
    const handler = handlers.get(channel);
    if (handler === undefined) return `no ${channel}`;
    try {
      Reflect.apply(handler, null, [{ senderFrame: frame }, ...said]);
      return null;
    } catch (error) {
      return String(error);
    }
  };
  /** What the page's script is answered. */
  const answers = (channel: string): unknown => {
    const handler = handlers.get(channel);
    return handler === undefined
      ? `no ${channel}`
      : Reflect.apply(handler, null, [{ senderFrame: TOP }]);
  };
  return {
    bridge,
    answers,
    sent,
    asked,
    at,
    channels: () => [...handlers.keys()],
    ask,
    navigates: () => events.get("did-navigate")?.(),
    loads: () => events.get("did-finish-load")?.(),
    waits: () => due.splice(0).forEach((run) => run()),
  };
}

describe("who may ask", () => {
  it("is Bazhen's page itself, and no frame in it, other address, notice or nothing", () => {
    const frames: readonly (Frame | null)[] = [
      TOP,
      { url: `${HOME}/v1/files/x.html`, parent: TOP },
      { url: "about:srcdoc", parent: TOP },
      { url: "http://127.0.0.1:7901/settings", parent: null },
      { url: "http://127.0.0.1.example.com:7900/", parent: null },
      { url: "data:text/html,x", parent: null },
      { url: "", parent: null },
      null,
    ];
    expect(frames.map((frame) => isPages(frame, HOME))).toEqual([
      true,
      ...Array.from({ length: 7 }, () => false),
    ]);
  });

  it("is no one while the app shows a notice of its own", () => {
    expect(isPages({ url: "data:text/html,x", parent: null }, "")).toBe(false);
  });
});

describe("the bridge", () => {
  it("does what the page asks by name, and has no other names", () => {
    const { ask, asked, channels } = bridged();
    ask("add", ["my-box", null]);
    ask("edit", ["box", "dev box", "me@my-box"]);
    ask("move", ["box", 1]);
    ask("remove", ["box"]);
    ask("give-up");
    expect(asked).toEqual([
      ["add", "my-box", null],
      ["edit", "box", "dev box", "me@my-box"],
      ["move", "box", 1],
      ["remove", "box"],
      ["give-up"],
    ]);
    expect(channels()).toEqual([
      "listen",
      "app-version",
      "add",
      "edit",
      "give-up",
      "move",
      "remove",
    ]);
  });

  it("says the app's version to Bazhen's page, and to no frame in it", () => {
    const { answers, ask } = bridged();
    const said = ask("app-version", [], { url: TOP.url, parent: TOP });
    expect([answers("app-version"), said]).toEqual([
      "0.2.0",
      "Error: only Bazhen's own page may ask this",
    ]);
  });

  it("does nothing for a frame in the page, and tells it nothing", () => {
    const { bridge, ask, asked, sent, channels } = bridged();
    bridge.tell(WITH_BOX);
    const frame = { url: "about:srcdoc", parent: TOP };
    const args = ["box", "dev box", "my-box"];
    const said = channels().map((channel) => ask(channel, args, frame));
    expect(said).toEqual(channels().map(() => "Error: only Bazhen's own page may ask this"));
    expect([asked, sent]).toEqual([[], []]);
  });

  it("does nothing with what it can't read", () => {
    const { ask, asked } = bridged();
    const said = [
      ask("add", [7, null]),
      ask("add", ["my-box"]),
      ask("edit", ["box", null, "my-box"]),
      ask("move", ["box", 0.5]),
      ask("move", ["box", "1"]),
      ask("remove", [{}]),
    ];
    expect(new Set(said)).toEqual(new Set(["Error: the app can't read what was asked"]));
    expect(asked).toEqual([]);
  });

  it("tells the page of the computers once it listens, and then of each change alone", () => {
    const { bridge, ask, sent } = bridged();
    bridge.tell(NONE);
    expect(sent).toEqual([]);
    ask("listen");
    bridge.tell({ ...NONE });
    bridge.tell(WITH_BOX);
    expect(sent).toEqual([
      ["computers", NONE],
      ["computers", WITH_BOX],
    ]);
  });

  it("tells nothing to a page at another address, though it listened before", () => {
    const { bridge, ask, sent, at } = bridged();
    ask("listen");
    at.url = "http://127.0.0.1:7901/";
    bridge.tell(WITH_BOX);
    bridge.open({ what: "add" });
    expect(sent).toEqual([]);
  });

  it("tells the page that takes this one's place all of it, once that listens too", () => {
    const { bridge, ask, sent, asked, navigates } = bridged();
    bridge.tell(WITH_BOX);
    ask("listen");
    navigates();
    // What the page before asked for and has no answer yet is given up.
    expect(asked).toEqual([["give-up"]]);
    bridge.tell(NONE);
    expect(sent).toHaveLength(1);
    ask("listen");
    expect(sent.at(-1)).toEqual(["computers", NONE]);
    expect(sent).toHaveLength(2);
  });

  it("has a dialog opened at once, or once Bazhen's page is there, but no longer wanted never", () => {
    const { bridge, ask, sent, asked, at, navigates, loads, waits } = bridged({
      origin: "",
      url: "data:text/html,x",
    });
    bridge.open({ what: "add" });
    // The notice that Bazhen doesn't run is no old page.
    loads();
    waits();
    expect([sent, asked, bridge.isAwaited()]).toEqual([[], [], true]);
    Object.assign(at, { origin: HOME, url: `${HOME}/` });
    navigates();
    ask("listen");
    expect([sent, bridge.isAwaited()]).toEqual([[["open", { what: "add" }]], false]);
    bridge.open({ what: "edit", id: "box" });
    expect(sent.at(-1)).toEqual(["open", { what: "edit", id: "box" }]);
    navigates();
    bridge.open({ what: "add" });
    bridge.drop();
    ask("listen");
    expect(sent).toHaveLength(2);
  });

  it("keeps what is asked for while the page is on its way out for the next one", () => {
    const { bridge, ask, sent, at, navigates } = bridged();
    ask("listen");
    // A notice of the app's own is about to take the page's place.
    at.origin = "";
    bridge.open({ what: "add" });
    expect([sent, bridge.isAwaited()]).toEqual([[], true]);
    at.origin = HOME;
    navigates();
    ask("listen");
    expect([sent, bridge.isAwaited()]).toEqual([[["open", { what: "add" }]], false]);
  });

  it("says that the page is old where it loaded and never listened, each time it is asked", () => {
    const { bridge, asked, loads, waits } = bridged();
    bridge.open({ what: "add" });
    loads();
    expect(asked).toEqual([]);
    waits();
    bridge.open({ what: "edit", id: "box" });
    expect(asked).toEqual(["old", "old"]);
  });
});
