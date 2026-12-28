// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { PageTheme } from "./PageTheme.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** A light page, shown or not, under a daemon that has the theme `theme` and terminals dark. */
async function open(theme: "system" | "dark", shown = true) {
  const { host, page, show } = fakeHost();
  page.shown = shown;
  const fake = fakeSubjects(() => ({ kept: [] }));
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const drawn = createElement(HostContext, { value: host }, createElement(PageTheme));
  act(() => root.render(createElement(fake.Provide, null, drawn)));
  const tell = (chosen: "system" | "dark", look: "light" | "dark") =>
    act(async () =>
      fake.view(fake.subOf("theme"), {
        fields: { theme: chosen, look, colours: "bazhen" },
        lists: {},
      }),
    );
  await tell(theme, "dark");
  const looks = () => fake.sent.filter((s) => s.type === "act").map((s) => s.body);
  return { root, stores: fake.stores, tell, looks, show, fake };
}

const LIGHT = { look: "light" };

describe("PageTheme", () => {
  it("has the page follow the daemon's theme", async () => {
    const { stores, tell } = await open("dark");
    const before = stores.theme.theme();
    await tell("system", "dark");
    expect([before, stores.theme.theme()]).toEqual(["dark", "system"]);
  });

  it("says the page's ground as it opens and each time the theme changes, until it is gone", async () => {
    const said = document.head.appendChild(document.createElement("meta"));
    said.name = "theme-color";
    const { style } = document.body;
    style.backgroundColor = "rgb(1, 2, 3)";
    const { root, tell } = await open("dark");
    const grounds = [said.content];
    style.backgroundColor = "rgb(4, 5, 6)";
    await tell("system", "light");
    grounds.push(said.content);
    act(() => root.unmount());
    said.remove();
    style.backgroundColor = "";
    expect(grounds).toEqual(["rgb(1, 2, 3)", "rgb(4, 5, 6)"]);
  });

  it("has terminals look as the page does once it opens in sight", async () => {
    const { looks } = await open("system");
    expect(looks()).toEqual([LIGHT]);
  });

  it("leaves terminals to another page in use, until this one is used again", async () => {
    const { looks, tell } = await open("system");
    await tell("system", "light");
    await tell("system", "dark");
    const untouched = looks().length;
    const uses = [
      () => window.dispatchEvent(new Event("pointerdown")),
      () => window.dispatchEvent(new Event("keydown")),
      () => window.dispatchEvent(new Event("focus")),
    ];
    for (const use of uses) await act(async () => use());
    expect([untouched, looks().length]).toEqual([1, 4]);
  });

  it.each(["unavailable", "too_large"] as const)(
    "leaves them to it too when its own view comes back, gone for %s",
    async (reason) => {
      const { looks, tell, fake } = await open("system");
      act(() => fake.gone(fake.subOf("theme"), reason));
      act(() => {
        fake.down();
        fake.up();
      });
      await tell("system", "dark");
      expect(looks()).toEqual([LIGHT]);
    },
  );

  it("changes no terminal while out of sight, and does once it is shown", async () => {
    const { looks, show } = await open("system", false);
    await act(async () => void window.dispatchEvent(new Event("focus")));
    const hidden = looks();
    await act(async () => show());
    expect([hidden, looks()]).toEqual([[], [LIGHT]]);
  });

  it("asks for nothing once it is gone", async () => {
    const { looks, root } = await open("system");
    act(() => root.unmount());
    for (const type of ["pointerdown", "keydown", "focus"]) window.dispatchEvent(new Event(type));
    expect(looks()).toEqual([LIGHT]);
  });
});
