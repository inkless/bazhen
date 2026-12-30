// @vitest-environment happy-dom
import { act, createElement, Fragment } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { choices, choiceWords, choose, openSelect } from "../select.fixture.ts";
import { LastUsed, OrDefault, Problem } from "./fields.tsx";

const { mount, unmount } = mounted();
afterEach(unmount);

const texts = (selector: string) =>
  [...document.querySelectorAll(selector)].map((element) => element.textContent);

describe("LastUsed", () => {
  it("offers the first three folders last used, and gives the one pressed", () => {
    const picked: string[] = [];
    const folders = ["/a", "/b", "/c", "/d"].map((folder, i) => ({
      id: `dir_${i}`,
      folder,
      usedAt: "2026-12-20T10:00:00Z",
    }));
    const page = mount(() => undefined, null);
    const onPick = (folder: string) => void picked.push(folder);
    page.render(createElement(LastUsed, { isDisabled: false, onPick }));
    act(() => page.fake.view(1, { fields: {}, lists: { folders } }));
    act(() => document.querySelectorAll<HTMLElement>("[role=group] button")[1]?.click());
    expect([texts("[role=group] button"), picked]).toEqual([["/a", "/b", "/c"], ["/b"]]);
  });
});

/** Draws a choice of `count` models, and what is picked of them. */
const draw = (count: number, chosen: string | null, isReading = false) => {
  const picked: (string | null)[] = [];
  const list = Array.from({ length: count }, (_, i) => ({
    id: `maker/m${i}`,
    label: `Model ${i}`,
  }));
  const field = createElement(OrDefault, {
    label: "Model",
    choices: list,
    chosen,
    isReading,
    isDisabled: false,
    onChoose: (id) => void picked.push(id),
  });
  mount(() => undefined, null).render(field);
  return picked;
};
const filter = () => document.querySelector(".select-filter");
const type = (text: string) =>
  act(() => {
    const input = document.querySelector<HTMLInputElement>("input");
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(HTMLInputElement.prototype, "value", text, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });

describe("OrDefault", () => {
  it("offers Default first, which names none", async () => {
    const picked = draw(2, "maker/m1");
    await openSelect("Model");
    const offered = choiceWords();
    await choose("Model", "Default");
    expect([offered, choices().length, picked]).toEqual([
      [["Default"], ["Model 0"], ["Model 1"]],
      0,
      [null],
    ]);
  });

  it("has a filter once there are more than eight, or while more may come", async () => {
    const has = [];
    for (const [count, isReading] of [
      [8, false],
      [9, false],
      [0, true],
    ] as const) {
      draw(count, null, isReading);
      await openSelect("Model");
      has.push(filter() !== null);
      unmount();
    }
    expect(has).toEqual([false, true, true]);
  });
});

describe("the filter of OrDefault", () => {
  it("finds a model by its words typed together, and by its id", async () => {
    draw(11, null);
    await openSelect("Model");
    const found = ["model1", "makerm2", "odel1"].map((typed) => {
      type(typed);
      return choiceWords();
    });
    expect(found).toEqual([[["Model 1"], ["Model 10"]], [["Model 2"]], []]);
  });
});

describe("Problem", () => {
  it("says why something is wrong, and nothing where nothing is", () => {
    const problems = [
      createElement(Problem, { key: 1, id: "one", why: "It is taken" }),
      createElement(Problem, { key: 2, id: "two", why: null }),
    ];
    mount(() => undefined, null).render(createElement(Fragment, null, problems));
    expect(texts("[role=alert]")).toEqual(["It is taken"]);
  });
});
