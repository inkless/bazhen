// @vitest-environment happy-dom
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppKeysProvider } from "../../shell/keys/AppKeys.tsx";
import { NOTHING_SERVED } from "../../shell/keys/bindings.ts";
import { InARoom } from "../../shell/panel-room.fixture.tsx";
import { useAgent } from "../../subjects/agent.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { AgentRoom, type AgentRoomProps } from "./AgentRoom.tsx";
import { NOW, agentBody, wireCard, wireId, wireShell } from "./agent.fixture.ts";
import { LARK, changesOf } from "./changes/changes.fixture.ts";
import { linesAt } from "./changes/comments.fixture.ts";
import { UNSERVED } from "./dock.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** What waits for the room of the agent's page to be given another width. */
const resized = new Set<() => void>();
beforeEach(() =>
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly #wake: () => void;
      constructor(wake: () => void) {
        this.#wake = wake;
      }
      observe(element: HTMLElement) {
        if (element.matches("[data-room]")) resized.add(this.#wake);
      }
      disconnect() {
        resized.delete(this.#wake);
      }
    },
  ),
);

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "/");
});

const AGENT = wireId("agent", 1);

function Live({ size }: Pick<AgentRoomProps, "size">) {
  const live = useAgent(AGENT);
  const card = live.status === "ready" ? live.data.card : null;
  if (live.status !== "ready" || card === null) return null;
  return createElement(AgentRoom, { agent: { ...live.data, card }, size, now: NOW });
}

/** Where the shell draws a screen: a compact window's is in tabs of tabs. */
function placed(size: AgentRoomProps["size"]) {
  const live = createElement(Live, { size });
  if (size !== "compact") return createElement(InARoom, null, live);
  const of = {
    label: "Regions",
    items: [{ id: "screen", label: "Agent" }],
    selected: "screen",
    onSelect: () => undefined,
  };
  const segments = { ...of, mode: "tabs" as const, children: live };
  return createElement(Tabs, of, createElement(SegmentedControl<string>, segments));
}

/** What the daemon answers: the agent's three changed files, and a new shell. */
const answer = (path?: string) =>
  path?.endsWith("/changes") === true
    ? changesOf(LARK)
    : { eventIds: [], terminalId: wireId("term", 19) };

/** A key for the changes, which have none until one is given them. */
const SERVED = {
  ...NOTHING_SERVED,
  app: [
    { id: "changes.toggle", chords: ["mod+e"] },
    { id: "shell.next", chords: ["mod+alt+arrowright"] },
  ],
};

/** Gives the agent's page `width`, as the fleet beside it or the window's edge does. */
function setWidth(width: number) {
  const own = document.querySelector("[data-room]");
  if (own !== null) {
    Object.defineProperty(own, "clientWidth", { configurable: true, get: () => width });
  }
  act(() => {
    for (const wake of resized) wake();
  });
}

/** The room of an agent with two shells, `width` wide. */
function room(width: number, size: AgentRoomProps["size"] = "large", remote = false) {
  const page = mount(answer);
  page.render(
    createElement(
      StreamsContext,
      { value: fakeStreams({ screen: "" }) },
      createElement(AppKeysProvider, { served: SERVED }, placed(size)),
    ),
  );
  const card = wireCard({
    state: "starting",
    terminalId: null,
    harness: "codex",
    ...(remote && { remote: { folder: "/workspace/app" }, canOpenShell: false }),
  });
  act(() =>
    page.fake.view(1, agentBody({ card, shells: [1, 2].map((n) => wireShell(n, null, UNSERVED)) })),
  );
  setWidth(width);
  return {
    stores: page.fake.stores,
    reads: () => page.fake.sent.filter((sent) => sent.type === "get").length,
  };
}

const FIRST_LINE = linesAt(LARK, "docs/merging.md", 0);

const WIDE = 1200;
const NARROW = 700;

/** Puts what stands for a drawn terminal's input in `region`, as none is drawn here, and types in it. */
const typeIn = (region: string) => {
  const host = document.createElement("div");
  host.className = "terminal-host";
  const input = document.createElement("textarea");
  input.className = "xterm-helper-textarea";
  host.append(input);
  document.querySelector(region)?.append(host);
  input.focus();
  return input;
};

/** Leaves a comment on the first line that changed. */
function comment(comments: ReturnType<typeof room>["stores"]["comments"]) {
  comments.open(AGENT, FIRST_LINE);
  comments.write(AGENT, "Why?");
  comments.add(AGENT);
}

const hasDock = () => document.querySelector(".dock") !== null;
const panel = () => document.querySelector<HTMLElement>(".changes");
const shown = () => {
  const full = panel()?.matches("[data-full]");
  return full === undefined ? "hidden" : full ? "full" : "half";
};

const press = (name: string, region = ".terminal-head") =>
  act(async () => {
    const all = [...document.querySelectorAll(`${region} button`)];
    const button = all.find((b) =>
      (b.getAttribute("aria-label") ?? b.textContent).startsWith(name),
    );
    if (!(button instanceof HTMLElement)) throw new Error(`No button "${name}"`);
    button.click();
  });

/** Presses Mod with the key at `code`, as sent where Mod is Ctrl with Shift. */
const chord = (code: string) =>
  act(async () => {
    const init = {
      code,
      key: code,
      ctrlKey: true,
      shiftKey: true,
      altKey: code.startsWith("Arrow"),
    };
    window.dispatchEvent(
      new KeyboardEvent("keydown", { ...init, bubbles: true, cancelable: true }),
    );
  });

const tabs = () => [...document.querySelectorAll<HTMLElement>(".agent-room [role=tab]")];
const picked = () => tabs().findIndex((tab) => tab.getAttribute("aria-selected") === "true");
const pick = (n: number) => act(async () => tabs()[n]?.click());

/** The edge of Changes, and how wide it says they are and can be. */
const edge = () => document.querySelector<HTMLElement>(".changes [role=separator]");
const widths = () =>
  ["now", "min", "max"].map((name) => Number(edge()?.getAttribute(`aria-value${name}`)));

/** Moves the edge a step with an arrow, and lets go of it. */
const nudge = (key: string) =>
  act(async () => {
    for (const type of ["keydown", "keyup"]) {
      edge()?.dispatchEvent(new KeyboardEvent(type, { key, bubbles: true }));
    }
  });

describe("AgentRoom's changes", () => {
  it.each([
    [WIDE, "half"],
    [NARROW, "full"],
  ])("show, in a room %ipx wide, as its %s, and go again", async (width, as) => {
    room(width);
    const seen = [shown()];
    await press("Changes");
    seen.push(shown());
    await press("Changes");
    expect([...seen, shown()]).toEqual(["hidden", as, "hidden"]);
  });

  it("are neither offered nor read for an agent on another computer, nor are its shells", async () => {
    const { reads, stores } = room(WIDE, "large", true);
    act(() => stores.panels.open("changes", false));
    await chord("KeyE");
    const buttons = [...document.querySelectorAll(".terminal-head button")];
    expect([
      shown(),
      hasDock(),
      reads(),
      buttons.filter((b) => /Changes|Shells/u.test(b.textContent)).length,
      stores.panels.current().over,
    ]).toEqual(["hidden", false, 0, 0, null]);
  });

  it("are no tab of an agent on another computer in a compact window", () => {
    room(NARROW, "compact", true);
    expect(tabs().some((tab) => tab.textContent.startsWith("Changes"))).toBe(false);
  });

  it("count the files on their button once they are read, and not before they are shown", async () => {
    const { reads } = room(WIDE);
    const before = reads();
    await press("Changes");
    const button = document.querySelector(".terminal-head [aria-pressed]");
    expect([before, reads(), button?.textContent]).toEqual([0, 1, "Changes 3"]);
  });

  it("take the whole room and give the terminal's half back", async () => {
    room(WIDE);
    await press("Changes");
    await press("Full size", ".changes-head");
    const full = shown();
    await press("Back to its size", ".changes-head");
    expect([full, shown()]).toEqual(["full", "half"]);
  });

  it("have half of the room until their edge is moved, and never the terminal's 60 columns", async () => {
    room(WIDE);
    await press("Changes");
    const seen = [widths()];
    await nudge("ArrowLeft");
    seen.push(widths());
    for (const width of [1000, WIDE]) {
      setWidth(width);
      seen.push(widths());
    }
    expect(seen).toEqual([
      [600, 400, 680],
      [616, 400, 680],
      [480, 400, 480],
      [616, 400, 680],
    ]);
  });

  it("have no edge where they have all of the room", async () => {
    room(WIDE);
    await press("Changes");
    const seen = [edge() !== null];
    await press("Full size", ".changes-head");
    seen.push(edge() !== null);
    expect(seen).toEqual([true, false]);
  });

  it("go beside the terminal once there is the room they had not as they were shown", async () => {
    room(NARROW);
    await press("Changes");
    const seen = [shown()];
    for (const width of [NARROW + 20, WIDE]) {
      setWidth(width);
      seen.push(shown());
    }
    expect(seen).toEqual(["full", "full", "half"]);
  });

  it("step aside as the room beside the terminal goes, and are back with it", async () => {
    room(WIDE);
    await press("Changes");
    const seen = [NARROW, WIDE].map((width) => {
      setWidth(width);
      return shown();
    });
    expect(seen).toEqual(["hidden", "half"]);
  });

  it("stay in the terminal's place as the room grows, where that was asked for", async () => {
    room(WIDE);
    await press("Changes");
    await press("Full size", ".changes-head");
    setWidth(WIDE + 300);
    expect(shown()).toBe("full");
  });

  it("have no other size where there isn't the room beside the terminal", async () => {
    room(NARROW);
    await press("Changes");
    const inside = [...document.querySelectorAll(".changes-head button")];
    expect(inside.map((button) => button.getAttribute("aria-label"))).toEqual([
      null,
      "Hide Changes",
    ]);
  });

  it("come before the terminal, as Tab goes on to them from their button", async () => {
    room(WIDE);
    await press("Changes");
    const order = [...document.querySelectorAll(".changes, .agent-room")];
    expect(order.map((one) => one.classList[0])).toEqual(["changes", "agent-room"]);
  });

  it("leave a terminal typed in as they show and go beside it", async () => {
    room(WIDE);
    const input = typeIn(".docked-room-main");
    await chord("KeyE");
    const beside = [shown(), document.activeElement === input];
    await chord("KeyE");
    expect([beside, shown(), document.activeElement === input]).toEqual([
      ["half", true],
      "hidden",
      true,
    ]);
  });

  it("take focus from a terminal they hide, and give it to the agent's as they go", async () => {
    room(NARROW);
    const agents = typeIn(".docked-room-main");
    await chord("KeyE");
    const isInside = document.activeElement === panel();
    await chord("KeyE");
    expect([isInside, document.activeElement === agents]).toEqual([true, true]);
  });

  it.each([
    ["beside the terminal", WIDE],
    ["in its place", NARROW],
  ])("go by their × %s, and focus goes to the agent's terminal", async (_, width) => {
    room(width);
    const agents = typeIn(".docked-room-main");
    await press("Changes");
    panel()?.focus();
    await press("Hide Changes", ".changes-head");
    expect([shown(), document.activeElement === agents]).toEqual(["hidden", true]);
  });

  it.each([
    ["their button", () => press("Shells")],
    ["their key", () => chord("KeyJ")],
    ["the next one's key", () => chord("ArrowRight")],
    ["a new one's key", () => chord("Backslash")],
  ])("give way to the shells asked for over them by %s", async (_, ask) => {
    room(NARROW);
    await press("Changes");
    const covered = shown();
    await ask();
    expect([covered, shown(), hasDock()]).toEqual(["full", "hidden", true]);
  });

  it("go back beside the terminal, where there is the room, as a shell is asked for", async () => {
    room(WIDE);
    await press("Changes");
    await press("Full size", ".changes-head");
    await press("Shells");
    expect([shown(), hasDock()]).toEqual(["half", true]);
  });

  it("are a tab after the agent's own in a compact window, until another is picked", async () => {
    room(390, "compact");
    const names = tabs().length;
    await pick(1);
    const seen = [picked(), panel() !== null];
    await pick(2);
    expect([names, seen, picked(), panel()]).toEqual([4, [1, true], 2, null]);
  });

  it.each([
    ["in its place", NARROW, false],
    ["beside it", WIDE, true],
  ])("bring the agent's terminal forward as comments are sent %s", async (_, width, stays) => {
    const { comments } = room(width).stores;
    await press("Changes");
    act(() => comment(comments));
    await press("Send to", ".changes-bar");
    expect(panel() !== null).toBe(stays);
  });

  it("bring the agent's own tab forward as comments are sent, and not the shell's last shown", async () => {
    const { comments } = room(390, "compact").stores;
    await pick(2);
    const shell = picked();
    await pick(1);
    const changes = picked();
    act(() => comment(comments));
    await press("Send to", ".changes-bar");
    expect([shell, changes, picked(), panel()]).toEqual([2, 1, 0, null]);
  });

  it("have no other size as a compact window's tab", async () => {
    room(390, "compact");
    await pick(1);
    const inside = [...document.querySelectorAll(".changes-head button")];
    expect(inside.map((button) => button.textContent)).toEqual(["Reload"]);
  });
});
