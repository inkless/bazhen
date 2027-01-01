// @vitest-environment happy-dom
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AppKeysProvider } from "../../shell/keys/AppKeys.tsx";
import { NOTHING_SERVED } from "../../shell/keys/bindings.ts";
import { InARoom } from "../../shell/panel-room.fixture.tsx";
import { followPresses } from "../../shell/terminal-focus.ts";
import { type ShellRow, useAgent } from "../../subjects/agent.ts";
import { keepLastRoom } from "../../terminal/last-room.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { AgentRoom, type AgentRoomProps } from "./AgentRoom.tsx";
import { NOW, agentBody, wireCard, wireId, wireShell } from "./agent.fixture.ts";
import { UNSERVED } from "./dock.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
const resized = new Set<() => void>();
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
  resized.clear();
  document.documentElement.removeAttribute("data-keyboard");
  window.history.replaceState(null, "", "/");
});

const AGENT = wireId("agent", 1);
const CARD = wireCard({ state: "starting", terminalId: null });
/** The shell every open and restart answers. */
const NEW = 9;
const opened = () => ({ eventIds: [], terminalId: wireId("term", 10 + NEW) });

/** The columns a shell was asked for with. */
const colsOf = ({ body }: { body?: unknown }): unknown => Reflect.get(Object(body), "cols");

/** A shell named "shell n", with no terminal to draw. */
const shell = (n: number, over: Partial<ShellRow> = {}) =>
  wireShell(n, null, { ...UNSERVED, ...over });

/** The room of the agent as its view tells of it, once it does. */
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

/** Keys for what has no default in a tab: closing a shell, and the steps from one to the next. */
const KEYED = {
  ...NOTHING_SERVED,
  app: [
    { id: "shell.close", chords: ["mod+w"] },
    { id: "shell.previous", chords: ["mod+alt+arrowleft"] },
    { id: "shell.next", chords: ["mod+alt+arrowright"] },
  ],
};

/** The room with `shells`, of `count` in all, over a client that answers as `answer` says. */
function room(
  shells: ShellRow[],
  {
    size = "large",
    answer = opened,
    count,
  }: { size?: AgentRoomProps["size"]; answer?: () => unknown; count?: number } = {},
) {
  const page = mount(answer);
  const streams = fakeStreams({ screen: "" });
  const list = (rows: ShellRow[], all = rows.length, card = CARD) =>
    act(() => page.fake.view(1, agentBody({ card, shells: rows, fields: { shellCount: all } })));
  const resizeWindow = (to: AgentRoomProps["size"]) =>
    page.render(
      createElement(
        StreamsContext,
        { value: streams },
        createElement(AppKeysProvider, { served: KEYED }, placed(to)),
      ),
    );
  resizeWindow(size);
  list(shells, count);
  const posts = () => page.fake.sent.flatMap((s) => (s.type === "act" ? [s] : []));
  return { list, posts, resizeWindow, streams, theme: page.fake.stores.theme };
}

const press = (name: string) =>
  act(async () => {
    const all = [...document.querySelectorAll("button")];
    const button = all.find((b) => (b.getAttribute("aria-label") ?? b.textContent) === name);
    if (button === undefined) throw new Error(`No button "${name}"`);
    button.focus();
    button.click();
  });

const tabs = () => [...document.querySelectorAll<HTMLElement>(".agent-room [role=tab]")];
const picked = () =>
  tabs()
    .find((tab) => tab.getAttribute("aria-selected") === "true")
    ?.querySelector(".tab-label")?.textContent;
const pick = (n: number) => act(async () => tabs()[n]?.click());

/** Presses Mod with the key at `code`, as sent where Mod is Ctrl with Shift. */
/** Presses `code` with Ctrl and Shift, and an arrow with Alt too. */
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

/** Puts what stands for a drawn terminal's input in `region`, as none is drawn here. */
const terminalIn = (region: string) => {
  const host = document.createElement("div");
  host.className = "terminal-host";
  const input = document.createElement("textarea");
  input.className = "xterm-helper-textarea";
  host.append(input);
  document.querySelector(region)?.append(host);
  return input;
};

const hasDock = () => document.querySelector(".dock") !== null;
/** Where the dock stands, whether it has the whole room, and whether for want of any other. */
const layout = () => {
  const dock = document.querySelector<HTMLElement>(".dock");
  if (dock === null) return null;
  const { place, full, over } = dock.dataset;
  return { place, isFull: full === "true", isOver: over === "true" };
};
const corner = () =>
  [...document.querySelectorAll(".dock .panel-corner button")].map((b) =>
    b.getAttribute("aria-label"),
  );

describe("AgentRoom", () => {
  it.each([
    ["large", "light", "dark"],
    ["compact", "dark", "light"],
  ] as const)(
    "follows the page in a %s room after a %s terminal closes",
    async (size, saved, current) => {
      const { list, theme } = room([], { size });
      list([], 0, wireCard({ state: "closed", theme: saved }));
      const shown = async (look: typeof saved) => {
        await act(async () => theme.told({ theme: look, look, colours: "bazhen" }));
        return [
          ...document.querySelectorAll<HTMLElement>(
            ".agent-well, .agent-tabs, [data-terminal]:has(> .terminal-head)",
          ),
        ].map((part) => part.dataset.terminal);
      };
      expect([await shown(current), await shown(saved)]).toEqual([
        [current, current],
        [saved, saved],
      ]);
    },
  );

  it("opens one shell however often it is asked", async () => {
    const { promise, resolve } = Promise.withResolvers<unknown>();
    const { posts } = room([], { answer: () => promise });
    await press("+ Shell here");
    await chord("Backslash");
    const sent = posts().map(({ path, body }) => [path, body]);
    await act(async () => resolve(opened()));
    expect(sent).toEqual([["/v1/shells", { linkedAgentId: AGENT }]]);
  });

  it("opens a shell at the room the page last gave a terminal", async () => {
    const { posts, streams } = room([]);
    keepLastRoom(streams, { cols: 132, rows: 43 });
    await press("+ Shell here");
    expect(posts().map(({ body }) => body)).toEqual([
      { linkedAgentId: AGENT, cols: 132, rows: 43 },
    ]);
  });

  it("shows a new shell once it is listed, and the one before until then and after it", async () => {
    const { list } = room([shell(1), shell(2)]);
    await pick(1);
    await press("+ Shell here");
    const seen = [picked()];
    list([shell(1), shell(2), shell(NEW)]);
    seen.push(picked());
    list([shell(1), shell(2)]);
    seen.push(picked());
    expect(seen).toEqual(["shell 2", "shell 9", "shell 2"]);
  });

  it("goes to the page of a new shell past the most that are listed", async () => {
    const { list } = room([shell(1)]);
    await press("+ Shell here");
    const before = window.location.pathname;
    list([shell(1)], 2);
    expect([before, window.location.pathname]).toEqual(["/", `/shells/${wireId("term", 19)}`]);
  });

  it.each([
    ["focuses its terminal", [], true],
    ["leaves focus with someone who has pressed a key since", ["KeyA"], false],
  ])("on the page of a new shell that isn't listed, %s", async (_, pressed, focused) => {
    const stop = followPresses();
    const { promise, resolve } = Promise.withResolvers<unknown>();
    const { list } = room([shell(1)], { count: 101, answer: () => promise });
    await press("+ Shell here");
    for (const code of pressed) window.dispatchEvent(new KeyboardEvent("keydown", { code }));
    await act(async () => resolve(opened()));
    list([shell(1)], 102);
    const input = terminalIn("body");
    input.parentElement?.setAttribute("data-terminal-id", opened().terminalId);
    await act(() => new Promise<void>((done) => void setTimeout(done)));
    const isFocused = document.activeElement === input;
    stop();
    input.parentElement?.remove();
    expect([window.location.pathname, isFocused]).toEqual([
      `/shells/${opened().terminalId}`,
      focused,
    ]);
  });

  it("asks again just as it did for a shell whose answer was lost, and afresh next", async () => {
    const replies = [() => Promise.reject(new Error("away")), opened, opened];
    const { posts, streams } = room([], { answer: () => replies.shift()?.() });
    keepLastRoom(streams, { cols: 80, rows: 24 });
    await press("+ Shell here");
    keepLastRoom(streams, { cols: 132, rows: 43 });
    await press("+ Shell here");
    await press("+ Shell here");
    const keys = posts().map(({ key }) => key);
    expect([posts().map(colsOf), keys[0] === keys[1], keys[1] === keys[2]]).toEqual([
      [80, 80, 132],
      true,
      false,
    ]);
  });

  it("asks afresh, at the room there is by then, for a shell the daemon refused", async () => {
    const problem = { code: "terminal_limit", message: "too many are open" };
    const refuse = () => Promise.reject(Object.assign(new Error("full"), { problem }));
    const replies = [refuse, opened];
    const { posts, streams } = room([], { answer: () => replies.shift()?.() });
    keepLastRoom(streams, { cols: 80, rows: 24 });
    await press("+ Shell here");
    keepLastRoom(streams, { cols: 132, rows: 43 });
    await press("+ Shell here");
    const [first, second] = posts().map(({ key }) => key);
    expect([posts().map(colsOf), first === second]).toEqual([[80, 132], false]);
  });

  it("says a shell couldn't be opened for an agent with no name by its project", async () => {
    const { list } = room([], { answer: () => Promise.reject(new Error("full")) });
    list([], 0, { ...CARD, name: "" });
    await press("+ Shell here");
    const called = `lark (${AGENT.slice(-6)})`;
    expect([
      document.querySelector("h1")?.textContent,
      document.querySelector(".toast")?.textContent?.includes(`for ${called}.`),
    ]).toEqual([called, true]);
  });

  it("shows the shell a lost one was restarted as", async () => {
    const { list } = room([shell(1), shell(2, { state: "lost", needsRestart: null })]);
    await pick(1);
    await press("Restart");
    list([shell(1), shell(NEW)]);
    expect(picked()).toBe("shell 9");
  });

  it("counts the shells it doesn't list, in the dock and on the button", () => {
    room([shell(1)], { count: 4 });
    expect([
      document.querySelector(".dock-unlisted")?.textContent,
      [...document.querySelectorAll(".terminal-head [aria-pressed]")].map((b) => b.textContent),
    ]).toEqual(["3 more not shown", ["Changes", "Shells 4"]]);
  });

  it("asks of the program a refused close found running", async () => {
    const id = wireId("term", 11);
    const problem = {
      code: "busy",
      message: "vim is running",
      busy: [{ terminalId: id, program: "vim" }],
    };
    const { posts } = room([shell(1)], {
      answer: () => Promise.reject(Object.assign(new Error("busy"), { problem })),
    });
    await press("Close shell 1");
    const question = document.querySelector("[role=alertdialog]")?.getAttribute("aria-label");
    expect([question, posts().map(({ path }) => path)]).toEqual([
      "vim is still running in shell 1. Closing the shell stops it.",
      [`/v1/shells/${id}/close`],
    ]);
  });

  it("keeps the dock hidden in a medium window until it is asked for", async () => {
    room([shell(1)], { size: "medium" });
    const before = hasDock();
    await press("Shells 1");
    expect([before, hasDock()]).toEqual([false, true]);
  });

  it("gives focus in the dock to the button that hides it where the agent has no terminal", async () => {
    room([shell(1)]);
    terminalIn(".dock").focus();
    // As a press leaves focus where it was, and the dock takes it along.
    const button = [...document.querySelectorAll("button")].find(
      ({ textContent }) => textContent === "Shells 1",
    );
    await act(async () => button?.click());
    expect([hasDock(), document.activeElement?.textContent]).toEqual([false, "Shells 1"]);
  });

  it("moves focus to the agent's terminal as a tap on the button takes the dock away", async () => {
    const stop = followPresses();
    room([shell(1)]);
    const own = terminalIn(".docked-room-main");
    window.dispatchEvent(new PointerEvent("pointerdown", { pointerType: "touch" }));
    await press("Shells 1");
    stop();
    expect([hasDock(), document.activeElement === own]).toEqual([false, true]);
  });

  it("hides the dock from its ×, closing no shell, and goes back to the agent's terminal", async () => {
    const { posts } = room([shell(1), shell(2)]);
    const own = terminalIn(".docked-room-main");
    terminalIn(".dock").focus();
    const hide = document.querySelector<HTMLElement>('.dock [aria-label="Hide Shells"]');
    await act(async () => hide?.click());
    const hidden = [hasDock(), document.activeElement === own];
    await press("Shells 2");
    expect([hidden, tabs().length, posts()]).toEqual([[false, true], 2, []]);
  });
});

/** What `dock.css` gives a room, which nothing here reads. */
const LEAST = [
  ["--agent-least", 200],
  ["--dock-least", 150],
] as const;

/** Gives the room `width` and `height`, and answers what gives it others. */
function sized(width: number, height: number) {
  const now = { width, height };
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly #wake: () => void;
      constructor(wake: () => void) {
        this.#wake = wake;
      }
      observe(element: HTMLElement) {
        if (!element.matches(".agent-room, [data-room]")) return;
        resized.add(this.#wake);
      }
      unobserve() {}
      disconnect() {
        resized.delete(this.#wake);
      }
    },
  );
  const of = (side: "width" | "height") => ({ configurable: true, get: () => now[side] });
  return {
    /** Lays the room out: its own element is measured, which nothing here does. */
    laidOut: () => {
      const element = document.querySelector<HTMLElement>(".agent-room");
      if (element === null) throw new Error("No room is drawn");
      for (const page of document.querySelectorAll("[data-room]")) {
        Object.defineProperty(page, "clientWidth", of("width"));
      }
      Object.defineProperties(element, { clientWidth: of("width"), clientHeight: of("height") });
      for (const [name, px] of LEAST) element.style.setProperty(name, `${px}px`);
    },
    resize: (w: number, h: number) =>
      act(async () => {
        Object.assign(now, { width: w, height: h });
        for (const wake of resized) wake();
      }),
  };
}

/** A room of `shells` with the height for both terminals, and what gives it another size. */
function tallRoom(shells: ShellRow[]) {
  const { laidOut, resize } = sized(1000, 800);
  room(shells);
  laidOut();
  return resize;
}

const only = () => document.querySelector<HTMLElement>(".agent-room")?.dataset["only"];
const shellsButton = () =>
  [...document.querySelectorAll(".terminal-head [aria-pressed]")]
    .find((button) => button.textContent?.startsWith("Shells"))
    ?.getAttribute("aria-pressed");

describe("AgentRoom in a short window", () => {
  it("puts the dock away in a room too short for both, and back under the terminal after", async () => {
    const resize = tallRoom([shell(1)]);
    const seen = [];
    for (const height of [800, 300, 800]) {
      await resize(1000, height);
      seen.push([layout(), shellsButton()]);
    }
    const under = { place: "bottom", isFull: false, isOver: false };
    expect(seen).toEqual([
      [under, "true"],
      [null, "false"],
      [under, "true"],
    ]);
  });

  it("shows the dock over the terminal as it is asked for, until there is room for both", async () => {
    const resize = tallRoom([shell(1)]);
    await resize(1000, 300);
    await press("Shells 1");
    const seen = [layout(), corner()];
    await resize(1000, 800);
    await resize(1000, 300);
    seen.push(layout());
    expect(seen).toEqual([
      { place: "bottom", isFull: true, isOver: true },
      ["Move to the right", "Hide Shells"],
      null,
    ]);
  });

  it("shows only the terminal typed in while the soft keyboard is up, and then both", async () => {
    const resize = tallRoom([shell(1)]);
    terminalIn(".dock").focus();
    document.documentElement.setAttribute("data-keyboard", "");
    await resize(1000, 300);
    const seen = [only()];
    document.documentElement.removeAttribute("data-keyboard");
    await resize(1000, 800);
    seen.push(only());
    expect(seen).toEqual(["shell", undefined]);
  });

  it("picks the tab of the shell typed in as the window becomes compact", () => {
    const { resizeWindow } = room([shell(1), shell(2)]);
    terminalIn(".dock").focus();
    resizeWindow("compact");
    expect(picked()).toBe("shell 1");
  });

  it("picks the agent's tab as the window becomes compact, and the dock's shell again after", async () => {
    const { resizeWindow } = room([shell(1), shell(2)]);
    await pick(1);
    terminalIn(".docked-room-main").focus();
    resizeWindow("compact");
    const seen = [picked()];
    resizeWindow("large");
    expect([...seen, picked()]).toEqual(["agent @lark-3", "shell 2"]);
  });

  it("keeps the shell picked as the window becomes compact with nothing typed in", async () => {
    const { resizeWindow } = room([shell(1), shell(2)]);
    await pick(0);
    resizeWindow("compact");
    expect(picked()).toBe("shell 1");
  });

  it("picks nothing for a room opened after another of its agent's was left", async () => {
    room([shell(1)]);
    terminalIn(".dock").focus();
    await act(async () => unmount());
    room([shell(1)], { size: "compact" });
    expect(picked()).toBe("agent @lark-3");
  });

  it("fits the room again as a tablet's keyboard is taken off, which adds the key bar", async () => {
    const resize = tallRoom([shell(1)]);
    await resize(1000, 400);
    const seen = [hasDock()];
    await act(async () => {
      const element = document.querySelector<HTMLElement>(".agent-room");
      element?.style.setProperty("--agent-least", "300px");
      element?.setAttribute("data-key-bar", "true");
    });
    expect([...seen, hasDock()]).toEqual([true, false]);
  });

  it("keeps the shell picked in a compact window that changes size", async () => {
    const { laidOut, resize } = sized(500, 800);
    room([shell(1)], { size: "compact" });
    laidOut();
    await pick(2);
    await resize(800, 100);
    expect(picked()).toBe("shell 1");
  });
});

/** Whether Shells and Changes are there. */
const shown = () => [hasDock(), document.querySelector(".changes") !== null];
const edge = () => document.querySelector(".dock > [role=separator]")?.getAttribute("aria-label");

describe("AgentRoom's Shells", () => {
  it("move to the right and back, and get the whole room, the terminal drawn once", async () => {
    const resize = tallRoom([shell(1)]);
    await resize(1000, 800);
    const own = terminalIn(".docked-room-main").parentElement;
    const seen = [];
    for (const name of [
      "Move to the right",
      "Full size",
      "Back to its size",
      "Move to the bottom",
    ]) {
      await press(name);
      seen.push([layout(), document.querySelector(".docked-room-main .terminal-host") === own]);
    }
    expect(seen).toEqual([
      [{ place: "right", isFull: false, isOver: false }, true],
      [{ place: "right", isFull: true, isOver: false }, true],
      [{ place: "right", isFull: false, isOver: false }, true],
      [{ place: "bottom", isFull: false, isOver: false }, true],
    ]);
  });

  it("give their place at the right to Changes, and take it back", async () => {
    const resize = tallRoom([shell(1)]);
    await resize(1000, 800);
    await press("Move to the right");
    const seen = [shown()];
    await press("Changes");
    seen.push(shown());
    await press("Shells 1");
    seen.push(shown(), [layout()?.place === "right"]);
    expect(seen).toEqual([[true, false], [false, true], [true, false], [true]]);
  });

  it("offer the right while there is the width for both, and again once there is", async () => {
    const resize = tallRoom([shell(1)]);
    const seen = [];
    for (const width of [1000, 700, 1000]) {
      await resize(width, 800);
      seen.push([layout()?.place, corner()]);
    }
    expect(seen).toEqual([
      ["bottom", ["Move to the right", "Full size", "Hide Shells"]],
      ["bottom", ["Full size", "Hide Shells"]],
      ["bottom", ["Move to the right", "Full size", "Hide Shells"]],
    ]);
  });

  it("have an edge to drag at their own size, and none with the whole room", async () => {
    const resize = tallRoom([shell(1)]);
    await resize(1000, 800);
    const seen = [edge()];
    await press("Full size");
    seen.push(edge());
    await press("Move to the right");
    seen.push(edge());
    expect(seen).toEqual(["Height of Shells", undefined, "Width of Shells"]);
  });
});

describe("AgentRoom's keys", () => {
  it("steps through the shells, round from the last to the first and back", async () => {
    room([shell(1), shell(2)]);
    const seen = [];
    for (const code of ["ArrowRight", "ArrowRight", "ArrowLeft"]) {
      await chord(code);
      seen.push(picked());
    }
    expect(seen).toEqual(["shell 2", "shell 1", "shell 2"]);
  });

  it("steps through the agent too in a compact window, where it is a tab", async () => {
    room([shell(1)], { size: "compact" });
    const seen = [picked()];
    await chord("ArrowRight");
    seen.push(picked());
    await chord("ArrowRight");
    seen.push(picked());
    expect(seen).toEqual(["agent @lark-3", "shell 1", "agent @lark-3"]);
  });

  it("closes the shell focus is in, and nothing from the agent's terminal or a button", async () => {
    const { posts } = room([shell(1), shell(2)]);
    await pick(1);
    const closed = [];
    const button = document.querySelector<HTMLElement>(".terminal-head button");
    for (const at of [
      terminalIn(".docked-room-main"),
      button,
      terminalIn(".dock [role=tabpanel]"),
    ]) {
      at?.focus();
      await chord("KeyW");
      closed.push(posts().map((post) => post.path));
    }
    expect(closed).toEqual([[], [], [`/v1/shells/${shell(2).id}/close`]]);
  });

  it("asks in a compact window's tabs too, before it ends a program", async () => {
    const vim = { command: "vim", since: "2026-12-20T10:00:00Z" };
    const { posts } = room([shell(1, { foreground: vim })], { size: "compact" });
    await pick(2);
    terminalIn(".agent-tabs [role=tabpanel]").focus();
    await chord("KeyW");
    const asked = [
      document.querySelector("[role=alertdialog]")?.getAttribute("aria-label"),
      posts().length,
    ];
    await press("Close it");
    expect([asked, posts().map((post) => post.body)]).toEqual([
      ["vim is still running in vim. Closing the shell stops it.", 0],
      [expect.objectContaining({ confirmedProgram: "vim" })],
    ]);
  });

  it("goes back to the agent's terminal as its key hides the dock from a shell's", async () => {
    room([shell(1)]);
    const agents = terminalIn(".docked-room-main");
    terminalIn(".dock").focus();
    await chord("KeyJ");
    expect([hasDock(), document.activeElement === agents]).toEqual([false, true]);
  });

  it("hides and shows the dock, and shows it for a new shell", async () => {
    room([shell(1)]);
    const seen = [];
    for (const code of ["KeyJ", "KeyJ", "KeyJ", "Backslash"]) {
      await chord(code);
      seen.push(hasDock());
    }
    expect(seen).toEqual([false, true, false, true]);
  });
});
