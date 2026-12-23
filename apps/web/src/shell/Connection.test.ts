// @vitest-environment happy-dom
import { act, createElement, type ReactNode } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { ConnectionBanner, useAnotherBuildToast } from "./Connection.tsx";
import { ToastsProvider } from "./toasts.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** Asks for the another-build toast, with `reload` as its action. */
function AnotherBuild({ reload }: { reload: () => void }): ReactNode {
  useAnotherBuildToast(reload);
  return null;
}

/**
 * The banner and the another-build toast over a fake client, drawn into the page; `neverUp`, a
 * client whose socket hasn't opened yet.
 */
function open(reload: () => void = () => undefined, neverUp = false) {
  const fake = fakeSubjects(undefined, undefined, !neverUp);
  const page = document.body.appendChild(document.createElement("div"));
  const root = createRoot(page);
  roots.push(root);
  const draw = () =>
    act(() =>
      root.render(
        createElement(
          fake.Provide,
          null,
          createElement(
            ToastsProvider,
            null,
            createElement(ConnectionBanner),
            // A new function each draw, as a caller may hand it.
            createElement(AnotherBuild, { reload: () => reload() }),
          ),
        ),
      ),
    );
  draw();
  const banner = () => page.querySelector('[role="status"]')?.textContent ?? "";
  return { fake, draw, banner };
}

/** The toasts the page shows, by their message and detail. */
const toasts = () => [...document.querySelectorAll(".toast-message")].map((m) => m.textContent);

describe("the connection banner", () => {
  it("says nothing while the page hears the daemon", () => {
    const { banner } = open();
    expect(banner()).toBe("");
  });

  it("says the daemon can't be reached while the socket is down, until it opens again", () => {
    const { fake, banner } = open();
    act(() => fake.down());
    const seen = [banner()];
    act(() => fake.up());
    seen.push(banner());
    expect(seen).toEqual(["Can't reach Bazhen. Showing what it last said.", ""]);
  });

  it("says only that it can't reach Bazhen when the page has never heard it", () => {
    const { fake, banner } = open(undefined, true);
    act(() => fake.down());
    expect(banner()).toBe("Can't reach Bazhen.");
  });
});

describe("the another-build toast", () => {
  const SAID =
    "This page and Bazhen are different builds. Reload. If this comes back, run bazhen stop, then " +
    "bazhen start, on Bazhen's computer. Agents keep running.";

  it("says once to reload, then restart, however often the page draws, and reloads from it", () => {
    let reloads = 0;
    const { fake, draw } = open(() => reloads++);
    act(() => fake.anotherBuild(true));
    draw();
    draw();
    const seen = toasts();
    act(() =>
      [...document.querySelectorAll<HTMLButtonElement>(".toast button")]
        .find((button) => button.textContent === "Reload")
        ?.click(),
    );
    expect({ seen, reloads }).toEqual({
      seen: [SAID],
      reloads: 1,
    });
  });

  it("stays, the same toast, while the daemon restarts, then closes once the builds match", () => {
    const { fake } = open();
    act(() => fake.anotherBuild(true));
    const shown = document.querySelector(".toast-message");
    expect(toasts()).toEqual([SAID]);
    const seen: boolean[] = [];
    for (const step of [fake.down, fake.up, () => fake.anotherBuild(true)]) {
      act(step);
      seen.push(document.querySelector(".toast-message") === shown);
    }
    act(() => fake.anotherBuild(false));
    expect([seen, toasts()]).toEqual([[true, true, true], []]);
  });

  it("stays closed once the person closes it, until the builds match and differ again", () => {
    const { fake, draw } = open();
    act(() => fake.anotherBuild(true));
    act(() =>
      document.querySelector<HTMLButtonElement>('.toast button[aria-label="Close"]')?.click(),
    );
    const seen = [toasts()];
    act(() => fake.anotherBuild(true));
    draw();
    seen.push(toasts());
    act(() => fake.anotherBuild(false));
    act(() => fake.anotherBuild(true));
    seen.push(toasts());
    expect(seen).toEqual([[], [], [SAID]]);
  });
});
