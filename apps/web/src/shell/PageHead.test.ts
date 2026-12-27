// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { PageHead } from "./PageHead.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it("has the way back before its title, and all else after it", () => {
  const element = document.body.appendChild(document.createElement("div"));
  const root = createRoot(element);
  const head = { title: "Settings", id: "head", back: "Back, " };
  act(() => root.render(createElement(PageHead, head, ", all of them")));
  expect(element.querySelector("header")?.textContent).toBe("Back, Settings, all of them");
  expect(element.querySelector("h1#head")?.textContent).toBe("Settings");
  act(() => root.unmount());
  element.remove();
});
