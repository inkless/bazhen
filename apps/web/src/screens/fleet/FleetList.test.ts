// @vitest-environment happy-dom
import { type ReactNode, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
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

const group = (project: string, ...agentIds: string[]) => ({
  id: `g-${project}`,
  project,
  agentIds,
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
  props: Pick<FleetListProps, "groups" | "agents"> & Partial<FleetListProps>,
  head: ReactNode = null,
) {
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const show = (over: Partial<FleetListProps> = {}) => {
    const all = { liveCount: props.agents.length, titles: TITLES, now: NOW, current: undefined };
    act(() =>
      root.render(
        createElement(
          RailLists,
          { head },
          createElement(FleetList, { ...all, ended, onOpen, onRename, ...props, ...over }),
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

/** The line the fleet's key puts focus on. */
const marked = (container: HTMLElement) =>
  container.querySelector<HTMLElement>("[data-rail-stop]") ?? container;

describe("FleetList", () => {
  it("lists each project's agents under it, in the daemon's order", () => {
    const { container } = draw({
      groups: [group("wren", "c", "a"), group("lark", "b")],
      agents: ["a", "b", "c"].map((id) => fleetLine(id)),
    });
    const listed = [...container.querySelectorAll("section section")].map((section) => [
      section.querySelector("h3")?.textContent,
      ...[...section.querySelectorAll(".agent-line-title")].map((e) => e.textContent),
    ]);
    expect(listed).toEqual([
      ["wren", "c", "a"],
      ["lark", "b"],
    ]);
  });

  it("titles an agent by its task where it has one", () => {
    const { texts } = draw({
      groups: [group("lark", "a", "b")],
      agents: [fleetLine("a"), fleetLine("b")],
      titles: new Map([["b", "Merge the log"]]),
    });
    expect(texts(".agent-line-title")).toEqual(["a", "Merge the log"]);
  });

  it("counts an agent's age from its headline or its lamp, the later", () => {
    const old = { text: "x", at: ago(600) };
    const { texts } = draw({
      groups: [group("lark", "a", "b")],
      agents: [fleetLine("a"), fleetLine("b", { headline: old })],
    });
    expect(texts(".agent-line-delta")).toEqual(["12s", "4m"]);
  });

  it("says none runs only when it knows that none does", () => {
    const { show, texts } = draw({ groups: [], agents: [] });
    const said = [texts("p")];
    show({ liveCount: 2 });
    said.push(texts("p"));
    show({ liveCount: null });
    said.push(texts("p"));
    expect(said).toEqual([
      ["No agents are running."],
      ["0 of 2 live agents are shown."],
      ["More agents may be live: how many are can't be read."],
    ]);
  });

  it("draws again only the line whose age moved on", () => {
    const drawn: string[] = [];
    const still = { headline: null, stateChangedAt: ago(240) };
    const agents = [fleetLine("a"), fleetLine("b", still)].map((line) => watched(line, drawn));
    const { show } = draw({ groups: [group("lark", "a", "b")], agents });
    drawn.length = 0;
    show({ now: NOW + 1000 });
    expect([...new Set(drawn)]).toEqual(["a"]);
  });

  it("draws again only the line whose agent changed", () => {
    const drawn: string[] = [];
    const a = watched(fleetLine("a"), drawn);
    const b = watched(fleetLine("b"), drawn);
    const { show } = draw({ groups: [group("lark", "a", "b")], agents: [a, b] });
    drawn.length = 0;
    show({ agents: [a, watched(fleetLine("b", { needsYou: true }), drawn)] });
    expect([...new Set(drawn)]).toEqual(["b"]);
  });

  it("is one tab stop over the live and the ended agents, marked for the fleet's key", () => {
    const { container } = draw({
      groups: [group("lark", "a", "b")],
      agents: [fleetLine("a"), fleetLine("b")],
      ended: { ...ended, count: 1, asked: 20, lines: [fleetLine("c", { state: "closed" })] },
      current: "c",
    });
    const lines = [...container.querySelectorAll<HTMLElement>(".agent-line-open")];
    expect([lines.map((line) => line.tabIndex), lines.indexOf(marked(container))]).toEqual([
      [-1, -1, 0],
      2,
    ]);
  });

  it("keeps what the shell puts in its head, whether or not an order waits there", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { show, texts, point } = draw(
      { groups: [group("lark", "a", "b")], agents: [a, b] },
      createElement("output", null, "Keys"),
    );
    const seen = [texts(".fleet-list-head output")];
    point("pointerover");
    show({ groups: [group("lark", "b", "a")], agents: [b, a] });
    seen.push(texts(".fleet-list-head :is(button, output)"));
    expect(seen).toEqual([["Keys"], ["1 update held while you look · Re-sort", "Keys"]]);
  });

  it("holds its order while the rail is pointed at, until Re-sort, which gives focus to a line", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts, point } = draw({
      groups: [group("lark", "a", "b")],
      agents: [a, b],
    });
    point("pointerover");
    show({ groups: [group("lark", "b", "a")], agents: [b, a] });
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

  it("keeps what it held once the pointer leaves, until the order next changes", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { show, texts, point } = draw({ groups: [group("lark", "a", "b")], agents: [a, b] });
    point("pointerover");
    show({ groups: [group("lark", "b", "a")], agents: [b, a] });
    point("pointerout");
    const seen = [texts(".agent-line-title"), texts(".fleet-list-head button").length];
    const c = fleetLine("c");
    show({ groups: [group("lark", "c", "b", "a")], agents: [c, b, a], liveCount: 3 });
    seen.push(texts(".agent-line-title"), texts(".fleet-list-head button").length);
    expect(seen).toEqual([["a", "b"], 1, ["c", "b", "a"], 0]);
  });
});
