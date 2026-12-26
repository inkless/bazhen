// @vitest-environment happy-dom
import { act, createElement, Fragment } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { LastUsed, Problem } from "./fields.tsx";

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
