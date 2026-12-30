// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import { AppKeysProvider } from "../keys/AppKeys.tsx";
import { appKeyHandlers } from "../keys/listen.ts";
import { navigate } from "../router.tsx";
import type { Route } from "../routes.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { GoTo } from "./GoTo.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
});

const nothing = () => undefined;

/** The actions Go to lists on the page of `route`, while both keys that open a shell are bound. */
function actionsOn(route: Route) {
  act(() => navigate(route));
  const handlers = appKeyHandlers(nothing);
  for (const action of ["shell.new", "shell.standalone"]) handlers.register(action, nothing);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const lists = { agents: [], tasks: [], shells: [], names: null, projects: [] };
  const asks = { onNames: nothing, onSeek: nothing };
  const does = { onOpenChange: nothing, close: nothing, onProject: nothing, onShell: nothing };
  const goTo = createElement(GoTo, { isOpen: true, ...lists, ...asks, ...does });
  act(() => root.render(createElement(AppKeysProvider, { handlers }, goTo)));
  const labels = [...document.querySelectorAll("[role=menuitem] .command-palette-label")];
  act(() => root.render(null));
  return labels.map((label) => label.textContent);
}

it("lists New shell on an agent's page alone, as elsewhere it is the standalone one", () => {
  const agent: Route = { name: "agent", id: wireId("agent", 1) };
  expect([actionsOn(agent), actionsOn({ name: "tasks" })]).toEqual([
    ["New shell, beside the agent shown if there is one", "New standalone shell"],
    ["New standalone shell"],
  ]);
});
