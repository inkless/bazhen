// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { Button, type ButtonProps } from "./Button.tsx";
import { Tooltip, type TooltipProps } from "./Tooltip.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const label: ButtonProps = { children: "Details" };
const tooltip: TooltipProps = {
  text: "Hide Details",
  defaultOpen: true,
  children: createElement(Button, label),
};
const tips = () => document.querySelectorAll("[role=tooltip]").length;

it("closes on Escape, which still reaches what it was pressed in", () => {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const field = document.body.appendChild(document.createElement("textarea"));
  act(() => root.render(createElement(Tooltip, tooltip)));
  const heard: string[] = [];
  field.addEventListener("keydown", ({ key }) => heard.push(key));
  const before = tips();
  act(
    () => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })),
  );
  expect([before, heard, tips()]).toEqual([1, ["Escape"], 0]);
  act(() => root.unmount());
});
