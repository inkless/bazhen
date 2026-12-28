import type { ListedLauncher } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { listedLauncher } from "../agent/agent.fixture.ts";
import { CLAUDE_CODE, currentOf, HARNESSES, modelsOf, startsWith } from "./start-with.ts";

const read = (...launchers: ListedLauncher[]) =>
  ({ status: "ready", launchers, problem: null }) as const;
const withLaunchers = (...launchers: ListedLauncher[]) => startsWith(read(...launchers));
const remote = (more: Partial<ListedLauncher> = {}) =>
  withLaunchers(listedLauncher({ name: "devbox", harness: "opencode", remote: true, ...more }));

describe("startsWith", () => {
  it("offers the harnesses alone until the launchers are read", () => {
    expect([startsWith({ status: "reading" }), startsWith({ status: "failed", error: 1 })]).toEqual(
      [HARNESSES, HARNESSES],
    );
  });

  it("tells a launcher named as a harness is from that harness", () => {
    const ids = withLaunchers(listedLauncher({ name: "codex" })).map(({ id }) => id);
    expect(new Set(ids).size).toBe(HARNESSES.length + 1);
  });

  it("lists an entry that can't be read with why, though it says no harness", () => {
    const unread = listedLauncher({ harness: null, command: [], problem: "its tool is missing" });
    expect(withLaunchers(unread).at(-1)).toEqual(
      expect.objectContaining({ name: "claude-gateway", problem: "its tool is missing" }),
    );
  });
});

describe("startsWith a launcher of another computer", () => {
  it("lists it as one the form can't use, with the command that does", () => {
    expect(remote().at(-1)?.problem).toBe(
      "it starts agents on another computer, so start it with bazhen agents launch devbox",
    );
  });

  it("says first what is wrong with its entry", () => {
    expect(remote({ problem: "devbox-server isn't there" }).at(-1)?.problem).toBe(
      "devbox-server isn't there",
    );
  });
});

describe("currentOf", () => {
  const [picked = CLAUDE_CODE] = withLaunchers(listedLauncher()).slice(-1);

  it("takes the launcher picked as it is now", () => {
    const now = currentOf(picked, read(listedLauncher({ started: "changed" })));
    expect(now.launcher?.started).toBe("changed");
  });

  it("takes one that has gone as one that can't be used, and says it has only once read", () => {
    const failed = { status: "failed", error: null } as const;
    expect([currentOf(picked, read()), currentOf(picked, failed)]).toEqual([
      { ...picked, problem: "config.toml no longer names it" },
      { ...picked, problem: "the launchers haven't been read again" },
    ]);
  });
});

describe("modelsOf", () => {
  it("gives a launcher the models its entry names, and a harness those it answered", () => {
    const answered = { status: "ready", models: [] } as const;
    const lists = { of: () => answered, ask: () => undefined };
    const [launcher = CLAUDE_CODE] = withLaunchers(listedLauncher()).slice(-1);
    expect([modelsOf(CLAUDE_CODE, lists), modelsOf(launcher, lists)]).toEqual([
      answered,
      { status: "ready", models: [{ id: "some-model", name: "some-model", description: null }] },
    ]);
  });
});
