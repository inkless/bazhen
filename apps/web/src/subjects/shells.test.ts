// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import { type ShellActions, type Shells, useShell, useShellActions, useShells } from "./shells.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const row = (n: number, label: string) => ({
  busy: false,
  creatingSince: null,
  currentCwd: null,
  cwd: "/srv",
  environmentId: wireId("env", 1),
  generation: 1,
  givenUp: false,
  id: wireId("term", n),
  label,
  linkedAgentId: null,
  name: null,
  needsRestart: false,
  openedAt: null,
  retypeable: false,
  started: true,
  state: "running",
});

/** Renders `use` under a fake client, keeping what it gives on each draw. */
function mount<T>(use: () => T) {
  const fake = fakeSubjects(() => ({ eventIds: [], terminalId: wireId("term", 9) }));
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

const shellsOf = (seen: Async<Shells>[]) => {
  const last = seen.at(-1);
  return last?.status === "ready" ? last.data : undefined;
};

const BODY = {
  fields: { shellCount: 7 },
  lists: {
    folders: [{ id: "dir_1", label: "srv", shellIds: [wireId("term", 1), wireId("term", 2)] }],
    shells: [row(1, "one"), row(2, "two")],
  },
};

describe("useShells", () => {
  it("holds the folders, the shells and how many are open in all", () => {
    const { fake, seen } = mount(() => useShells(20));
    act(() => fake.view(1, BODY));
    expect([fake.opened(1).args, shellsOf(seen)]).toEqual([
      { shown: 20 },
      { folders: BODY.lists.folders, shells: BODY.lists.shells, shellCount: 7 },
    ]);
  });

  it("gives no count for one it can't read, and still the shells", () => {
    const { seen, fake } = mount(() => useShells(20));
    act(() => fake.view(1, { ...BODY, fields: { shellCount: "7" } }));
    expect([shellsOf(seen)?.shellCount, shellsOf(seen)?.shells.length]).toEqual([null, 2]);
  });

  it("keeps the rows no change touched the same objects", () => {
    const { fake, seen } = mount(() => useShells(20));
    act(() => fake.view(1, BODY));
    const before = shellsOf(seen)?.shells;
    act(() => fake.changes(1, [{ op: "put", list: "shells", row: row(2, "two, again") }]));
    const after = shellsOf(seen)?.shells;
    expect(after?.map((shell, i) => shell === before?.[i])).toEqual([true, false]);
  });
});

describe("useShell", () => {
  it("gives null for a shell that has closed, and an error for one it can't read", () => {
    const { fake, seen } = mount(() => useShell(wireId("term", 1)));
    act(() => fake.view(1, { fields: {}, lists: { shell: [{ id: "x" }] } }));
    act(() => fake.gone(1, "not_found"));
    expect(seen).toEqual([
      { status: "loading" },
      {
        status: "error",
        error: {
          code: null,
          message:
            "This page can't read this shell; Bazhen may be another build. Reload. If this comes " +
            "back, run bazhen stop, then bazhen start, on Bazhen's computer. Agents keep running.",
          retryable: false,
        },
      },
      { status: "ready", data: null, stale: false },
    ]);
  });
});

const path = (verb: string) => `/v1/shells/term%2F1/${verb}`;

describe("useShellActions", () => {
  it("posts each action to its route under its key, giving the new shell's id", async () => {
    const { fake, seen } = mount<ShellActions>(useShellActions);
    const [actions] = seen;
    const shell = { id: "term/1", generation: 3 };
    const opened = await actions?.open("k1");
    await actions?.open("k2", { cwd: "/srv" });
    await actions?.close(shell, "k3");
    await actions?.close(shell, "k4", { force: true });
    const restarted = await actions?.restart(shell, "k5");
    await actions?.restart(shell, "k6", true);
    expect([opened, restarted, fake.sent.filter((s) => s.type === "act")]).toEqual([
      wireId("term", 9),
      wireId("term", 9),
      [
        { type: "act", path: "/v1/shells", body: {}, key: "k1" },
        { type: "act", path: "/v1/shells", body: { cwd: "/srv" }, key: "k2" },
        { type: "act", path: path("close"), body: { generation: 3 }, key: "k3" },
        { type: "act", path: path("close"), body: { generation: 3, force: true }, key: "k4" },
        { type: "act", path: path("restart"), body: { generation: 3 }, key: "k5" },
        { type: "act", path: path("restart"), body: { generation: 3, retype: true }, key: "k6" },
      ],
    ]);
  });

  it("opens a shell beside an agent, in a theme", async () => {
    const { fake, seen } = mount<ShellActions>(useShellActions);
    const how = { linkedAgentId: wireId("agent", 1), theme: "light" } as const;
    await seen[0]?.open("k1", how);
    expect(fake.sent.filter((s) => s.type === "act")).toEqual([
      { type: "act", path: "/v1/shells", body: how, key: "k1" },
    ]);
  });

  it("names the program a close may end, and gives a shell a name or takes it away", async () => {
    const { fake, seen } = mount<ShellActions>(useShellActions);
    const [actions] = seen;
    const shell = { id: "term/1", generation: 3 };
    await actions?.close(shell, "k1", { confirmed: "vim" });
    await actions?.rename(shell, "k2", "api");
    await actions?.rename(shell, "k3", null);
    const confirmed = { generation: 3, confirmedProgram: "vim" };
    expect(fake.sent.filter((s) => s.type === "act")).toEqual([
      { type: "act", path: path("close"), body: confirmed, key: "k1" },
      { type: "act", path: path("rename"), body: { name: "api" }, key: "k2" },
      { type: "act", path: path("rename"), body: { name: null }, key: "k3" },
    ]);
  });

  it("draws the running shells in a theme, and gives how many kept their old one", async () => {
    const fake = fakeSubjects(() => ({ kept: [wireId("term", 1)] }));
    const seen: ShellActions[] = [];
    const Probe = () => {
      seen.push(useShellActions());
      return null;
    };
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
    const count = await seen[0]?.drawIn("light", "k1");
    expect([count, fake.sent.filter((s) => s.type === "act")]).toEqual([
      1,
      [{ type: "act", path: "/v1/shells/theme", body: { theme: "light" }, key: "k1" }],
    ]);
  });
});
