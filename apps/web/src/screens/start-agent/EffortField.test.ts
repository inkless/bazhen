// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { choiceWords, openSelect, saidUnder, selectButton } from "../select.fixture.ts";
import { EffortField, type EffortFieldProps } from "./EffortField.tsx";
import { CLAUDE_CODE } from "./start-with.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** Draws the field, or what `over` makes of it, alone in the page. */
function draw(over: Partial<EffortFieldProps> = {}) {
  for (const root of roots.splice(0)) act(() => root.unmount());
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const props = {
    startWith: CLAUDE_CODE,
    model: null,
    offered: { efforts: ["low", "high"], hasMore: false },
    effort: null,
    isContinued: false,
    isDisabled: false,
    onEffort: () => undefined,
    ...over,
  };
  act(() => root.render(createElement(EffortField, props)));
  return saidUnder("Effort");
}

const BY_DEFAULT = "Default is the effort that Claude Code's own settings pick.";

describe("EffortField", () => {
  it("offers the efforts after Default, in the harness's own words", async () => {
    draw({ effort: "high" });
    const chosen = selectButton("Effort")?.textContent;
    await openSelect("Effort");
    expect([chosen, choiceWords().map(([name]) => name)]).toEqual([
      "Effort: high",
      ["Default", "low", "high"],
    ]);
  });

  it("isn't there where nothing is offered, or that isn't known", () => {
    const drawn = [{ efforts: [], hasMore: false }, null].map((offered) => {
      draw({ offered });
      return selectButton("Effort");
    });
    expect(drawn).toEqual([undefined, undefined]);
  });

  it("says what Default is: the settings' effort, config.toml's on its own model, or a conversation's", () => {
    const startWith = { ...CLAUDE_CODE, own: { model: "big", effort: "high", models: [] } };
    const byConfig = "Default is high, as config.toml says for Claude Code.";
    expect([
      draw(),
      draw({ startWith }),
      draw({ startWith, model: "big" }),
      draw({ startWith, model: "small" }),
      draw({ startWith, isContinued: true }),
    ]).toEqual([
      BY_DEFAULT,
      byConfig,
      byConfig,
      BY_DEFAULT,
      "Default leaves the effort to Claude Code, which may keep the conversation's own.",
    ]);
  });

  it("says how to get the efforts that not all models have, until a model is picked", () => {
    const offered = { efforts: ["low"], hasMore: true };
    expect([draw({ offered }), draw({ offered, model: "typed" })]).toEqual([
      `${BY_DEFAULT} Pick a model for more levels.`,
      BY_DEFAULT,
    ]);
  });
});
