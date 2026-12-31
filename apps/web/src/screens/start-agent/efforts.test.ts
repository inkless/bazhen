import type { HarnessModel } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import type { OfferedModels } from "../../subjects/models.ts";
import { listedLauncher } from "../agent/agent.fixture.ts";
import { effortsOf } from "./efforts.ts";
import { CLAUDE_CODE, HARNESSES, type StartWith, startsWith } from "./start-with.ts";

const model = (id: string, ...efforts: string[]): HarnessModel => ({
  id,
  name: id,
  description: null,
  ...(efforts.length === 0 ? {} : { efforts }),
});
const listing = (...models: HarnessModel[]): OfferedModels => ({ status: "ready", models });
const FOUND = listing(
  model("big", "low", "high", "max"),
  model("small", "low", "high"),
  model("tiny"),
);
const [CLAUDE = CLAUDE_CODE, , OPENCODE = CLAUDE_CODE] = HARNESSES;

/** What a start of `startWith` on `picked` may be given. */
const offered = (
  startWith: StartWith,
  picked: string | null,
  isContinued = false,
  found = FOUND,
) => {
  const of = effortsOf({ startWith, model: picked, isContinued }, found);
  return of && [of.efforts.join(" "), of.hasMore];
};

const throughLauncher = (over: Parameters<typeof listedLauncher>[0]) =>
  startsWith({
    status: "ready",
    launchers: [listedLauncher(over)],
    harnesses: [],
    problem: null,
  }).at(-1) ?? CLAUDE;

describe("effortsOf", () => {
  it("offers a model's own efforts, in their order, and none for one that takes none", () => {
    expect([offered(CLAUDE, "big"), offered(CLAUDE, "small"), offered(CLAUDE, "tiny")]).toEqual([
      ["low high max", false],
      ["low high", false],
      ["", false],
    ]);
  });

  it("offers only what all models share where the model isn't known, and says when that isn't all", () => {
    const alike = listing(model("a", "low", "high"), model("b", "low", "high"));
    expect([
      offered(CLAUDE, null),
      offered(CLAUDE, "typed-in-config"),
      offered(CLAUDE, null, false, alike),
      offered(CLAUDE, null, false, listing(model("tiny"))),
    ]).toEqual([
      ["low high", true],
      ["low high", true],
      ["low high", false],
      ["", false],
    ]);
  });

  it("goes by config.toml's model for Default, but not for a past conversation", () => {
    const own = { ...CLAUDE, own: { model: "big", models: [] } };
    expect([offered(own, null), offered(own, null, true)]).toEqual([
      ["low high max", false],
      ["low high", true],
    ]);
  });

  it("offers opencode none before its model is known", () => {
    const own = { ...OPENCODE, own: { model: "small", models: [] } };
    expect([offered(OPENCODE, null), offered(OPENCODE, "big"), offered(own, null)]).toEqual([
      ["", false],
      ["low high max", false],
      ["low high", false],
    ]);
  });

  it("offers a launcher here none, and one of another computer those of a model listed there", () => {
    const remote = throughLauncher({ harness: "opencode", remote: true });
    expect([
      offered(throughLauncher({}), "big"),
      offered(remote, "big"),
      offered(remote, "gone"),
      offered(remote, null),
    ]).toEqual([
      ["", false],
      ["low high max", false],
      ["", false],
      ["", false],
    ]);
  });

  it("knows none while the models are being read or couldn't be", () => {
    expect([
      offered(CLAUDE, "big", false, { status: "reading" }),
      offered(CLAUDE, "big", false, { status: "failed", error: null }),
    ]).toEqual([null, null]);
  });
});
