// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { navigate } from "../router.tsx";
import { AgentKeys } from "./AgentKeys.tsx";
import { AppKeysProvider } from "./AppKeys.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  window.history.replaceState(null, "", "/");
});

const wire = (n: number) => ({
  id: wireId("agent", n),
  label: `lark-${n}`,
  name: `lark-${n}`,
  project: "lark",
  harness: "claude-code",
  state: "running",
  activity: null,
  needsYou: false,
  shells: { total: 0, busy: 0 },
  startOverdueAt: null,
  headline: null,
  stateChangedAt: "2026-12-20T10:00:00.000Z",
  contextUsedPercent: null,
  role: null,
});

/** The keys over a fleet of the agents numbered `live`, in that order. */
function fleet(...live: number[]) {
  const fake = fakeSubjects();
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const keys = createElement(AppKeysProvider, null, createElement(AgentKeys));
  act(() => root.render(createElement(fake.Provide, null, keys)));
  act(() =>
    fake.view(1, {
      fields: { liveCount: live.length, endedCount: 0 },
      lists: { groups: [], agents: live.map(wire), ended: [] },
    }),
  );
}

/** Presses Mod+`key`, giving whether the app took it, and the page's path after. */
function mod(key: "ArrowUp" | "ArrowDown") {
  const init = { code: key, key, ctrlKey: true, shiftKey: true, cancelable: true };
  const event = new KeyboardEvent("keydown", init);
  act(() => void window.dispatchEvent(event));
  return [event.defaultPrevented, window.location.pathname];
}

const at = (n: number) => `/agents/${wireId("agent", n)}`;

describe("AgentKeys", () => {
  it("opens the next and the previous live agent in the fleet's order, going round", () => {
    fleet(2, 1, 3);
    act(() => navigate({ name: "agent", id: wireId("agent", 1) }));
    const paths = [mod("ArrowDown"), mod("ArrowDown"), mod("ArrowUp"), mod("ArrowUp")];
    expect(paths.map(([, path]) => path)).toEqual([at(3), at(2), at(3), at(1)]);
  });

  it("starts at the first going on and the last going back, from a page of no agent", () => {
    fleet(2, 1, 3);
    act(() => navigate({ name: "tasks" }));
    const [, next] = mod("ArrowDown");
    act(() => navigate({ name: "tasks" }));
    const [, previous] = mod("ArrowUp");
    expect([next, previous]).toEqual([at(2), at(3)]);
  });

  it("leaves its keys to the page while no agent is live", () => {
    fleet();
    act(() => navigate({ name: "tasks" }));
    expect([mod("ArrowDown"), mod("ArrowUp")]).toEqual([
      [false, "/tasks"],
      [false, "/tasks"],
    ]);
  });
});
