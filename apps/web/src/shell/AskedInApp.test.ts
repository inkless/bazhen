// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { desktopComputers, fakeBridge } from "../host/app-computers.fixture.ts";
import { appComputers } from "../host/app-computers.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeHost } from "../host/host.fixture.ts";
import { AskedInApp } from "./AskedInApp.tsx";

it("goes to Settings once the person asks for a computer's window in the app, and not before", () => {
  window.history.replaceState(null, "", "/tasks");
  const { bridge, open } = fakeBridge(desktopComputers());
  const computers = appComputers(bridge);
  const root = createRoot(document.createElement("div"));
  const host = { ...fakeHost().host, computers };
  act(() => root.render(createElement(HostContext, { value: host }, createElement(AskedInApp))));
  const before = window.location.pathname;
  act(() => open({ what: "add" }));
  // It is left for the screen to take, which has the window.
  expect([before, window.location.pathname, computers.asked()]).toEqual([
    "/tasks",
    "/settings",
    { what: "add" },
  ]);
  act(() => root.unmount());
});
