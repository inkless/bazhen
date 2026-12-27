// @vitest-environment happy-dom
import { type ReactElement, act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { ListPage, ListSection } from "./ListPage.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let unmount = () => {};
afterEach(() => unmount());

function draw(shown: ReactElement) {
  const element = document.body.appendChild(document.createElement("div"));
  const root = createRoot(element);
  act(() => root.render(shown));
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  /** The words that name the element at `selector`. */
  const nameOf = (selector: string) => {
    const id = element.querySelector(selector)?.getAttribute("aria-labelledby");
    return element.querySelector(`[id="${id}"]`)?.textContent;
  };
  return { element, nameOf };
}

describe("ListPage", () => {
  it("is named by its title, and each section by its own", () => {
    const section = { id: "a", title: "Done", children: "None yet" };
    const page = { title: "Tasks", sections: "Lists" };
    const { nameOf } = draw(createElement(ListPage, page, createElement(ListSection, section)));
    expect([nameOf(".list-page"), nameOf(".list-section")]).toEqual(["Tasks", "Done"]);
  });

  it("has a search field only where it is given one", () => {
    const page = { title: "Tasks", sections: "Lists" };
    expect(draw(createElement(ListPage, page)).element.querySelector("input")).toBeNull();
    unmount();
    const search = { label: "Find a task", value: "sync", onChange: () => undefined };
    const { element } = draw(createElement(ListPage, { ...page, search }));
    const field = element.querySelector("input");
    expect([field?.type, element.querySelector("label")?.textContent, field?.value]).toEqual([
      "search",
      "Find a task",
      "sync",
    ]);
  });

  it("keeps the field's room while there is nothing to find yet", () => {
    const page = { title: "Tasks", sections: "Lists", search: "later" } as const;
    const { element } = draw(createElement(ListPage, page));
    expect(element.querySelector("input")).toBeNull();
    expect(element.querySelector(".list-page-head > .list-page-search-room")).not.toBeNull();
  });
});
