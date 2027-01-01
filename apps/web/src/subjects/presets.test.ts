import { describe, expect, it } from "vitest";
import { type PresetBook, byPriority, definitionOf, presetOf } from "./presets.ts";
import { presetDefinition } from "./presets.fixture.ts";

const agent = (id: string, preset?: string) => ({
  id,
  labels: preset === undefined ? {} : { preset },
  pinned: false,
});

const book = (...presets: ReturnType<typeof presetDefinition>[]): PresetBook =>
  new Map(presets.map((preset) => [preset.key, preset]));

const order = (agents: ReturnType<typeof agent>[], presets: PresetBook) =>
  byPriority(agents, presets)
    .map(({ id }) => id)
    .join("");

describe("presetOf", () => {
  it("is the agent's preset label, whatever else it is labelled with, and null without one", () => {
    expect(
      [{ preset: "lead", task: "t-1" }, { task: "t-1" }].map((labels) => presetOf({ labels })),
    ).toEqual(["lead", null]);
  });
});

describe("byPriority", () => {
  it("puts a higher priority first and keeps equals as they come, one below 0 last", () => {
    const presets = book(
      presetDefinition("qa", { priority: -1 }),
      presetDefinition("dev"),
      presetDefinition("boss", { priority: 5 }),
    );
    const agents = [agent("a", "qa"), agent("b", "dev"), agent("c"), agent("d", "boss")];
    expect(order([...agents, agent("e", "dev"), agent("f", "boss")], presets)).toBe("dfbcea");
  });

  it("goes by the file and by no preset's name, the one the lead had before included", () => {
    const names = ["worker", "reviewer", "lead", "coordinator"];
    const agents = [...names.map((name) => agent(name.charAt(0), name)), agent("-")];
    const unlisted = book(...names.map((name) => presetDefinition(name)));
    const workerFirst = book(presetDefinition("worker", { priority: 1 }));
    expect([
      order(agents, book()),
      order(agents, unlisted),
      order(agents.toReversed(), workerFirst),
    ]).toEqual(["wrlc-", "wrlc-", "w-clr"]);
  });
});

describe("byPriority of pinned agents", () => {
  it("puts them before the rest, each part by priority, and equals as they come", () => {
    const presets = book(presetDefinition("dev"), presetDefinition("boss", { priority: 5 }));
    const pinned = (id: string, preset: string) => ({ ...agent(id, preset), pinned: true });
    const agents = [
      agent("a", "dev"),
      agent("b", "boss"),
      pinned("c", "dev"),
      pinned("d", "dev"),
      pinned("e", "boss"),
      agent("f", "dev"),
    ];
    expect(order(agents, presets)).toBe("ecdbaf");
  });
});

describe("definitionOf", () => {
  it("is none for an agent with no preset, nor for one whose preset is gone", () => {
    const presets = book(presetDefinition("dev"));
    expect(
      [agent("a", "dev"), agent("b"), agent("c", "gone")].map((a) => definitionOf(a, presets)?.key),
    ).toEqual(["dev", undefined, undefined]);
  });
});
