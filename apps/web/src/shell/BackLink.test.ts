// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import { BackLink } from "./BackLink.tsx";
import { navigate } from "./router.tsx";

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** Draws the link afresh, as a page loading does, and answers where it leads. */
function leadsTo() {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(BackLink)));
  return () => document.querySelector("a")?.getAttribute("href");
}

/** Loads the page at `path`, as its address typed does. */
const load = (path: string) => window.history.replaceState(null, "", path);

it("leads to the page this one was opened from, and there in one press", () => {
  load("/agents/a%201");
  act(() => navigate({ name: "settings" }));
  const to = leadsTo()();
  act(() => document.querySelector("a")?.click());
  expect([to, window.location.pathname]).toEqual(["/agents/a%201", "/agents/a%201"]);
});

it("leads home from a page opened by its address, or from one that is no page", () => {
  load("/settings");
  const to = leadsTo();
  const byAddress = to();
  load("/nowhere");
  act(() => navigate({ name: "settings" }));
  expect([byAddress, to()]).toEqual(["/needs-you", "/needs-you"]);
});

it("still leads there once the page is asked for again, or its address is put in place", () => {
  load("/tasks");
  act(() => navigate({ name: "settings" }));
  const to = leadsTo();
  act(() => navigate({ name: "settings" }));
  const again = to();
  act(() => navigate({ name: "settings" }, { replace: true }));
  expect([again, to()]).toEqual(["/tasks", "/tasks"]);
});
