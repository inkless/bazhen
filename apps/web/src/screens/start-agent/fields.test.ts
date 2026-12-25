// @vitest-environment happy-dom
import { act, createElement, Fragment } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { Folders, Problem } from "./fields.tsx";

const { mount, unmount } = mounted();
afterEach(unmount);

const texts = (selector: string) =>
  [...document.querySelectorAll(selector)].map((element) => element.textContent);

describe("Folders", () => {
  it("offers the first three, and gives the one pressed", () => {
    const picked: string[] = [];
    const folders = ["/a", "/b", "/c", "/d"];
    const onPick = (folder: string) => void picked.push(folder);
    mount(() => undefined, null).render(
      createElement(Folders, { isDisabled: false, folders, onPick }),
    );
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
