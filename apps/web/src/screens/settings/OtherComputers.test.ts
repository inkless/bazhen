// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import type { Capability } from "../../host/host.ts";
import { OtherComputers } from "./OtherComputers.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The section in a host that can `capabilities`, and how often it had the app ask for a computer. */
function open(capabilities: readonly Capability[]) {
  let asked = 0;
  const host = {
    ...fakeHost().host,
    capabilities: new Set(capabilities),
    addComputer: () => {
      asked += 1;
    },
  };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() =>
    root.render(createElement(HostContext, { value: host }, createElement(OtherComputers))),
  );
  return () => asked;
}

describe("Other computers", () => {
  it("has the desktop app ask for one to add", () => {
    const asked = open(["addComputer"]);
    act(() => document.querySelector("button")?.click());
    expect(asked()).toBe(1);
  });

  it("isn't there where the app can't add one", () => {
    open(["notify", "badge"]);
    expect(document.querySelector("section")).toBeNull();
  });
});
