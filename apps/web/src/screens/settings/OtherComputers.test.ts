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

/** The section in a host that can `capabilities`, and what it asked the app for. */
function open(capabilities: readonly Capability[]) {
  const asked: string[] = [];
  const host = {
    ...fakeHost().host,
    capabilities: new Set(capabilities),
    addComputer: () => void asked.push("add"),
    manageComputers: () => void asked.push("manage"),
  };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() =>
    root.render(createElement(HostContext, { value: host }, createElement(OtherComputers))),
  );
  return asked;
}
const buttons = () => [...document.querySelectorAll("button")];

describe("Other computers", () => {
  it("has the desktop app ask for one to add", () => {
    const asked = open(["addComputer"]);
    act(() => document.querySelector("button")?.click());
    expect(asked).toEqual(["add"]);
  });

  it("has the app open its page to manage them", () => {
    const asked = open(["addComputer", "manageComputers"]);
    act(() =>
      buttons()
        .find(({ textContent }) => textContent === "Manage computers")
        ?.click(),
    );
    expect(asked).toEqual(["manage"]);
  });

  it("offers to manage them only in an app that has the page for it", () => {
    open(["addComputer"]);
    open(["addComputer", "manageComputers"]);
    const offered = [...document.querySelectorAll("section")].map((section) =>
      [...section.querySelectorAll("button")].map(({ textContent }) => textContent),
    );
    expect(offered).toEqual([["Add a computer"], ["Add a computer", "Manage computers"]]);
  });

  it("isn't there where the app can't add one", () => {
    open(["notify", "badge"]);
    expect(document.querySelector("section")).toBeNull();
  });
});
