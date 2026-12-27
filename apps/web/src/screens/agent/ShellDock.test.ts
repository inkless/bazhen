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
      place: "bottom",
      onMove: nothing,
      isFull: false,
      hasRoom: true,
      onResize: nothing,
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

/** Clicks the × of the tab `name` with focus on that tab, as when its shell goes while it has it. */
const closeTab = (name: string) =>
  act(async () => {
    const tab = [...document.querySelectorAll<HTMLElement>("[role=tab]")].find((one) =>
      one.textContent?.startsWith(name),
    );
    tab?.focus();
    tab?.querySelector<HTMLElement>(".tab-close")?.click();
  });

const asked = () => document.querySelector("[role=alertdialog]")?.getAttribute("aria-label");

const focused = () => document.activeElement?.textContent;

const corner = () =>
  [...document.querySelectorAll(".panel-corner button")].map((b) => b.getAttribute("aria-label"));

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
    await closeTab("web");
    const next = focused();
    await closeTab("tests");
    expect([next, focused()]).toEqual([expect.stringMatching(/^tests/), "+ Shell here"]);
  });

  it("closes a shell once, however often its close is pressed while it is on its way", async () => {
    const { promise, resolve } = Promise.withResolvers<void>();
    const { closes } = dock([dockedShell("web", UNSERVED)], { answered: promise });
    await press("Close web");
    await press("Close web");
    await act(async () => resolve());
    expect(closes).toEqual([["web", null]]);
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

  it("tells of a shell closed from its notice or its ×, and closes none on Delete", async () => {
    const lost = dockedShell("web", { state: "lost" });
    const { left, offers } = dock([lost]);
    await press("Dismiss");
    await act(async () => document.querySelector<HTMLElement>(".tab-close")?.click());
    const told = [...left];
    await act(async () => {
      const tab = document.querySelector<HTMLElement>("[role=tab]");
      tab?.dispatchEvent(new KeyboardEvent("keydown", { key: "Delete", bubbles: true }));
    });
    expect([told, left, offers.length]).toEqual([["web", "web"], ["web", "web"], 2]);
  });

  it("offers only the sizes and places it is given", () => {
    dock([dockedShell("web", UNSERVED)]);
    const seen = [corner()];
    document.body.replaceChildren();
    dock([dockedShell("web", UNSERVED)], { place: "right", isFull: true });
    seen.push(corner());
    document.body.replaceChildren();
    dock([dockedShell("web", UNSERVED)], {
      isFull: true,
      hasRoom: false,
      onMove: undefined,
      onResize: undefined,
    });
    seen.push(corner());
    expect(seen).toEqual([
      ["Move to the right", "Full size", "Hide Shells"],
      ["Move to the bottom", "Back to its size", "Hide Shells"],
      ["Hide Shells"],
    ]);
  });

  it("offers no new shell to an agent that can't have one", () => {
    dock([], { onNew: undefined });
    expect(document.querySelector(".dock")?.textContent).not.toContain("+ Shell here");
  });
});
