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
  it("each lead to what they say, a person's own marked as theirs", async () => {
    await open(() => presetsAnswer([LEAD, presetDefinition("mine", { source: "user" })]));
    const ways = [...document.querySelectorAll("a")];
    expect([
      words("li .preset-list-words"),
      ways.map((way) => [way.getAttribute("aria-label"), way.getAttribute("href")]),
    ]).toEqual([
      ["LeadWhat a lead does.", "MineYour fileWhat a mine does."],
      [
        ["Read Lead", "/presets/lead"],
        ["Read Mine", "/presets/mine"],
      ],
    ]);
  });

  it("say why they can't be read", async () => {
    const problem = { code: "x", message: "It broke." };
    await open(() => Promise.reject(Object.assign(new Error("no"), { problem })));
    expect(words("[role=alert]")).toEqual(["Couldn't read the presets: It broke."]);
  });
});
