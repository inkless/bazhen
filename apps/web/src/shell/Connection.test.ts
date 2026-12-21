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

  it("says this browser isn't paired once the daemon refuses it", () => {
    const { fake, banner } = open();
    act(() => fake.unpair());
    expect(banner()).toBe(
      "This browser isn't paired with Bazhen. Run bazhen devices pair in a terminal to pair it.",
    );
  });
});

describe("the another-build toast", () => {
  it("says once that Bazhen was updated, however often the page draws, and reloads from it", () => {
    let reloads = 0;
    const { fake, draw } = open(() => reloads++);
    act(() => fake.anotherBuild());
    draw();
    draw();
    const seen = toasts();
    act(() =>
      [...document.querySelectorAll<HTMLButtonElement>(".toast button")]
        .find((button) => button.textContent === "Reload")
        ?.click(),
    );
    expect({ seen, reloads }).toEqual({
      seen: ["Bazhen was updated. Reload to use the new version."],
      reloads: 1,
    });
  });
});
