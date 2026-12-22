// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { ProjectsProvider } from "../project.tsx";
import { AppKeysProvider } from "./AppKeys.tsx";
import { appKeyHandlers } from "./listen.ts";
import { PageKeys } from "./PageKeys.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** Draws the page's keys, and gives what the app keys they stand for did, and what they say. */
function draw() {
  const done: string[] = [];
  const handlers = appKeyHandlers(() => {});
  handlers.register("tasks", () => done.push("tasks"));
  const container = document.createElement("div");
  const root = createRoot(container);
  roots.push(root);
  const keys = createElement(PageKeys, { show: () => {}, backRef: { current: () => false } });
  const app = createElement(AppKeysProvider, { handlers }, keys);
  const page = createElement(
    fakeSubjects().Provide,
    null,
    createElement(ProjectsProvider, null, app),
  );
  act(() => root.render(createElement(HostContext, { value: fakeHost().host }, page)));
  return { done, says: () => container.querySelector("[role=status]")?.textContent };
}

function press(key: string) {
  act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key, code: "" })));
}

describe("PageKeys", () => {
  it("says what G waits for until the next key, which does what the app key it stands for does", () => {
    const { done, says } = draw();
    const said = [says()];
    for (const key of ["g", "Escape", "g", "t"]) {
      press(key);
      said.push(says());
    }
    const line = "g then n Needs you · t Tasks";
    expect([said, done]).toEqual([["", line, "", line, ""], ["tasks"]]);
  });
});
