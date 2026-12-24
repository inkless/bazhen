// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { NOW } from "../shells/shells.fixture.ts";
import type { DockedShell } from "./dock-shells.ts";
import { UNSERVED, busyShell, dockedShell } from "./dock.fixture.ts";
import { ShellDock, type ShellDockProps } from "./ShellDock.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const nothing = () => undefined;

/**
 * The dock over `shells`. Each close is answered by the next of `answers`, once `answered`, and one
 * answered null takes its shell away.
 */
function dock(
  shells: DockedShell[],
  {
    answers = [],
    answered = Promise.resolve(),
    ...over
  }: Partial<ShellDockProps> & { answers?: (string | null)[]; answered?: Promise<void> } = {},
) {
  const closes: unknown[] = [];
  const offers: unknown[] = [];
  const left: string[] = [];
  const Page = () => {
    const [rows, setRows] = useState(shells);
    const [picked, setPicked] = useState<string | null>(null);
    return createElement(ShellDock, {
      shells: rows,
      unlisted: 0,
      picked,
      onPick: setPicked,
      onOpen: nothing,
      onLeave: (id) => left.push(id),
      now: NOW,
      closedAt: new Map(),
      pending: new Set<string>(),
      onOffer: (...offer) => offers.push(offer),
      onNew: nothing,
      opening: false,
      theme: "dark",
      onClose: (shell, confirmed) => {
        closes.push([shell.id, confirmed]);
        const answer = answers.shift() ?? null;
        return answered.then(() => {
          if (answer === null) setRows((all) => all.filter(({ id }) => id !== shell.id));
          return answer;
        });
      },
      position: "bottom",
      onMove: nothing,
      expanded: false,
      onExpand: nothing,
      onHide: nothing,
      ...over,
    });
  };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(Page)));
  return { closes, offers, left };
}

const press = (name: string) =>
  act(async () => {
    const all = [...document.querySelectorAll("button")];
    const button = all.find((one) => one.textContent === name);
    if (button === undefined) throw new Error(`No button "${name}"`);
    button.focus();
    button.click();
  });

const deleteTab = (name: string) =>
  act(async () => {
    const tab = [...document.querySelectorAll<HTMLElement>("[role=tab]")].find((one) =>
      one.textContent?.startsWith(name),
    );
    tab?.focus();
    tab?.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Delete", bubbles: true, cancelable: true }),
    );
  });

/** Presses `key` on what has focus, or tells of it held down. */
const keyDown = (key: string, repeat = false) =>
  act(async () => {
    const init = { key, repeat, bubbles: true, cancelable: true };
    document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", init));
  });

const asked = () => document.querySelector("[role=alertdialog]")?.getAttribute("aria-label");

const focused = () => document.activeElement?.textContent;

describe("ShellDock", () => {
  it("closes an idle shell without asking", async () => {
    const { closes } = dock([dockedShell("web", UNSERVED)]);
    await press("Close web");
    expect([closes, asked()]).toEqual([[["web", null]], undefined]);
  });

  it("asks before it ends a program, and sends nothing when it is kept", async () => {
    const { closes } = dock([busyShell("web", "vim", UNSERVED)]);
    await press("Close web");
    const question = asked();
    await press("Keep");
    expect([question, asked(), closes]).toEqual([
      "vim is still running in web. Closing the shell stops it.",
      undefined,
      [],
    ]);
  });

  it("keeps the shell on Escape from its question", async () => {
    const { closes } = dock([busyShell("web", "vim", UNSERVED)]);
    await press("Close web");
    await act(async () => {
      document.activeElement?.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
      );
    });
    expect([asked(), closes, focused()]).toEqual([undefined, [], expect.stringMatching(/^web/)]);
  });

  it("asks again, by its name, for a program started since it asked", async () => {
    const { closes } = dock([busyShell("web", "vim", UNSERVED)], { answers: ["make", null] });
    await press("Close web");
    await press("Close it");
    const again = asked();
    await press("Close it");
    expect([again, closes]).toEqual([
      "make is still running in web. Closing the shell stops it.",
      [
        ["web", "vim"],
        ["web", "make"],
      ],
    ]);
  });

  it("dismisses a lost shell from its tab", async () => {
    const { closes, offers } = dock([dockedShell("web", { state: "lost" })]);
    await press("Close web");
    expect([offers, closes]).toEqual([[["web", "dismiss"]], []]);
  });

  it("moves focus from a closed tab to the next, and from the last to + Shell here", async () => {
    dock([dockedShell("web", UNSERVED), dockedShell("tests", UNSERVED)]);
    await deleteTab("web");
    const next = focused();
    await deleteTab("tests");
    expect([next, focused()]).toEqual([expect.stringMatching(/^tests/), "+ Shell here"]);
  });

  it("closes only the shell shown by Delete, whatever is pressed while a close is on its way", async () => {
    const { promise, resolve } = Promise.withResolvers<void>();
    const names = ["one", "two", "three"];
    const all = names.map((name) => dockedShell(name, UNSERVED));
    const { closes } = dock(all, { answered: promise });
    const three = document.querySelectorAll<HTMLElement>("[role=tab]")[2];
    await act(async () => three?.click());
    await act(async () => three?.focus());
    await keyDown("Delete");
    await keyDown("Delete", true);
    await keyDown("Shift");
    await keyDown("Delete");
    await act(async () => resolve());
    await keyDown("Delete", true);
    await keyDown("Delete", true);
    await keyDown("Delete");
    const held = [closes.map((close) => Reflect.get(Object(close), 0)), focused()];
    await keyDown("Delete");
    expect([held, closes.at(-1)]).toEqual([
      [["three"], expect.stringMatching(/^one/)],
      ["one", null],
    ]);
  });

  it("moves focus to + Shell here once the last shell is closed from its question", async () => {
    dock([busyShell("web", "vim", UNSERVED)]);
    await press("Close web");
    await press("Close it");
    expect(focused()).toBe("+ Shell here");
  });

  it("moves focus to the tab while a close from its question is on its way, then on from it", async () => {
    const { promise, resolve } = Promise.withResolvers<void>();
    dock([busyShell("web", "vim", UNSERVED)], { answered: promise });
    await press("Close web");
    await press("Close it");
    const waiting = document.activeElement?.getAttribute("role");
    await act(async () => resolve());
    expect([waiting, focused()]).toEqual(["tab", "+ Shell here"]);
  });

  it("says how many shells it doesn't show", () => {
    dock([dockedShell("web", UNSERVED)], { unlisted: 3 });
    expect(document.querySelector(".dock-unlisted")?.textContent).toBe("3 more not shown");
  });

  it("tells of a shell closed from its notice or its ×, and of none closed by Delete", async () => {
    const lost = dockedShell("web", { state: "lost" });
    const { left, offers } = dock([lost]);
    await press("Dismiss");
    await act(async () => document.querySelector<HTMLElement>(".tab-close")?.click());
    const told = [...left];
    await act(async () => {
      const tab = document.querySelector<HTMLElement>("[role=tab]");
      tab?.dispatchEvent(new KeyboardEvent("keydown", { key: "Delete", bubbles: true }));
    });
    expect([told, left, offers.length]).toEqual([["web", "web"], ["web", "web"], 3]);
  });

  it("offers no new shell to an agent that can't have one", () => {
    dock([], { onNew: undefined });
    expect(document.querySelector(".dock")?.textContent).not.toContain("+ Shell here");
  });
});
