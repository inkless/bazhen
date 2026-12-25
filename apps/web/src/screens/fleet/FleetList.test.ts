// @vitest-environment happy-dom
import { type ComponentProps, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { RailLists } from "../../shell/RailLists.tsx";
import { NOW, ago, fleetLine } from "./fleet.fixture.ts";
import { type EndedAgents, FleetList, type FleetListProps } from "./FleetList.tsx";
import type { FleetRow } from "./line.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const TITLES: ReadonlyMap<string, string> = new Map();
const onOpen = () => undefined;
const onRename = () => Promise.resolve(null);

/** No agent has ended. */
const ended: EndedAgents = {
  count: 0,
  asked: 0,
  lines: [],
  loading: false,
  problem: null,
  onToggle: () => undefined,
};

/** Draws the list, and draws it again with what `show` changes. */
function draw(
  props: Pick<FleetListProps, "agents"> & Partial<FleetListProps>,
  ways: ComponentProps<typeof RailLists>["ways"] = {},
) {
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const show = (over: Partial<FleetListProps> = {}) => {
    const { agents } = { ...props, ...over };
    const all = { project: "lark", agents, read: agents.length, liveCount: agents.length };
    const line = { titles: TITLES, roles: new Map(), now: NOW, current: undefined, onOpen };
    act(() =>
      root.render(
        createElement(
          RailLists,
          { ways },
          createElement(FleetList, { ...all, ...line, ended, onRename, ...props, ...over }),
        ),
      ),
    );
  };
  show();
  const texts = (selector: string) =>
    [...container.querySelectorAll(selector)].map((e) => e.textContent);
  /** Moves a mouse into the rail's lists, or out of them. */
  const point = (type: "pointerover" | "pointerout") => {
    const init = { bubbles: true, pointerType: "mouse", relatedTarget: document.body };
    act(() => void container.firstElementChild?.dispatchEvent(new PointerEvent(type, init)));
  };
  return { container, show, texts, point };
}

/** `line`, telling `drawn` its id each time it is drawn: only a line's own draw reads its label. */
const watched = (line: FleetRow, drawn: string[]): FleetRow => ({
  ...line,
  get label() {
    drawn.push(line.id);
    return line.label;
  },
});

/** The line that is the list's tab stop. */
const marked = (container: HTMLElement) =>
  container.querySelector<HTMLElement>('.agent-line-open[tabindex="0"]') ?? container;

/** Presses `button` as a mouse or the keyboard does. */
const press = (button: HTMLElement | null, by: string) =>
  act(() => {
    if (by === "keyboard") {
      const key = { key: "Enter", bubbles: true, cancelable: true };
      button?.focus();
      button?.dispatchEvent(new KeyboardEvent("keydown", key));
      button?.dispatchEvent(new KeyboardEvent("keyup", key));
      return;
    }
    const pointer = { bubbles: true, pointerId: 1, pointerType: by, width: 1, height: 1 };
    button?.dispatchEvent(new PointerEvent("pointerdown", { ...pointer, button: 0 }));
    button?.dispatchEvent(new PointerEvent("pointerup", { ...pointer, button: 0 }));
    button?.dispatchEvent(new PointerEvent("click", { ...pointer, detail: 1 }));
  });

describe("FleetList", () => {
  it("heads its project's agents with its name and how many there are, in the daemon's order", () => {
    const { show, texts } = draw({ agents: ["c", "a"].map((id) => fleetLine(id)) });
    const seen = [texts(".fleet-list-head"), texts(".agent-line-title")];
    show({ agents: [fleetLine("a")] });
    seen.push(texts(".fleet-list-head"));
    show({ read: 5, liveCount: 9 });
    seen.push(texts(".fleet-list-head"));
    expect(seen).toEqual([["lark2 agents"], ["c", "a"], ["lark1 agent"], ["lark2 shown"]]);
  });

  it("names the project of each ended agent, and of no live one", () => {
    const { container, texts } = draw({
      agents: [fleetLine("a")],
      ended: {
        ...ended,
        count: 2,
        asked: 20,
        lines: [
          fleetLine("b", { state: "closed", project: "wren" }),
          fleetLine("c", { state: "closed", project: "" }),
        ],
      },
    });
    const names = [...container.querySelectorAll(".agent-line-open")].map((e) =>
      e.getAttribute("aria-label"),
    );
    expect([texts("h3"), names, texts(".agent-line-sub")]).toEqual([
      ["2 ended in all projects"],
      ["a, working", "b, wren, closed", "c, No project, closed"],
      ["Worker", "wren · Worker", "No project · Worker"],
    ]);
  });

  it("titles an agent by its task where it has one", () => {
    const { texts } = draw({
      agents: [fleetLine("a"), fleetLine("b")],
      titles: new Map([["b", "Merge the log"]]),
    });
    expect(texts(".agent-line-title")).toEqual(["a", "Merge the log"]);
  });

  it("counts an agent's age from its headline or its lamp, the later", () => {
    const old = { text: "x", at: ago(600) };
    const { texts } = draw({
      agents: [fleetLine("a"), fleetLine("b", { headline: old })],
    });
    expect(texts(".agent-line-delta")).toEqual(["12s", "4m"]);
  });

  it("says none runs only when it knows that none does, and where", () => {
    const { show, texts } = draw({ agents: [], project: undefined });
    const said = [texts("p")];
    show({ project: "lark", read: 2, liveCount: 2 });
    said.push(texts("p"));
    show({ read: 1, liveCount: 2 });
    said.push(texts("p"));
    show({ liveCount: null });
    said.push(texts("p"));
    expect(said).toEqual([
      ["No agents are running."],
      ["No agents yet."],
      ["More may be live here: 1 of all projects' 2 live agents were read."],
      ["More agents may be live: how many are can't be read."],
    ]);
  });

  it("starts a project's first agent from the list's own place, and any more from its head", () => {
    const [keys, start, startFirst] = ["Keys", "+ Agent", "Start an agent"].map((label) =>
      createElement("output", null, label),
    );
    const { show, texts } = draw({ agents: [] }, { keys, start, startFirst });
    const places = () => [
      texts(".fleet-list-head output"),
      texts(".fleet-list-empty > :is(p, output)"),
    ];
    const seen = [places()];
    show({ liveCount: 1 });
    seen.push(places());
    show({ agents: [fleetLine("a")] });
    expect([...seen, places()]).toEqual([
      [["Keys"], ["No agents yet.", "Start an agent"]],
      [["+ Agent", "Keys"], []],
      [["+ Agent", "Keys"], []],
    ]);
  });

  it("draws again only the line whose age moved on", () => {
    const drawn: string[] = [];
    const still = { headline: null, stateChangedAt: ago(240) };
    const agents = [fleetLine("a"), fleetLine("b", still)].map((line) => watched(line, drawn));
    const { show } = draw({ agents });
    drawn.length = 0;
    show({ now: NOW + 1000 });
    expect([...new Set(drawn)]).toEqual(["a"]);
  });

  it("draws again only the line whose agent changed", () => {
    const drawn: string[] = [];
    const a = watched(fleetLine("a"), drawn);
    const b = watched(fleetLine("b"), drawn);
    const { show } = draw({ agents: [a, b] });
    drawn.length = 0;
    show({ agents: [a, watched(fleetLine("b", { needsYou: true }), drawn)] });
    expect([...new Set(drawn)]).toEqual(["b"]);
  });

  it("is one tab stop over the live and the ended agents", () => {
    const { container } = draw({
      agents: [fleetLine("a"), fleetLine("b")],
      ended: { ...ended, count: 1, asked: 20, lines: [fleetLine("c", { state: "closed" })] },
      current: "c",
    });
    const lines = [...container.querySelectorAll<HTMLElement>(".agent-line-open")];
    expect(lines.map((line) => line.tabIndex)).toEqual([-1, -1, 0]);
  });

  it("keeps what the shell puts in its head, whether or not an order waits there", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { show, texts, point } = draw(
      { agents: [a, b] },
      { keys: createElement("output", null, "Keys") },
    );
    const seen = [texts(".fleet-list-head output")];
    point("pointerover");
    show({ agents: [b, a] });
    seen.push(texts(".fleet-list-head :is(button, output)"));
    expect(seen).toEqual([["Keys"], ["1 update held while you look · Re-sort", "Keys"]]);
  });

  it("holds its order while the rail is pointed at, until Re-sort, which gives focus to a line", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts, point } = draw({
      agents: [a, b],
    });
    point("pointerover");
    show({ agents: [b, a] });
    const button = container.querySelector<HTMLElement>(".fleet-list-head button");
    const seen = [button?.textContent, texts(".agent-line-title")];
    act(() => button?.click());
    seen.push(
      document.activeElement?.className,
      texts(".agent-line-title"),
      texts(".fleet-list-head button"),
    );
    expect(seen).toEqual([
      "1 update held while you look · Re-sort",
      ["a", "b"],
      "agent-line-open",
      ["b", "a"],
      [],
    ]);
  });

  it("holds its order while the keyboard is in the list, but not for a line pressed", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts } = draw({ agents: [a, b] });
    const line = marked(container);
    const isKeyed = vi.spyOn(line, "matches").mockReturnValue(false);
    act(() => line.focus());
    show({ agents: [b, a] });
    const seen = [texts(".agent-line-title")];
    act(() => line.blur());
    isKeyed.mockReturnValue(true);
    act(() => line.focus());
    show({ agents: [a, b] });
    seen.push(texts(".agent-line-title"), texts(".fleet-list-head button"));
    expect(seen).toEqual([["b", "a"], ["b", "a"], ["1 update held while you look · Re-sort"]]);
  });

  it("says at once that an agent held in its place under the keyboard needs the person", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts } = draw({ agents: [a, b] });
    const line = marked(container);
    vi.spyOn(line, "matches").mockReturnValue(true);
    act(() => line.focus());
    show({ agents: [fleetLine("b", { needsYou: true }), a] });
    expect([texts(".agent-line-title"), texts(".agent-line-word")]).toEqual([
      ["a", "b"],
      ["working", "needs you"],
    ]);
  });

  it("holds nothing more once Re-sort takes away the line the keyboard was on", () => {
    const [a, b, c] = [fleetLine("a"), fleetLine("b"), fleetLine("c")];
    const { container, show, texts } = draw({ agents: [a, b] });
    const line = marked(container);
    vi.spyOn(line, "matches").mockReturnValue(true);
    act(() => line.focus());
    show({ agents: [b] });
    const button = container.querySelector<HTMLElement>(".fleet-list-head button");
    act(() => button?.click());
    const seen = [texts(".agent-line-title"), document.activeElement === marked(container)];
    act(() => marked(container).blur());
    show({ agents: [c, b] });
    expect([...seen, texts(".agent-line-title")]).toEqual([["b"], true, ["c", "b"]]);
  });

  it("holds nothing more once the keyboard's line goes and leaves none to focus", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts } = draw({ agents: [a] });
    const line = marked(container);
    vi.spyOn(line, "matches").mockReturnValue(true);
    act(() => line.focus());
    show({ agents: [] });
    const seen = [texts(".agent-line-title")];
    const button = container.querySelector<HTMLElement>(".fleet-list-head button");
    act(() => button?.click());
    const isOnList = document.activeElement === container.querySelector(".fleet-list");
    show({ agents: [b] });
    expect([...seen, isOnList, texts(".agent-line-title")]).toEqual([["a"], true, ["b"]]);
  });

  it("gives focus to a line, and goes on holding, once Re-sort goes from under the keyboard", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts } = draw({ agents: [a, b] });
    const line = marked(container);
    vi.spyOn(line, "matches").mockReturnValue(true);
    act(() => line.focus());
    show({ agents: [b, a] });
    const button = container.querySelector<HTMLElement>(".fleet-list-head button");
    act(() => button?.focus());
    show({ agents: [a, b] });
    const seen = [texts(".fleet-list-head button"), document.activeElement === line];
    show({ agents: [b, a] });
    expect([...seen, texts(".agent-line-title")]).toEqual([[], true, ["a", "b"]]);
  });

  it("holds the next order after a Re-sort by the keyboard, and follows it after one by mouse", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const next = ["keyboard", "mouse"].map((by) => {
      const { container, show, texts, point } = draw({ agents: [a, b] });
      for (const line of container.querySelectorAll(".agent-line-open")) {
        vi.spyOn(line, "matches").mockReturnValue(true);
      }
      point("pointerover");
      show({ agents: [b, a] });
      press(container.querySelector<HTMLElement>(".fleet-list-head button"), by);
      point("pointerout");
      show({ agents: [a, b] });
      return texts(".agent-line-title");
    });
    expect(next).toEqual([
      ["b", "a"],
      ["a", "b"],
    ]);
  });

  it("keeps what it held once the pointer leaves, until the order next changes", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { show, texts, point } = draw({ agents: [a, b] });
    point("pointerover");
    show({ agents: [b, a] });
    point("pointerout");
    const seen = [texts(".agent-line-title"), texts(".fleet-list-head button").length];
    const c = fleetLine("c");
    show({ agents: [c, b, a], liveCount: 3 });
    seen.push(texts(".agent-line-title"), texts(".fleet-list-head button").length);
    expect(seen).toEqual([["a", "b"], 1, ["c", "b", "a"], 0]);
  });
});
