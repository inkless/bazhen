// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { StoresContext } from "../store/hooks.ts";
import { fakeStores } from "../store/stores.fixture.ts";
import { useConnection } from "./connection.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** Says the connection as it renders. */
function Says() {
  const { link, anotherBuild } = useConnection();
  return `${link}${anotherBuild ? " +build" : ""}`;
}

describe("useConnection", () => {
  it("renders again with each change of the connection", () => {
    const fake = fakeStores();
    const page = document.createElement("div");
    const root = createRoot(page);
    roots.push(root);
    act(() =>
      root.render(createElement(StoresContext, { value: fake.stores }, createElement(Says))),
    );
    const seen = [page.textContent];
    act(() => fake.down());
    seen.push(page.textContent);
    act(() => fake.anotherBuild(true));
    seen.push(page.textContent);
    expect(seen).toEqual(["up", "down", "down +build"]);
  });
});
