// @vitest-environment happy-dom
import type {
  HarnessId,
  HarnessModel,
  LaunchersResponse,
  ListedLauncher,
} from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { OfferedModels } from "../../subjects/models.ts";
import { listedLauncher } from "../agent/agent.fixture.ts";
import { choiceWords, openSelect, saidUnder, selectButton } from "../select.fixture.ts";
import { ModelField } from "./ModelField.tsx";
import { CLAUDE_CODE, type StartWith, startsWith } from "./start-with.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const OPUS = { id: "opus", name: "Opus", description: "For complex work" };
const SONNET = { id: "sonnet", name: "Sonnet", description: null };

/** Draws the field with `model` chosen, over the harness's answer `found`. */
async function draw(
  model: HarnessModel | null,
  found: OfferedModels,
  isContinued = false,
  startWith: StartWith = CLAUDE_CODE,
  hasEffort = false,
) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const asked: HarnessId[] = [];
  const field = createElement(ModelField, {
    startWith,
    models: { of: () => found, ask: (harness) => asked.push(harness) },
    model,
    isContinued,
    hasEffort,
    isDisabled: false,
    onModel: () => undefined,
  });
  act(() => root.render(field));
  const says = saidUnder("Model");
  const chosen = selectButton("Model")?.textContent.replace("Model: ", "");
  await openSelect("Model");
  const offered = choiceWords().map(([name]) => name);
  act(() => root.render(null));
  document.body.replaceChildren();
  return { offered, chosen, says, asked };
}

const listing = (...models: HarnessModel[]): OfferedModels => ({ status: "ready", models });
const failed: OfferedModels = {
  status: "failed",
  error: { problem: { code: "unavailable", message: "Claude Code exited with 1" } },
};
const BY_DEFAULT = "Default is the model that Claude Code's own settings pick.";

/** What config.toml says, as it was read. */
const read = (says: Partial<LaunchersResponse>) => ({
  status: "ready" as const,
  launchers: [],
  harnesses: [],
  problem: null,
  ...says,
});

/** Draws the field for a launcher whose entry names `models`, over a harness that has Opus. */
const through = (models: string[], isContinued = false, own: Partial<ListedLauncher> = {}) => {
  const launchers = [listedLauncher({ models, ...own })];
  const [startWith] = startsWith(read({ launchers })).slice(-1);
  return draw(null, listing(OPUS), isContinued, startWith);
};

describe("ModelField", () => {
  it("offers the harness's models after Default, which it says the settings pick", async () => {
    expect(await draw(null, listing(OPUS, SONNET))).toEqual({
      offered: ["Default", "Opus", "Sonnet"],
      chosen: "Default",
      says: BY_DEFAULT,
      asked: ["claude-code"],
    });
  });

  it("names the model and effort config.toml gives a launcher as Default, but not for a past conversation", async () => {
    const own = { model: "big", effort: "high" };
    expect([
      (await through([], false, own)).says,
      (await through([], false, { effort: "high" })).says,
      (await through([], true, own)).says,
    ]).toEqual([
      "Default is big at high effort, as config.toml says for claude-gateway.",
      "Default is the model that claude-gateway picks at high effort, as config.toml says for claude-gateway.",
      "Default leaves the model to claude-gateway, which may keep the conversation's own.",
    ]);
  });

  it("speaks of a launcher's effort under Default alone, as another model goes without it", async () => {
    const launchers = [listedLauncher({ models: ["big", "small"], model: "big", effort: "high" })];
    const [startWith] = startsWith(read({ launchers })).slice(-1);
    const small = { id: "small", name: "small", description: null };
    expect([
      (await draw(null, listing(), false, startWith)).says,
      (await draw(small, listing(), false, startWith)).says,
    ]).toEqual(["Default is big at high effort, as config.toml says for claude-gateway.", ""]);
  });

  it("names the model and effort config.toml gives a harness as Default, and offers its models after the harness's", async () => {
    const own = { model: "big[1m]", effort: "high", models: ["opus", "big[1m]"] };
    const [claude, codex] = startsWith(read({ harnesses: [{ harness: "claude-code", ...own }] }));
    expect([
      await draw(null, listing(OPUS), false, claude),
      (await draw(null, listing(OPUS), true, claude)).says,
      (await draw(null, listing(OPUS), false, codex)).says,
    ]).toEqual([
      {
        offered: ["Default", "Opus", "big[1m]"],
        chosen: "Default",
        says: "Default is big[1m] at high effort, as config.toml says for Claude Code.",
        asked: ["claude-code"],
      },
      "Default leaves the model to Claude Code, which may keep the conversation's own.",
      "Default is the model that Codex's own settings pick.",
    ]);
  });

  it("leaves config.toml's effort to the effort's own field, where there is one", async () => {
    const said = [];
    for (const own of [{ model: "big[1m]", effort: "high" }, { effort: "high" }]) {
      const harnesses = [{ harness: "claude-code" as const, models: [], ...own }];
      const [claude] = startsWith(read({ harnesses }));
      said.push((await draw(null, listing(OPUS), false, claude, true)).says);
    }
    expect(said).toEqual(["Default is big[1m], as config.toml says for Claude Code.", BY_DEFAULT]);
  });

  it("offers a launcher's own models, asking no harness, and leaves Default to the launcher", async () => {
    const byDefault = "Default is the model that claude-gateway picks.";
    expect([
      await through(["big", "small"]),
      await through([]),
      (await through([], true)).says,
    ]).toEqual([
      { offered: ["Default", "big", "small"], chosen: "Default", says: byDefault, asked: [] },
      { offered: ["Default"], chosen: "Default", says: byDefault, asked: [] },
      "Default leaves the model to claude-gateway, which may keep the conversation's own.",
    ]);
  });

  it("says that Default may keep the model of a conversation gone on from", async () => {
    expect((await draw(null, listing(OPUS), true)).says).toBe(
      "Default leaves the model to Claude Code, which may keep the conversation's own.",
    );
  });

  it("says that the list is being read, or why it can't be, whatever is chosen", async () => {
    const reading: OfferedModels = { status: "reading" };
    const all = [];
    for (const [model, found] of [
      [null, reading],
      [OPUS, reading],
      [null, failed],
      [OPUS, failed],
    ] as const) {
      all.push(await draw(model, found));
    }
    expect(all.map(({ says }) => says)).toEqual([
      `${BY_DEFAULT} Asking Claude Code for its models…`,
      "For complex work. Asking Claude Code for its models…",
      `${BY_DEFAULT} Couldn't read its models: Claude Code exited with 1`,
      "For complex work. Couldn't read its models: Claude Code exited with 1",
    ]);
  });

  it("shows the model chosen even when the list no longer has it, and says so", async () => {
    expect(await draw(OPUS, listing(SONNET))).toEqual(
      expect.objectContaining({
        offered: ["Default", "Opus", "Sonnet"],
        chosen: "Opus",
        says: "For complex work. Claude Code doesn't list Opus now.",
      }),
    );
  });

  it("tells models of one name apart by their ids", async () => {
    const other = { ...OPUS, id: "opus-1m" };
    expect(await draw(other, listing(OPUS, other, SONNET))).toEqual(
      expect.objectContaining({
        offered: ["Default", "Opus (opus)", "Opus (opus-1m)", "Sonnet"],
        chosen: "Opus (opus-1m)",
      }),
    );
  });

  it("adds no stop to a description that ends in an ellipsis", async () => {
    const more = { ...OPUS, description: "For complex work…" };
    expect((await draw(more, listing(more))).says).toBe("For complex work…");
  });

  it("says when no models were offered", async () => {
    expect((await draw(null, listing())).says).toBe(`${BY_DEFAULT} Claude Code offered no models.`);
  });
});
