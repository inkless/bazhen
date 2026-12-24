// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { StoresContext } from "../store/hooks.ts";
import { useAgentActions } from "./agent.ts";
import { useLaunchActions } from "./launch.ts";
import { useShellActions } from "./shells.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** What each start posts, by its path, from a device that chose `startTheme`. */
async function starts(startTheme: "light" | null) {
  const agentId = wireId("agent", 1);
  const terminalId = wireId("term", 1);
  const fake = fakeSubjects(() => ({ agentId, terminalId, eventIds: [] }));
  const made: (() => Promise<unknown>)[] = [];
  const Starts = () => {
    const [launch, shells, agents] = [useLaunchActions(), useShellActions(), useAgentActions()];
    const seen = { id: "a", generation: 2 };
    made.push(
      () => launch.launch({ harness: "codex", cwd: "/srv" }, "k"),
      () => shells.open("k", { cwd: "/srv" }),
      () => shells.open("k", { linkedAgentId: agentId, theme: "dark" }),
      () => shells.restart(seen, "k"),
      () => agents.respawn(seen, null, "k"),
      () => agents.relaunch(seen, null, true, "k"),
    );
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() =>
    root.render(
      createElement(
        StoresContext,
        { value: { ...fake.stores, startTheme } },
        createElement(Starts),
      ),
    ),
  );
  for (const start of made) await start();
  return fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
}

const linked = { linkedAgentId: wireId("agent", 1), theme: "dark" };

describe("the terminal set a program starts in", () => {
  it("is the one the device chose, but beside an agent the agent's, and a restarted shell's own", async () => {
    expect(await starts("light")).toEqual([
      ["/v1/agents", { harness: "codex", cwd: "/srv", theme: "light" }],
      ["/v1/shells", { cwd: "/srv", theme: "light" }],
      ["/v1/shells", linked],
      ["/v1/shells/a/restart", { generation: 2 }],
      ["/v1/agents/a/respawn", { generation: 2, theme: "light" }],
      ["/v1/agents/a/relaunch", { generation: 2, fresh: true, theme: "light" }],
    ]);
  });

  it("is the daemon's to choose on a device that chose none", async () => {
    expect(await starts(null)).toEqual([
      ["/v1/agents", { harness: "codex", cwd: "/srv" }],
      ["/v1/shells", { cwd: "/srv" }],
      ["/v1/shells", linked],
      ["/v1/shells/a/restart", { generation: 2 }],
      ["/v1/agents/a/respawn", { generation: 2 }],
      ["/v1/agents/a/relaunch", { generation: 2, fresh: true }],
    ]);
  });
});
