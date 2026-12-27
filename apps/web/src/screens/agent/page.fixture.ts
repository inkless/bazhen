import { type FunctionComponent, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

/** Takes everything `draw` drew off the page: for a test's `afterEach`. */
export function clear() {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
}

/** `component` drawn into the page, and `again` to draw it with other props. */
export function draw<P extends object>(component: FunctionComponent<P>, props: P) {
  const box = document.body.appendChild(document.createElement("div"));
  const root = createRoot(box);
  roots.push(root);
  const again = (next: P) => act(() => root.render(createElement(component, next)));
  again(props);
  return { box, again };
}

export const buttons = () => [...document.querySelectorAll<HTMLElement>("button")];

/** Presses the first button whose words, or name if it is an icon, start with `label`. */
export const press = (label: string) =>
  act(() =>
    buttons()
      .find((button) => (button.getAttribute("aria-label") ?? button.textContent).startsWith(label))
      ?.click(),
  );
