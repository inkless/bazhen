// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import type { Update } from "../subjects/updates.ts";
import { update, updatesBody } from "../subjects/updates.fixture.ts";
import { ConnectionBanner } from "./Connection.tsx";
import { ToastsProvider } from "./toasts.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const nothing = () => undefined;

/** The banner over a daemon that knows of `newer`, and answers an action with `answer`. */
async function open(newer: Update | null, answer: () => unknown = () => ({})) {
  const fake = fakeSubjects(answer, () => ({ body: updatesBody(newer) }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const { host } = fakeHost();
  const draw = (isDue = false) => {
    const renewal = { isDue, reload: nothing, close: nothing };
    const banner = createElement(
      HostContext,
      { value: host },
      createElement(ConnectionBanner, { renewal }),
    );
    act(() =>
      root.render(createElement(fake.Provide, null, createElement(ToastsProvider, null, banner))),
    );
  };
  draw();
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
  /** The daemon says of the newer version what `now` is. */
  const hears = (now: Update | null) =>
    act(() => fake.view(fake.subOf("updates"), updatesBody(now)));
  const posts = () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
  return { fake, draw, hears, posts };
}

const line = () => document.querySelector('[role="status"]')?.textContent ?? "";
const press = (name: string) =>
  act(async () =>
    [...document.querySelectorAll<HTMLButtonElement>("button")]
      .find((button) => (button.getAttribute("aria-label") ?? button.textContent) === name)
      ?.click(),
  );
const panel = () => document.querySelector('[role="dialog"]');
const toasts = () => [...document.querySelectorAll(".toast-message")].map((m) => m.textContent);

const HERE = "Bazhen 0.3 is here. What's new";

describe("the line that a newer Bazhen is here", () => {
  it("says so with the command that updates, and without one where there is none", async () => {
    const { hears } = await open(update());
    const seen = [line()];
    hears(update({ command: null }));
    seen.push(line());
    hears(null);
    seen.push(line());
    expect(seen).toEqual([`${HERE}brew upgrade bazhenCopy`, HERE, ""]);
  });

  it("comes after a lost connection and after the word that Bazhen was updated", async () => {
    const { fake, draw } = await open(update({ command: null }));
    draw(true);
    const seen = [line()];
    act(() => fake.down());
    seen.push(line());
    act(() => fake.up());
    draw(false);
    seen.push(line());
    expect(seen).toEqual([
      "Bazhen was updated. Reload to use the new version.Reload",
      "Can't reach Bazhen. Showing what it last said.",
      HERE,
    ]);
  });

  it("is closed for the version it shows, and is back for one newer still", async () => {
    const { hears, posts } = await open(update({ command: null }));
    await press("Close");
    hears(update({ command: null, closed: true }));
    const seen = [line()];
    hears(update({ command: null, version: "0.4.0" }));
    seen.push(line());
    expect([posts(), seen]).toEqual([
      [["/v1/updates/close", { version: "0.3.0" }]],
      ["", "Bazhen 0.4 is here. What's new"],
    ]);
  });

  it("stays, and says why, where it couldn't be closed", async () => {
    await open(update({ command: null }), () => Promise.reject(new Error("no")));
    await press("Close");
    expect([line(), toasts()]).toEqual([HERE, ["The line wasn't closed. Try again."]]);
  });
});

describe("what's new", () => {
  it("shows the lines of news as text, the way to all changes and how to update", async () => {
    await open(update({ news: ["<b>Bold</b> & new."] }));
    await press("What's new");
    const link = panel()?.querySelector("a");
    expect([
      [...document.querySelectorAll('[role="dialog"] li')].map((li) => li.textContent),
      link?.getAttribute("href"),
      link?.rel,
      panel()?.querySelector(".new-version-how")?.textContent,
    ]).toEqual([
      ["<b>Bold</b> & new."],
      "https://github.com/inkless/bazhen/releases/tag/v0.3.0",
      "noopener noreferrer",
      "On Bazhen's computer, runbrew upgrade bazhenCopyThen restart Bazhen: bazhen stop, then bazhen start. Agents keep running.",
    ]);
  });

  it("says nothing of how to update where no command does it", async () => {
    await open(update({ command: null, news: [] }));
    await press("What's new");
    expect([panel()?.querySelector("ul"), panel()?.querySelector(".new-version-how")]).toEqual([
      null,
      null,
    ]);
  });
});
