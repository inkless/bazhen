// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { type DetailsTab, DetailsTabContext } from "../../shell/DetailsButton.tsx";
import { NOW } from "../shells/shells.fixture.ts";
import { agentSummary } from "./agent.fixture.ts";
import { type AgentTabChanges, AgentTabs } from "./AgentTabs.tsx";
import { UNSERVED, busyShell, dockedShell } from "./dock.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The tabs with `picked`: whether the agent's own terminal is drawn, and what is picked next. */
function tabs(
  picked: string | null,
  shells = [dockedShell("web", UNSERVED)],
  agent = agentSummary(),
  over: { onNew?: () => void; changes?: AgentTabChanges; details?: DetailsTab } = {},
) {
  const picks: (string | null)[] = [];
  const opens: (string | null)[] = [];
  const box = document.body.appendChild(document.createElement("div"));
  const root = createRoot(box);
  roots.push(root);
  const props = {
    agent,
    theme: "dark" as const,
    shells,
    unlisted: 0,
    picked,
    onPick: (id: string | null) => picks.push(id),
    onOpen: (id: string | null) => opens.push(id),
    now: NOW,
    closedAt: new Map<string, number>(),
    pending: new Set<string>(),
    onOffer: () => undefined,
    onClose: async () => null,
    onLeave: () => undefined,
    onNew: over.onNew,
    changes: over.changes,
    opening: false,
    terminal: createElement("i", { id: "own" }),
  };
  act(() =>
    root.render(
      createElement(
        DetailsTabContext,
        { value: over.details ?? null },
        createElement(AgentTabs, props),
      ),
    ),
  );
  return { picks, opens, own: box.querySelector("#own") !== null };
}

const nameOf = (button: Element) => button.getAttribute("aria-label") ?? button.textContent;

/** The last word of the agent's tab, by its class, then what the buttons after the tabs say. */
const line = (shells: ReturnType<typeof dockedShell>[]) => {
  document.body.replaceChildren();
  tabs(null, shells, agentSummary(), { onNew: () => undefined });
  const words = document.querySelector("[role=tab] > :last-child");
  const buttons = [...document.querySelectorAll(".tab-bar > button")];
  return [words?.className, ...buttons.map((b) => nameOf(b))];
};

/** The changes' tab, what is drawn, and what pressing it asks, over a shell picked before. */
const changesTab = (isPicked: boolean) => {
  let asked = 0;
  const panel = createElement("i", { id: "changes" });
  const onPick = () => (asked += 1);
  const { picks, own } = tabs("web", undefined, undefined, {
    changes: { label: "Changes 3", isPicked, onPick, panel },
  });
  const all = [...document.querySelectorAll<HTMLElement>("[role=tab]")];
  act(() => all[1]?.click());
  const picked = all.map((tab) => tab.getAttribute("aria-selected"));
  const seen = [picked, document.querySelector("#changes") !== null, own, asked, picks];
  document.body.replaceChildren();
  return [all[1]?.textContent, ...seen];
};

describe("AgentTabs", () => {
  it("draws the agent's terminal unless a shell it has is picked", () => {
    expect([null, "gone", "web"].map((picked) => tabs(picked).own)).toEqual([true, true, false]);
  });

  it("names a shell by what runs in it, numbering the same program", () => {
    tabs(null, [busyShell("web", "vim"), busyShell("tests", "vim"), dockedShell("logs")]);
    const names = [...document.querySelectorAll("[role=tab] .tab-label")].map((t) => t.textContent);
    expect(names).toEqual(["agent @lark-3", "vim", "vim (2)", "logs"]);
  });

  it("says on the agent's tab what its start is doing", () => {
    const starting = { phase: "installing", doing: "unpacking its server" } as const;
    tabs(null, [], agentSummary({ state: "starting", activity: null, needsYou: false, starting }));
    expect(document.querySelector("[role=tab]")?.textContent).toBe("agent @lark-3, installing");
  });

  it("says all on its one line, and less of it beside shells", () => {
    const shell = dockedShell("web", UNSERVED);
    expect([line([]), line([shell])]).toEqual([
      ["agent-tabs-word", "+ Shell"],
      ["visually-hidden", "New shell here"],
    ]);
  });

  it("has Details as its last tab, in place of what was picked before, and none without any", () => {
    let asked = 0;
    const panel = createElement("i", { id: "details" });
    const details = { onPick: () => (asked += 1), panel };
    const drawn = [false, true].map((isPicked) => {
      const { picks, opens, own } = tabs("web", undefined, undefined, {
        details: { ...details, isPicked },
      });
      const last = [...document.querySelectorAll<HTMLElement>("[role=tab]")].at(-1);
      act(() => last?.click());
      const seen = document.querySelector("#details") !== null;
      document.body.replaceChildren();
      return [last?.textContent, last?.getAttribute("aria-selected"), seen, own, picks, opens];
    });
    tabs("web");
    const without = [...document.querySelectorAll("[role=tab]")].at(-1)?.textContent;
    expect([drawn, asked, without?.includes("Details")]).toEqual([
      [
        ["Details", "false", false, false, [], []],
        ["Details", "true", true, false, [], []],
      ],
      2,
      false,
    ]);
  });

  it("picks the agent as no shell", () => {
    const { picks, opens } = tabs("web");
    act(() => document.querySelector<HTMLElement>("[role=tab]")?.click());
    expect([picks, opens]).toEqual([[null], [null]]);
  });

  it("shows what the agent changed as the tab after its own, over a shell picked before", () => {
    expect([changesTab(true), changesTab(false)]).toEqual([
      ["Changes 3", ["false", "true", "false"], true, false, 1, []],
      ["Changes 3", ["false", "false", "true"], false, false, 1, []],
    ]);
  });
});
