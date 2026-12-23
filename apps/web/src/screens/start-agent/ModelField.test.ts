// @vitest-environment happy-dom
import type { HarnessModel } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { ModelField } from "./ModelField.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const OPUS = { id: "opus", name: "Opus", description: "For complex work" };
const SONNET = { id: "sonnet", name: "Sonnet", description: null };

/** Draws the field with `model` chosen, over a daemon answering `reply`. */
async function draw(model: HarnessModel | null, reply: () => unknown) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const field = createElement(ModelField, {
    harness: "claude-code",
    model,
    isDisabled: false,
    onModel: () => undefined,
  });
  await act(async () => root.render(createElement(fakeSubjects(reply).Provide, null, field)));
  const select = document.querySelector("select");
  return {
    offered: [...document.querySelectorAll("option")].map((option) => option.textContent),
    chosen: select?.selectedOptions[0]?.textContent,
    says: document.getElementById(select?.getAttribute("aria-describedby") ?? "")?.textContent,
  };
}

const unlisted = () => Promise.reject(new Error("it exited with 1"));

describe("ModelField", () => {
  it("offers the harness's models after Default, which it says the settings pick", async () => {
    expect(await draw(null, () => ({ models: [OPUS, SONNET] }))).toEqual({
      offered: ["Default", "Opus", "Sonnet"],
      chosen: "Default",
      says: "Default is the model that Claude Code's own settings pick.",
    });
  });

  it("offers Default alone when the harness can't list its models, and says so", async () => {
    expect(await draw(null, unlisted)).toEqual({
      offered: ["Default"],
      chosen: "Default",
      says: expect.stringContaining("Couldn't read the others"),
    });
  });

  it("shows the model chosen even when the list no longer has it", async () => {
    expect(await draw(OPUS, () => ({ models: [SONNET] }))).toEqual({
      offered: ["Default", "Opus", "Sonnet"],
      chosen: "Opus",
      says: "For complex work",
    });
  });
});
