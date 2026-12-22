// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { NOW, ago, fleetLine } from "./fleet.fixture.ts";
import { FleetList, type FleetListProps } from "./FleetList.tsx";
import type { FleetLine } from "./line.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const group = (project: string, ...agentIds: string[]) => ({
  id: `g-${project}`,
  project,
  agentIds,
});

const TITLES: ReadonlyMap<string, string> = new Map();
const onOpen = () => undefined;

/** Draws the list, and draws it again with what `show` changes. */
function draw(props: Pick<FleetListProps, "groups" | "agents"> & Partial<FleetListProps>) {
  const container = document.createElement("div");
  const root = createRoot(container);
  roots.push(root);
  const show = (over: Partial<FleetListProps> = {}) => {
    const all = { liveCount: props.agents.length, titles: TITLES, now: NOW, current: undefined };
    act(() => root.render(createElement(FleetList, { ...all, onOpen, ...props, ...over })));
  };
  show();
  const texts = (selector: string) =>
    [...container.querySelectorAll(selector)].map((e) => e.textContent);
  return { container, show, texts };
}

/** `line`, telling `drawn` its id each time it is drawn: only a line's own draw reads its label. */
const watched = (line: FleetLine, drawn: string[]): FleetLine => ({
  ...line,
  get label() {
    drawn.push(line.id);
    return line.label;
  },
});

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
});
