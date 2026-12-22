// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import { type AgentActions, type AgentDetail, useAgent, useAgentActions } from "./agent.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const wireId = (kind: string, n: number) =>
  `${kind}_${"0".repeat(12)}7${"0".repeat(3)}8${String(n).padStart(15, "0")}`;
const ID = wireId("agent", 1);

const CARD = {
  id: ID,
  name: "lark-3",
  environmentId: wireId("env", 1),
  harness: "claude-code",
  project: "lark",
  cwd: "/srv",
  state: "running",
  terminalId: wireId("term", 1),
  generation: 3,
  externalRef: null,
  exit: null,
  theme: "dark",
  themes: ["dark"],
  attachCommand: null,
  commands: ["close"],
  resumable: true,
  canOpenShell: true,
  launchedBy: null,
  headline: null,
  needsRestart: null,
  role: null,
  model: null,
  permissionMode: null,
  labels: {},
  promptChanged: false,
  startRequestedAt: null,
  lastStartedAt: null,
};
const LIVE = { id: ID, activity: null, usage: null, listening: false };
const MESSAGE = {
  id: wireId("obs", 1),
  direction: "sent",
  otherId: wireId("agent", 2),
  otherLabel: "lark-lead",
  summary: "Done.",
  accepted: true,
  at: "2026-12-20T10:00:00.000Z",
};
const BODY = {
  fields: { observedCount: 9, attentionCount: 2, shellCount: 1 },
  lists: { agent: [CARD], live: [LIVE], shells: [], attention: [], observed: [MESSAGE] },
};

/** Renders `use` under a fake client, keeping what it gives on each draw. */
function mount<T>(use: () => T) {
  const fake = fakeSubjects(() => ({ agentId: ID, eventIds: [] }));
  const seen: T[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Probe = () => {
    seen.push(use());
    return null;
  };
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  return { fake, seen };
}

const detailOf = (seen: Async<AgentDetail>[]) => {
  const last = seen.at(-1);
  return last === undefined || last.status === "loading" ? undefined : last.data;
};

describe("useAgent", () => {
  it("holds the agent, what it does, its messages and how many of each there are", () => {
    const { fake, seen } = mount(() => useAgent(ID));
    act(() => fake.view(1, BODY));
    expect([fake.opened(1).view, fake.opened(1).args, detailOf(seen)]).toEqual([
      "agent",
      { id: ID },
      {
        card: CARD,
        live: LIVE,
        shells: [],
        shellCount: 1,
        attentionCount: 2,
        messages: [MESSAGE],
        messageCount: 9,
      },
    ]);
  });

  it("gives no card for one it can't read, and still the rest, logging where it failed", () => {
    const { fake, seen } = mount(() => useAgent(ID));
    const odd = { ...CARD, state: "dreaming" };
    act(() => fake.view(1, { ...BODY, lists: { ...BODY.lists, agent: [odd] } }));
    expect([detailOf(seen)?.card, detailOf(seen)?.messages.length, fake.logged]).toEqual([
      null,
      1,
      ["a row of agent couldn't be read; it's left out"],
    ]);
  });

  it("leaves the card the same object when only what it does changes", () => {
    const { fake, seen } = mount(() => useAgent(ID));
    act(() => fake.view(1, BODY));
    const before = detailOf(seen);
    act(() => fake.changes(1, [{ op: "put", list: "live", row: { ...LIVE, listening: true } }]));
    const after = detailOf(seen);
    expect([after?.live?.listening, after?.card === before?.card]).toEqual([true, true]);
  });

  it("keeps what it showed, as stale, once the connection drops", () => {
    const { fake, seen } = mount(() => useAgent(ID));
    act(() => fake.view(1, BODY));
    act(() => fake.down());
    expect([seen.at(-1), detailOf(seen)?.card?.name]).toEqual([
      expect.objectContaining({ status: "ready", stale: true }),
      "lark-3",
    ]);
  });
});

const path = (verb: string) => `/v1/agents/agent%2F1/${verb}`;

describe("useAgentActions", () => {
  it("posts each action to its route under its key, at the generation seen", async () => {
    const { fake, seen } = mount<AgentActions>(useAgentActions);
    const [actions] = seen;
    const agent = { id: "agent/1", generation: 3 };
    const shells = { keepShells: ["s1"], confirmedBusy: [{ terminalId: "s2", program: "vim" }] };
    await actions?.rename("agent/1", "wren", "k1");
    await actions?.respawn(agent, "k2");
    await actions?.relaunch(agent, true, "k3");
    await actions?.close(agent, shells, "k4");
    await actions?.forceClose(agent, "k5");
    expect(fake.sent).toEqual([
      { type: "act", path: path("rename"), body: { name: "wren" }, key: "k1" },
      { type: "act", path: path("respawn"), body: { generation: 3 }, key: "k2" },
      { type: "act", path: path("relaunch"), body: { generation: 3, fresh: true }, key: "k3" },
      { type: "act", path: path("close"), body: { generation: 3, ...shells }, key: "k4" },
      { type: "act", path: path("close"), body: { generation: 3, force: true }, key: "k5" },
    ]);
  });
});
