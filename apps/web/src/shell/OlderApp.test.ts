// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { APP, desktopComputers, fakeBridge } from "../host/app-computers.fixture.ts";
import { appComputers } from "../host/app-computers.ts";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import type { ThisBazhen, Update } from "../subjects/updates.ts";
import { thisBazhen, update, updatesBody } from "../subjects/updates.fixture.ts";
import { ConnectionBanner } from "./Connection.tsx";
import { ToastsProvider } from "./toasts.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
const unmount = () => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
};
afterEach(unmount);

const NOT_DUE = { isDue: false, reload: () => undefined, close: () => undefined };
const inApp = () => appComputers(fakeBridge(desktopComputers()).bridge);

/** A host in the app, or in a browser where `computers` is null, which keeps what it is given to keep. */
const hostOf = (computers: ReturnType<typeof inApp> | null) => {
  const fake = fakeHost();
  return { ...fake, host: { ...fake.host, computers } };
};

/** The banner of a page on `host`, over the Bazhen `runs`, which knows of `newer`. */
async function open(
  runs: ThisBazhen | null,
  { host } = hostOf(inApp()),
  newer: Update | null = null,
) {
  const fake = fakeSubjects(undefined, () => ({ body: updatesBody(newer, "on", runs) }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const banner = createElement(ConnectionBanner, { renewal: NOT_DUE });
  act(() =>
    root.render(
      createElement(
        HostContext,
        { value: host },
        createElement(fake.Provide, null, createElement(ToastsProvider, null, banner)),
      ),
    ),
  );
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
  /** Another Bazhen runs from now on, and knows of `next`. */
  const hears = (now: ThisBazhen, next: Update | null = null) =>
    act(() => fake.view(fake.subOf("updates"), updatesBody(next, "on", now)));
  return { hears };
}

const line = () => document.querySelector('[role="status"]')?.textContent ?? "";
const press = (name: string) =>
  act(async () =>
    [...document.querySelectorAll<HTMLButtonElement>("button")]
      .find((button) => (button.getAttribute("aria-label") ?? button.textContent) === name)
      ?.click(),
  );

const NEWER = thisBazhen({ version: "0.3.0" });
const SAID = "There's a newer version of the desktop app.Get 0.3";

describe("the line that the app is older than the Bazhen it shows", () => {
  it("comes in the app alone, once a newer Bazhen runs", async () => {
    const { hears } = await open(thisBazhen({ version: APP }));
    const seen = [line()];
    hears(NEWER);
    seen.push(line());
    unmount();
    await open(NEWER, hostOf(null));
    seen.push(line());
    expect(seen).toEqual(["", SAID, ""]);
  });

  it("says nothing of a Bazhen that is older, is a checkout's or can't tell which it is", async () => {
    const seen: string[] = [];
    for (const runs of [
      thisBazhen({ version: "0.1.0" }),
      thisBazhen({ version: "0.3.0", checkout: true }),
      null,
      NEWER,
    ]) {
      await open(runs);
      seen.push(line());
      unmount();
    }
    expect(seen).toEqual(["", "", "", SAID]);
  });

  it("comes after the line that a newer Bazhen is here", async () => {
    const { hears } = await open(NEWER, undefined, update({ command: null, version: "0.4.0" }));
    const seen = [line()];
    hears(NEWER, update({ command: null, version: "0.4.0", closed: true }));
    seen.push(line());
    expect(seen).toEqual(["Bazhen 0.4 is here. What's new", SAID]);
  });

  it("opens the page of the version that runs, where the app's files are", async () => {
    const at = hostOf(inApp());
    await open(NEWER, at);
    await press("Get 0.3");
    expect(at.opened).toEqual(["https://github.com/inkless/bazhen/releases/tag/v0.3.0"]);
  });

  it("is closed for that version, also in the next page, and is back for one newer still", async () => {
    const at = hostOf(inApp());
    await open(NEWER, at);
    await press("Close");
    const seen = [line()];
    unmount();
    const { hears } = await open(NEWER, at);
    seen.push(line());
    hears(thisBazhen({ version: "0.4.0" }));
    seen.push(line());
    expect(seen).toEqual(["", "", "There's a newer version of the desktop app.Get 0.4"]);
  });
});
