// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { LineContext, ScreenLine } from "./ScreenLine.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it("draws a line in its terminal's colours, in the frame's place for it or else where it stands", () => {
  const place = document.createElement("div");
  const own = document.createElement("div");
  const root = createRoot(own);
  const line = { theme: "light" as const, children: "lark-3" };
  const seen = [null, place].map((value) => {
    act(() => root.render(createElement(LineContext, { value }, createElement(ScreenLine, line))));
    return [own, place].map((at) => at.querySelector('[data-terminal="light"]')?.textContent);
  });
  expect(seen).toEqual([
    ["lark-3", undefined],
    [undefined, "lark-3"],
  ]);
  act(() => root.unmount());
});
