// @vitest-environment happy-dom
import type { NeedRow } from "@bazhen/protocol/web";
import { act, createElement, type ReactNode } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { ConnectionBanner, useAnotherBuildToast, useReload, useRenewal } from "./Connection.tsx";
import { QUIET_FOR_MS } from "../terminal/quiet-return.ts";
import { ToastsProvider } from "./toasts.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.useRealTimers();
});

/** A question of an agent's that needs the person. */
const QUESTION: NeedRow = {
  actions: ["reply", "dismiss"],
  agentId: null,
  agentLabel: null,
  agentPlace: null,
  agentShortLabel: null,
  answersInTerminal: false,
  refusesAt: null,
  unanswered: false,
  closeText: null,
  closedAt: null,
  detail: null,
  id: "a",
  kind: "escalation",
  label: "Question",
  openedAt: "2026-12-20T10:00:00Z",
  openedEvent: 1,
  project: null,
  reopenable: false,
  source: "attention",
  summary: "Which branch?",
  summaryCut: false,
  tone: "attention",
};

/** Asks for the another-build toast, with `reload` as its action. */
function AnotherBuild({ reload }: { reload: () => void }): ReactNode {
  useAnotherBuildToast(reload);
  return null;
}

/** The banner as the shell draws it, reloading with `load`, and held back while `isHeld`. */
function Banner({ load, isHeld }: { load: () => void; isHeld: boolean }): ReactNode {
  return createElement(ConnectionBanner, { renewal: useRenewal(useReload(load), isHeld) });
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
  const draw = (isHeld = false) =>
    act(() =>
      root.render(
        createElement(
          fake.Provide,
          null,
          createElement(
            ToastsProvider,
            null,
            createElement(Banner, { load: () => reload(), isHeld }),
            // A new function each draw, as a caller may hand it.
            createElement(AnotherBuild, { reload: () => reload() }),
          ),
        ),
      ),
    );
  draw();
  const banner = () => page.querySelector('[role="status"]')?.textContent ?? "";
  const press = (name: string) =>
    act(() =>
      [...page.querySelectorAll<HTMLButtonElement>('[role="status"] button')]
        .find((button) => (button.getAttribute("aria-label") ?? button.textContent) === name)
        ?.click(),
    );
  return { fake, draw, banner, press };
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

  it("says nothing of a socket replaced as the page is shown again", () => {
    const { fake, banner } = open();
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    act(() => fake.down());
    const seen = banner();
    act(() => fake.up());
    expect([seen, banner()]).toEqual(["", ""]);
  });

  it("never says so once the page is back, however long the daemon takes to say what it serves", () => {
    vi.useFakeTimers();
    const { fake, banner } = open();
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    act(() => fake.down());
    act(() => fake.open());
    act(() => void vi.advanceTimersByTime(QUIET_FOR_MS));
    const seen = [banner()];
    act(() => fake.checked());
    seen.push(banner());
    expect(seen).toEqual(["", ""]);
  });

  it("says only that it can't reach Bazhen when the page has never heard it", () => {
    const { fake, banner } = open(undefined, true);
    act(() => fake.down());
    expect(banner()).toBe("Can't reach Bazhen.");
  });
});

/** The buttons the banner has, by name. */
const buttons = () =>
  [...document.querySelectorAll('[role="status"] button')].map(
    (button) => button.getAttribute("aria-label") ?? button.textContent,
  );

describe("the line that Bazhen was updated", () => {
  const UPDATED = "Bazhen was updated. Reload to use the new version.Reload";
  /** What it says where the daemon speaks another protocol, and so refuses the page's terminals. */
  const STOPPED = "Bazhen was updated. Terminals here have stopped until you reload.Reload";

  it("shows while the daemon serves a newer page, and reloads only as Reload is pressed", () => {
    let reloads = 0;
    const { fake, banner, press } = open(() => reloads++);
    act(() => fake.newPage("next"));
    const seen = [banner(), reloads];
    press("Reload");
    seen.push(reloads);
    act(() => fake.newPage(null));
    seen.push(banner());
    expect(seen).toEqual([UPDATED, 0, 1, ""]);
  });

  it("stays closed once the person closes it, until the daemon serves yet another page", () => {
    const { fake, banner, press } = open();
    act(() => fake.newPage("next"));
    press("Close");
    const seen = [banner()];
    for (const build of ["next", null, "next", "later"]) {
      act(() => fake.newPage(build));
      seen.push(banner());
    }
    expect(seen).toEqual(["", "", "", "", UPDATED]);
  });

  it("takes the place of the word that Bazhen can't be reached, with nothing between them", () => {
    const { fake, banner } = open();
    const cut = "Can't reach Bazhen. Showing what it last said.";
    act(() => fake.down());
    act(() => fake.open());
    const seen = [banner()];
    act(() => {
      fake.newPage("next");
      fake.checked();
    });
    seen.push(banner());
    act(() => fake.down());
    seen.push(banner());
    expect(seen).toEqual([cut, UPDATED, cut]);
  });

  it("waits while it is held back", () => {
    const { fake, draw, banner } = open();
    draw(true);
    act(() => fake.newPage("next"));
    const seen = [banner()];
    draw(false);
    seen.push(banner());
    expect(seen).toEqual(["", UPDATED]);
  });

  it("shows alone where the daemon speaks another protocol too", () => {
    const { fake, banner } = open();
    act(() => {
      fake.newPage("next");
      fake.anotherBuild(true);
    });
    expect([banner(), toasts()]).toEqual([STOPPED, []]);
  });

  it("can't be closed while the page's terminals have stopped, only once they work", () => {
    const { fake } = open();
    act(() => {
      fake.newPage("next");
      fake.anotherBuild(true);
    });
    const seen = [buttons()];
    act(() => fake.anotherBuild(false));
    seen.push(buttons());
    expect(seen).toEqual([["Reload"], ["Reload", "Close"]]);
  });

  it("doesn't reload where words in Needs you would be lost, but says so and leaves the choice", () => {
    let reloads = 0;
    const { fake, press } = open(() => reloads++);
    fake.tabIsFull.now = true;
    act(() => {
      fake.stores.drafts.write(QUESTION, "main");
      fake.newPage("next");
    });
    press("Reload");
    const seen: unknown[] = [reloads, toasts()];
    act(() =>
      [...document.querySelectorAll<HTMLButtonElement>(".toast button")]
        .find((button) => button.textContent === "Reload anyway")
        ?.click(),
    );
    seen.push(reloads);
    expect(seen).toEqual([
      0,
      [
        "A reload would lose what you wrote in Needs you. This browser can't keep it. Send it " +
          "first, or reload without it.",
      ],
      1,
    ]);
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
