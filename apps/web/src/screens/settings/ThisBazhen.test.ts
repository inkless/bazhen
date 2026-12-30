// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import type { ThisBazhen as This } from "../../subjects/updates.ts";
import { thisBazhen, updatesBody } from "../../subjects/updates.fixture.ts";
import { ThisBazhen } from "./ThisBazhen.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The lines of the part over a daemon that says `here` of itself and never looks for a newer one. */
async function lines(here: This | null) {
  const fake = fakeSubjects(undefined, () => ({ body: updatesBody(null, "never", here) }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(ThisBazhen))));
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
  const said = Array.from(document.querySelectorAll("section > p"), (p) => p.textContent);
  for (const drawn of roots.splice(0)) act(() => drawn.unmount());
  return said;
}

describe("the part of Settings on this Bazhen", () => {
  it.each([
    ["bazhen", "installed by Bazhen itself"],
    ["homebrew", "installed by Homebrew"],
    ["npm", "installed by npm"],
    ["cargo", "installed by Cargo"],
    ["archive", "unpacked from a download"],
  ] as const)("says that %s put it there, and where", async (by, said) => {
    expect(await lines(thisBazhen({ by }))).toEqual([
      `Version 0.1.0, ${said}`,
      "/home/ada/.local/share/bazhen-versions/0.1.0",
    ]);
  });

  it("says that it runs in a checkout, where it never looks for a newer one", async () => {
    const here = { version: "0.1.0-dev+52b92b426", folder: "/src/built/release", checkout: true };
    expect(await lines(here)).toEqual([
      "Version 0.1.0-dev+52b92b426, built from a checkout",
      "/src/built/release",
    ]);
  });

  it("says that nobody knows who installed it", async () => {
    const here = { version: "0.1.0", folder: "/opt/bazhen", checkout: false };
    expect(await lines(here)).toEqual([
      "Version 0.1.0. Who installed it isn't known.",
      "/opt/bazhen",
    ]);
  });

  it("isn't there where the daemon can't tell where it runs", async () => {
    expect(await lines(null)).toEqual([]);
  });
});
