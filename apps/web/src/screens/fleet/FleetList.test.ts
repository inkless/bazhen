// @vitest-environment happy-dom
import { type ComponentProps, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { RailLists } from "../../shell/RailLists.tsx";
import { NOW, ago, fleetLine } from "./fleet.fixture.ts";
import { FleetList, type FleetListProps, type Unpinned } from "./FleetList.tsx";
import { LINE, layOut } from "./kept-place.fixture.ts";
import type { FleetRow } from "./line.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
beforeEach(() => vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] }));
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

/** Lets `ms` pass; a list left by the pointer and the keyboard takes the new order after 300. */
const later = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

const onOpen = () => undefined;
const onRename = () => Promise.resolve(null);
const onUnpin = () => undefined;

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
    const line = { presets: new Map(), now: NOW, current: undefined, onOpen };
    act(() =>
      root.render(
        createElement(
          RailLists,
          { ways },
          createElement(FleetList, { ...all, ...line, onRename, onUnpin, ...props, ...over }),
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

/** Presses `button` as a mouse or the keyboard does, the `nth` time in a row at one place. */
const press = (button: HTMLElement | null, by: string, nth = 1) =>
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
    // As a browser does, it gives focus to what is pressed, unless the page prevents it.
    const down = new MouseEvent("mousedown", { bubbles: true, cancelable: true, detail: nth });
    if (button?.dispatchEvent(down) === true) button.focus();
    button?.dispatchEvent(new PointerEvent("pointerup", { ...pointer, button: 0 }));
    button?.dispatchEvent(new PointerEvent("click", { ...pointer, detail: nth }));
  });

/** Each list in `container`: what names it, and its agents. */
const listsIn = (container: HTMLElement) =>
  [...container.querySelectorAll("ul")].map((list) => [
    document.getElementById(list.getAttribute("aria-labelledby") ?? "")?.textContent,
    [...list.querySelectorAll(".agent-line-title")].map((title) => title.textContent),
  ]);

/** What names the list `line` is in. */
const headingOver = (line: Element | null) =>
  document.getElementById(line?.closest("ul")?.getAttribute("aria-labelledby") ?? "")?.textContent;

/** Gives focus to `line` as a mouse does, with no ring. */
function pressedInto(line: HTMLElement | null) {
  if (line === null) throw new Error("no such line");
  vi.spyOn(line, "matches").mockImplementation((what) => what !== ":focus-visible");
  act(() => line.focus());
}

/** Gives focus to `line` as the keyboard does, with its ring. */
function keyedInto(line: HTMLElement) {
  vi.spyOn(line, "matches").mockReturnValue(true);
  act(() => line.focus());
}

/** Another window comes in front: what has focus is told it lost it, and is still the page's. */
const leaveWindow = () =>
  act(
    () =>
      void document.activeElement?.dispatchEvent(
        new FocusEvent("focusout", { bubbles: true, relatedTarget: null }),
      ),
  );

const untold = (event: Event) => event.stopImmediatePropagation();

/** Gives focus to `element` in a window left behind, where no blur is told of. */
function focusUntold(element: HTMLElement) {
  window.addEventListener("focusout", untold, { capture: true, once: true });
  act(() => element.focus());
}

/** An agent for each letter of `ids`. */
const lettered = (ids: string) => ids.split("").map((id) => fleetLine(id));

/** The project an agent is under, by its label. */
const byName = ({ project }: FleetRow) => ({ id: project ?? "", name: project ?? "" });

const pin = (id: string, over: Partial<FleetRow> = {}) => fleetLine(id, { ...over, pinned: true });

/** The pin's button on the line of agent `id`. */
const pinOf = (container: HTMLElement, id: string) =>
  container.querySelector<HTMLElement>(`[data-agent="${id}"] .pin-mark-unpin button`);

describe("FleetList", () => {
  it("heads its project's agents with its name and how many there are, in the daemon's order", () => {
    const { show, texts } = draw({ agents: ["c", "a"].map((id) => fleetLine(id)) });
    const seen = [texts(".fleet-list-head"), texts(".agent-line-title")];
    show({ agents: [fleetLine("a")] });
    seen.push(texts(".fleet-list-head"));
    show({ read: 5, liveCount: 9 });
    seen.push(texts(".fleet-list-head"));
    expect(seen).toEqual([["lark2 agents"], ["@c", "@a"], ["lark1 agent"], ["lark2 shown"]]);
  });

  it("rules the pinned ones off from the rest, only while it has both", () => {
    const { show, texts, point } = draw({ agents: [pin("a"), pin("b"), fleetLine("c")] });
    const ruled = () => texts(".fleet-list-rest .agent-line-title");
    const seen = [ruled()];
    show({ agents: [pin("a"), pin("b")] });
    seen.push(ruled());
    show({ agents: [fleetLine("a"), fleetLine("b")] });
    seen.push(ruled());
    // Pinned while its place is held, it is still among the rest.
    point("pointerover");
    show({ agents: [pin("b"), fleetLine("a")] });
    seen.push(ruled());
    expect(seen).toEqual([["@c"], [], [], []]);
  });

  it("puts each project's agents under its name and their number, and rules none of them off", () => {
    const fern = { project: "fern" };
    const agents = [fleetLine("a"), fleetLine("b"), fleetLine("c", fern)];
    const { container, texts } = draw({ agents, project: "All projects", groupOf: byName });
    expect([texts(".fleet-list-head"), texts(".fleet-group-head"), listsIn(container)]).toEqual([
      ["All projects3 agents"],
      ["lark2", "fern1"],
      [
        ["lark", ["@a", "@b"]],
        ["fern", ["@c"]],
      ],
    ]);
  });

  it("puts the pinned agents of all projects in a section above them, once, and only while there are any", () => {
    const fern = { project: "fern" };
    const { container, show, texts } = draw({
      agents: [pin("a"), pin("c", fern), fleetLine("b")],
      project: "All projects",
      groupOf: byName,
    });
    const seen = [[texts(".fleet-list-head"), texts(".fleet-group-head"), listsIn(container)]];
    show({ agents: [fleetLine("a"), fleetLine("b"), fleetLine("c", fern)] });
    seen.push([texts(".fleet-list-head"), texts(".fleet-group-head"), listsIn(container)]);
    expect(seen).toEqual([
      [
        ["All projects3 agents"],
        ["Pinned2", "lark1"],
        [
          ["Pinned", ["@a", "@c"]],
          ["lark", ["@b"]],
        ],
      ],
      [
        ["All projects3 agents"],
        ["lark2", "fern1"],
        [
          ["lark", ["@a", "@b"]],
          ["fern", ["@c"]],
        ],
      ],
    ]);
  });

  it("names the project of an agent on its line only in the section of those pinned", () => {
    const agents = [pin("a"), pin("c", { project: "fern" }), fleetLine("b")];
    const { show, texts } = draw({ agents, groupOf: byName });
    const seen = [texts(".agent-line-project")];
    show({ groupOf: undefined });
    expect([...seen, texts(".agent-line-project")]).toEqual([["lark", "fern"], []]);
  });

  it("keeps an agent in its section while the order is held, whatever its pin says by then", () => {
    const fern = { project: "fern" };
    const { container, show, texts, point } = draw({
      agents: [pin("a"), fleetLine("b"), fleetLine("c", fern)],
      groupOf: byName,
    });
    point("pointerover");
    show({ agents: [pin("c", fern), fleetLine("a"), fleetLine("b")] });
    const seen = [listsIn(container), texts(".fleet-list-head button")];
    act(() => container.querySelector<HTMLElement>(".fleet-list-head button")?.click());
    expect([...seen, listsIn(container)]).toEqual([
      [
        ["Pinned", ["@a"]],
        ["lark", ["@b"]],
        ["fern", ["@c"]],
      ],
      ["2 updates held while you look · Re-sort"],
      [
        ["Pinned", ["@c"]],
        ["lark", ["@a", "@b"]],
      ],
    ]);
  });

  it("takes an agent unpinned here back to its project at once, with the focus its line had", () => {
    const { container, show, point } = draw({
      agents: [pin("a"), pin("b"), fleetLine("c")],
      groupOf: byName,
    });
    point("pointerover");
    const line = container.querySelector<HTMLElement>('[data-agent="a"] .agent-line-open');
    // Focused by a press, which the keyboard's hold doesn't count.
    pressedInto(line);
    press(pinOf(container, "a"), "mouse");
    show({ agents: [pin("b"), fleetLine("a"), fleetLine("c")] });
    expect([listsIn(container), document.activeElement?.getAttribute("aria-label")]).toEqual([
      [
        ["Pinned", ["@b"]],
        ["lark", ["@a", "@c"]],
      ],
      "agent a, working",
    ]);
  });

  it("goes by the arrows from the last pinned agent to the first of the projects, and back", () => {
    const { container } = draw({ agents: [pin("a"), fleetLine("b")], groupOf: byName });
    act(() => container.querySelector<HTMLElement>(".agent-line-open")?.focus());
    const to = ["ArrowDown", "ArrowUp"].map((key) => {
      const pressed = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
      act(() => void document.activeElement?.dispatchEvent(pressed));
      return [
        headingOver(document.activeElement),
        document.activeElement?.getAttribute("aria-label"),
      ];
    });
    expect(to).toEqual([
      ["lark", "agent b, working"],
      ["Pinned", "agent a, working"],
    ]);
  });

  it("says that some agents are missing where it has all projects' too", () => {
    const { texts } = draw({ agents: [fleetLine("a")], groupOf: byName, read: 1, liveCount: 3 });
    expect([texts(".fleet-list-head"), texts(".fleet-group-head"), texts("p")]).toEqual([
      ["lark1 shown"],
      ["lark1"],
      ["More may be live here: 1 of all projects' 3 live agents were read."],
    ]);
  });

  it("counts an agent's age from its headline or its lamp, the later", () => {
    const old = { text: "x", at: ago(600) };
    const { texts } = draw({
      agents: [fleetLine("a"), fleetLine("b", { headline: old })],
    });
    expect(texts(".agent-line-delta")).toEqual(["12s", "4m"]);
  });

  it("says what an agent idle or at work has running in the background, and not what one that waits has", () => {
    const background = { running: 1, kind: "shell", jobs: 0, nextJobAt: null } as const;
    const { texts } = draw({
      agents: [
        fleetLine("a", { activity: "idle", background }),
        fleetLine("b", { background }),
        fleetLine("c", { activity: "idle", background, needsYou: true }),
      ],
    });
    expect(texts(".agent-line-word")).toEqual([
      "idle, 1\u00a0shell running",
      "working, 1\u00a0shell running",
      "needs you",
    ]);
  });

  it("says none runs only when it knows that none does", () => {
    const { show, texts } = draw({ agents: [] });
    const said = [texts("p")];
    show({ read: 1, liveCount: 2 });
    said.push(texts("p"));
    show({ liveCount: null });
    said.push(texts("p"));
    expect(said).toEqual([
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
      ["@a", "@b"],
      "agent-line-open",
      ["@b", "@a"],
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
    expect(seen).toEqual([["@b", "@a"], ["@b", "@a"], ["1 update held while you look · Re-sort"]]);
  });

  it("says at once that an agent held in its place under the keyboard needs the person", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts } = draw({ agents: [a, b] });
    const line = marked(container);
    vi.spyOn(line, "matches").mockReturnValue(true);
    act(() => line.focus());
    show({ agents: [fleetLine("b", { needsYou: true }), a] });
    expect([texts(".agent-line-title"), texts(".agent-line-word")]).toEqual([
      ["@a", "@b"],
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
    later(300);
    show({ agents: [c, b] });
    expect([...seen, texts(".agent-line-title")]).toEqual([["@b"], true, ["@c", "@b"]]);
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
    expect([...seen, isOnList, texts(".agent-line-title")]).toEqual([["@a"], true, ["@b"]]);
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
    expect([...seen, texts(".agent-line-title")]).toEqual([[], true, ["@a", "@b"]]);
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
      later(300);
      show({ agents: [a, b] });
      return texts(".agent-line-title");
    });
    expect(next).toEqual([
      ["@b", "@a"],
      ["@a", "@b"],
    ]);
  });

  it("takes the new order by itself a moment after the pointer has left, and not before", () => {
    const [a, b, c] = [fleetLine("a"), fleetLine("b"), fleetLine("c")];
    const { show, texts, point } = draw({ agents: [a, b, c] });
    const drawn = () => [texts(".agent-line-title"), texts(".fleet-list-head button").length];
    point("pointerover");
    show({ agents: [c, b] });
    later(60_000);
    const seen = [drawn()];
    point("pointerout");
    later(299);
    seen.push(drawn());
    later(1);
    expect([...seen, drawn()]).toEqual([
      [["@a", "@b", "@c"], 1],
      [["@a", "@b", "@c"], 1],
      [["@c", "@b"], 0],
    ]);
  });

  it("goes on holding for a pointer back within that moment, which counts anew as it leaves", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { show, texts, point } = draw({ agents: [a, b] });
    point("pointerover");
    show({ agents: [b, a] });
    point("pointerout");
    later(299);
    point("pointerover");
    later(60_000);
    const seen = [texts(".agent-line-title")];
    point("pointerout");
    later(200);
    point("pointerover");
    point("pointerout");
    later(299);
    seen.push(texts(".agent-line-title"));
    later(1);
    expect([...seen, texts(".agent-line-title")]).toEqual([
      ["@a", "@b"],
      ["@a", "@b"],
      ["@b", "@a"],
    ]);
  });

  it("takes the new order only once the keyboard has left it as well as the pointer", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts, point } = draw({ agents: [a, b] });
    point("pointerover");
    keyedInto(marked(container));
    show({ agents: [b, a] });
    point("pointerout");
    later(60_000);
    const seen = [texts(".agent-line-title")];
    act(() => marked(container).blur());
    later(300);
    expect([...seen, texts(".agent-line-title")]).toEqual([
      ["@a", "@b"],
      ["@b", "@a"],
    ]);
  });

  it("takes the new order with the window left, focus staying on its line as that moves", () => {
    const [a, b, c] = [fleetLine("a"), fleetLine("b"), fleetLine("c")];
    const { container, show, texts } = draw({ agents: [a, b, c] });
    const line = marked(container);
    keyedInto(line);
    show({ agents: [c, b, a] });
    leaveWindow();
    later(300);
    expect([texts(".agent-line-title"), document.activeElement === line]).toEqual([
      ["@c", "@b", "@a"],
      true,
    ]);
  });

  it("has focus on a line to come back to once its own goes with the window left", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts } = draw({ agents: [a, b] });
    keyedInto(marked(container));
    leaveWindow();
    show({ agents: [b] });
    later(300);
    const seen = [texts(".agent-line-title"), document.activeElement === marked(container)];
    // Focus is there, but the keyboard isn't: it holds nothing.
    show({ agents: [a, b] });
    later(300);
    expect([...seen, texts(".agent-line-title")]).toEqual([["@b"], true, ["@a", "@b"]]);
  });

  it("takes no focus back from what was given it with the window left", () => {
    const [a, b] = [fleetLine("a"), fleetLine("b")];
    const { container, show, texts } = draw({ agents: [a, b] });
    const terminal = document.body.appendChild(document.createElement("textarea"));
    keyedInto(marked(container));
    show({ agents: [b] });
    leaveWindow();
    focusUntold(terminal);
    later(300);
    expect([texts(".agent-line-title"), document.activeElement === terminal]).toEqual([
      ["@b"],
      true,
    ]);
  });

  it("keeps the lines in sight where they are on the screen as it takes the new order", () => {
    const { container, show, texts, point } = draw({ agents: lettered("abcdefghijk") });
    layOut(container);
    container.scrollTop = 4 * LINE;
    point("pointerover");
    show({ agents: lettered("defghijk") });
    point("pointerout");
    later(300);
    expect([texts(".agent-line-title")[0], container.scrollTop]).toEqual(["@d", 1 * LINE]);
  });

  it("moves an agent unpinned here to its place at once, though the rail is pointed at", () => {
    const [a, b, c] = [fleetLine("a"), fleetLine("b"), fleetLine("c")];
    const { container, show, texts, point } = draw({ agents: [pin("a"), pin("b"), c] });
    const drawn = () => [texts(".agent-line-title"), texts(".fleet-list-head button").length];
    point("pointerover");
    press(pinOf(container, "a"), "mouse");
    const seen = [drawn()];
    show({ agents: [pin("b"), c, a] });
    seen.push(drawn());
    // Unpinned elsewhere, its line stays under the pointer as any does.
    show({ agents: [c, a, b] });
    expect([...seen, drawn()]).toEqual([
      [["@a", "@b", "@c"], 0],
      [["@b", "@c", "@a"], 0],
      [["@b", "@c", "@a"], 1],
    ]);
  });

  it("goes on holding other changes while an unpin isn't through", () => {
    const asked = vi.fn<(agent: Unpinned) => void>();
    const agents = [pin("a"), pin("b")];
    const { container, show, texts, point } = draw({ agents, onUnpin: asked });
    point("pointerover");
    press(pinOf(container, "a"), "mouse");
    show({ agents: agents.toReversed() });
    expect([
      asked.mock.calls.length,
      texts(".agent-line-title"),
      texts(".fleet-list-head button"),
    ]).toEqual([1, ["@a", "@b"], ["1 update held while you look · Re-sort"]]);
  });

  it("asks for no move any more once an unpin was refused and the pointer has left", () => {
    const asked = vi.fn<(agent: Unpinned) => void>();
    const [b, c] = [fleetLine("b"), fleetLine("c")];
    const { container, show, texts, point } = draw({ agents: [pin("a"), b, c], onUnpin: asked });
    point("pointerover");
    press(pinOf(container, "a"), "mouse");
    point("pointerout");
    later(300);
    point("pointerover");
    show({ agents: [b, c, fleetLine("a")] });
    expect([asked.mock.calls.length, texts(".agent-line-title")]).toEqual([1, ["@a", "@b", "@c"]]);
  });

  it("does nothing at the second click of a double click on a pin, whatever has moved under it", () => {
    const asked: string[] = [];
    const ways = {
      onOpen: (id: string) => void asked.push(`open ${id}`),
      onUnpin: ({ id }: Unpinned) => void asked.push(`unpin ${id}`),
    };
    const { container, show } = draw({ agents: [pin("a"), pin("b"), fleetLine("c")], ...ways });
    press(pinOf(container, "a"), "mouse");
    show({ agents: [pin("b"), fleetLine("a"), fleetLine("c")] });
    press(pinOf(container, "b"), "mouse", 2);
    press(container.querySelector('[data-agent="b"] .agent-line-open'), "mouse", 2);
    const [seen, focused] = [[...asked], document.activeElement];
    press(container.querySelector('[data-agent="c"] .agent-line-open'), "mouse", 1);
    press(container.querySelector('[data-agent="c"] .agent-line-open'), "mouse", 2);
    expect([seen, focused, asked.slice(seen.length)]).toEqual([
      ["unpin a"],
      document.body,
      ["open c", "open c"],
    ]);
  });

  it("leaves focus on the line that had it as its pin is pressed and the line moves", () => {
    const asked = vi.fn<(agent: Unpinned) => void>();
    const { container, show } = draw({ agents: [pin("a"), pin("b")], onUnpin: asked });
    const line = container.querySelector<HTMLElement>('[data-agent="a"] .agent-line-open');
    act(() => line?.focus());
    press(pinOf(container, "a"), "mouse");
    show({ agents: [pin("b"), fleetLine("a")] });
    expect([asked.mock.calls.length, document.activeElement === line]).toEqual([1, true]);
  });

  it("gives focus to the agent's line as the pin that a screen reader pressed goes", () => {
    const { container, show } = draw({ agents: [pin("a"), pin("b")] });
    const button = pinOf(container, "b");
    press(button, "keyboard");
    show({ agents: [pin("a"), fleetLine("b")] });
    expect([button?.isConnected, document.activeElement?.getAttribute("aria-label")]).toEqual([
      false,
      "agent b, working",
    ]);
  });
});
