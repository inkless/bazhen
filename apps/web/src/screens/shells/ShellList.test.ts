// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { RailLists } from "../../shell/RailLists.tsx";
import type { ShellLineRow } from "./folders.ts";
import { ShellList, type ShellListProps } from "./ShellList.tsx";
import { NOW, foldersOf, shellRow } from "./shells.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The list of `shells`, and what its buttons asked for. */
function draw(shells: ShellLineRow[], over: Partial<ShellListProps> = {}) {
  const asked: unknown[] = [];
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const props: ShellListProps = {
    folders: foldersOf(shells),
    shells,
    shellCount: shells.length,
    now: NOW,
    onOffer: (...offer) => asked.push(offer),
    place: undefined,
    places: [],
    onNew: () => asked.push("new"),
    onNewAt: (id) => asked.push(["at", id]),
    onNewBeside: (id) => asked.push(["beside", id]),
    ...over,
  };
  /** Draws the list again, of `now`. */
  const show = (now: ShellLineRow[]) => {
    const all = { ...props, folders: foldersOf(now), shells: now, shellCount: now.length, ...over };
    act(() => root.render(createElement(RailLists, null, createElement(ShellList, all))));
  };
  show(shells);
  const point = (type: "pointerover" | "pointerout") => {
    const init = { bubbles: true, pointerType: "mouse", relatedTarget: document.body };
    act(() => void container.firstElementChild?.dispatchEvent(new PointerEvent(type, init)));
  };
  const names = () =>
    [...container.querySelectorAll(".shell-line-open")].map((e) => e.getAttribute("aria-label"));
  const press = (label: string) =>
    act(() =>
      [...container.querySelectorAll("button")].find((b) => b.textContent === label)?.click(),
    );
  return { asked, container, press, show, point, names };
}

/** What the list says of the shells it doesn't show, with `shellCount` open and one shown. */
const unshown = (shellCount: number | null) =>
  draw([shellRow("a")], { shellCount }).container.querySelector(".shell-list-more p")?.textContent;

describe("ShellList under a pointer", () => {
  const a = shellRow("a", { label: "a" });
  const b = shellRow("b", { label: "b" });
  const c = shellRow("c", { label: "c" });

  it("moves no line, one gone saying it is closed, until the pointer leaves", () => {
    const { show, point, names } = draw([a, b]);
    point("pointerover");
    show([c, b]);
    const held = names();
    point("pointerout");
    expect([held, names()]).toEqual([
      ["a, closed", "b, idle"],
      ["c, idle", "b, idle"],
    ]);
  });

  it("shows at once what was asked for in the list itself, and holds the rest", () => {
    const { show, point, names, press } = draw([a]);
    point("pointerover");
    press("New shell");
    show([b, a]);
    const opened = names();
    show([c, b, a]);
    expect([opened, names()]).toEqual([
      ["b, idle", "a, idle"],
      ["b, idle", "a, idle"],
    ]);
  });
});

describe("ShellList", () => {
  it("links each shell to its page, named by its label and how it stands", () => {
    const { container } = draw([shellRow("s 1", { label: "api · vite", busy: true })]);
    const link = container.querySelector("a");
    const label = link?.getAttribute("aria-label");
    expect([link?.getAttribute("href"), label, link?.textContent]).toEqual([
      "/shells/s%201",
      "api · vite, running",
      "api · vite",
    ]);
    expect(label?.startsWith(String(link?.textContent))).toBe(true);
  });

  it("opens one more beside a folder's first shell that is still open", () => {
    const { asked, container } = draw([
      shellRow("a", { state: "closed" }),
      shellRow("b"),
      shellRow("c", { cwd: "/srv" }),
    ]);
    const plus = [...container.querySelectorAll<HTMLButtonElement>("[aria-label^='Open another']")];
    act(() => plus[0]?.click());
    expect([plus.map((b) => b.getAttribute("aria-label")), asked]).toEqual([
      ["Open another shell in /home/dev/src/larkspur", "Open another shell in /srv"],
      [["beside", "b"]],
    ]);
  });

  it("counts the standalone shells alone", () => {
    const { container } = draw([shellRow("a"), shellRow("b", { linkedAgentId: "agent-1" })]);
    expect(container.querySelector(".shell-list-count")?.textContent).toBe("1 standalone");
  });

  it("asks for what is pressed, of the shell it is pressed on", () => {
    const { asked, press } = draw([shellRow("a"), shellRow("b", { state: "lost" })]);
    press("Restart");
    press("Dismiss");
    expect(asked).toEqual([
      ["b", "restart"],
      ["b", "dismiss"],
    ]);
  });

  it("takes no second action on a shell while one is on its way", () => {
    const { asked, press } = draw([shellRow("b", { state: "lost" })], { pending: new Set(["b"]) });
    press("Restart");
    expect(asked).toEqual([]);
  });

  it("takes no second press of New shell while one is opening", () => {
    const { asked, press } = draw([], { opening: true });
    press("New shell busy");
    press("New shell");
    expect(asked).toEqual([]);
  });

  it("reads each shell's own close", () => {
    const hung = { state: "closing", started: false } as const;
    const { container } = draw([shellRow("a", hung), shellRow("b", hung)], {
      closedAt: new Map([["a", NOW]]),
    });
    expect([...container.querySelectorAll("a")].map((a) => a.getAttribute("aria-label"))).toEqual([
      "larkspur, closing",
      "larkspur, failed to start",
    ]);
  });

  it("counts the standalone shells as those shown while more shells are open than it shows", () => {
    const { container } = draw([shellRow("a")], { shellCount: 130 });
    expect(container.querySelector(".shell-list-count")?.textContent).toBe("1 standalone shown");
  });

  it("says when more shells are open than it looks through, and only then", () => {
    expect([unshown(1), unshown(130)]).toEqual([
      undefined,
      "From the newest 1 of 130 open shells, agents' included.",
    ]);
  });

  it("says so when how many are open can't be read, and still offers more", () => {
    const { asked, press } = draw([shellRow("a")], {
      shellCount: null,
      onShowMore: () => asked.push("more"),
    });
    press("Show more");
    expect([asked, unshown(null)]).toEqual([
      ["more"],
      "More shells may be open: how many are can't be read.",
    ]);
  });

  it("offers Try again on a failed shell", () => {
    const { asked, press } = draw([shellRow("a", { state: "failed" })]);
    press("Try again");
    expect(asked).toEqual([["a", "try-again"]]);
  });
});
