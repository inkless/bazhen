// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { usePresets } from "../../subjects/presets.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { PresetList } from "./PresetList.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** The part, over the presets as the page reads them. */
const Read = () => createElement(PresetList, { read: usePresets(true).read });

async function open(answer: () => unknown) {
  mount(answer, null).render(createElement(Read));
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
}
const words = (selector: string) =>
  [...document.querySelectorAll(selector)].map((e) => e.textContent);

describe("the presets in Settings", () => {
  it("each lead to what they say, as do the words for all, a person's own marked as theirs", async () => {
    const mine = presetDefinition("mine", { source: "user" });
    await open(() => presetsAnswer([LEAD, mine], { files: ["AGENTS.md", "prompts/minimal.md"] }));
    const ways = [...document.querySelectorAll("li a")];
    expect([
      words("li .preset-list-words"),
      ways.map((way) => [way.getAttribute("aria-label"), way.getAttribute("href")]),
    ]).toEqual([
      [
        "LeadWhat a lead does.",
        "MineYour fileWhat a mine does.",
        "StandardTold how to work with your other agents, nothing more.",
        "MinimalYour fileA few words about Bazhen, nothing more.",
        "All agentsYour fileWhat you tell every agent.",
      ],
      [
        ["Read Lead", "/presets/lead"],
        ["Read Mine", "/presets/mine"],
        ["Read Standard", "/presets/all/text"],
        ["Read Minimal", "/presets/all/minimal"],
        ["Read All agents", "/presets/all/own"],
      ],
    ]);
  });

  it("have the words for all in their list before there are any", async () => {
    await open(() => presetsAnswer([LEAD]));
    expect(words("li:last-child .preset-list-title")).toEqual(["All agents"]);
  });

  it("say why they can't be read", async () => {
    const problem = { code: "x", message: "It broke." };
    await open(() => Promise.reject(Object.assign(new Error("no"), { problem })));
    expect(words("[role=alert]")).toEqual(["Couldn't read the presets: It broke."]);
  });
});
