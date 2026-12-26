// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { AppKeysProvider } from "../../shell/keys/AppKeys.tsx";
import { NOTHING_SERVED } from "../../shell/keys/bindings.ts";
import { useRoute } from "../../shell/router.tsx";
import { UNSERVED } from "../agent/dock.fixture.ts";
import { RailShells } from "./RailShells.tsx";
import { ShellPage } from "./ShellPage.tsx";
import { NOW, ago, shellBody, shellRead, shellsBody, wireId, wireShell } from "./shells.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const ID = wireId("term", 1);

const done = () => ({ eventIds: [], terminalId: wireId("term", 9) });

/** The page of the shell the address names, as the app draws it. */
function Routed() {
  const route = useRoute();
  return route?.name === "shell" ? createElement(ShellPage, { id: route.id, now: NOW }) : null;
}

/** The page of the shell `ID`, over a client that answers as `answer` says. */
function page(answer: (path: string) => unknown = done) {
  window.history.replaceState(null, "", `/shells/${ID}`);
  const drawn = mount(answer);
  const served = { ...NOTHING_SERVED, app: [{ id: "shell.close", chords: ["mod+w"] }] };
  drawn.render(createElement(AppKeysProvider, { served }, createElement(Routed)));
  /** Each action posted, with its key. */
  const posts = () =>
    drawn.fake.sent.flatMap((s) => (s.type === "act" ? [`${s.path} ${s.key}`] : []));
  return { ...drawn, posts };
}

const text = () => document.body.textContent;
const press = (name: string) =>
  act(async () =>
    [...document.querySelectorAll("button")].find((b) => b.textContent === name)?.click(),
  );

/** Presses the key that closes a shell, and gives what is asked then. */
const keyW = async () => {
  const init = { code: "KeyW", key: "W", ctrlKey: true, shiftKey: true };
  await act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", init)));
  return document.querySelector("[role=alertdialog]")?.getAttribute("aria-label");
};

describe("ShellPage", () => {
  it("draws the shell its address names, and restarts it in the shell it goes to", async () => {
    const { fake } = page();
    act(() => fake.view(1, shellBody(1, { state: "lost", label: "sync log" })));
    const drawn = text();
    await press("Restart");
    expect(drawn).toContain("sync log");
    expect([fake.sent.slice(0, 2), window.location.pathname]).toEqual([
      [
        expect.objectContaining({ type: "open", view: "shell", args: { id: ID } }),
        expect.objectContaining({ path: `/v1/shells/${ID}/restart`, body: { generation: 3 } }),
      ],
      `/shells/${wireId("term", 9)}`,
    ]);
  });

  it("asks on its key before it ends a program, and closes the shell once told to", async () => {
    const { fake, posts } = page();
    const foreground = { command: "vim", since: ago(60) };
    act(() => fake.view(1, shellBody(1, { ...UNSERVED, label: "notes", foreground })));
    const host = document.createElement("div");
    host.className = "terminal-host";
    const input = host.appendChild(document.createElement("textarea"));
    input.className = "xterm-helper-textarea";
    document.querySelector(".shell-well")?.append(host);
    const elsewhere = await keyW();
    input.focus();
    const asked = await keyW();
    const before = posts().length;
    await press("Close it");
    expect([elsewhere, asked, before, posts().length]).toEqual([
      undefined,
      "vim is still running in notes. Closing the shell stops it.",
      0,
      1,
    ]);
  });

  it("shows a shell it closed as closing while it may still answer", async () => {
    const { fake } = page();
    const opening = { started: false, creatingSince: ago(60), openedAt: ago(60) };
    act(() => fake.view(1, shellBody(1, { state: "creating", ...opening })));
    await press("Force close");
    act(() => fake.view(1, shellBody(1, { state: "closing", ...opening })));
    expect(text()).toContain("Closing…");
  });

  it("says a shell that has gone is closed", () => {
    const { fake } = page();
    act(() => fake.gone(1, "not_found"));
    expect(text()).toContain("This shell is closed.");
  });

  it("says why a shell can't be shown, and not that it is closed", () => {
    const { fake } = page();
    act(() => fake.gone(1, "unavailable"));
    expect(text()).toContain("the daemon can't build this view now");
  });

  it("still draws the shell under why it can't be read now", () => {
    const { fake } = page();
    act(() => fake.view(1, shellBody(1, { state: "lost", label: "sync log" })));
    act(() => fake.gone(1, "too_large"));
    const under = [...document.querySelectorAll(".error-state + .shell-well")];
    expect(under.map((e) => e.textContent)).toEqual([expect.stringContaining("sync log")]);
  });

  it("says no shell has an address none could have, and not that one is closed", () => {
    const { fake } = page();
    act(() => fake.gone(1, "bad_args"));
    expect(text()).toContain("No shell has this address.");
  });

  it("keeps the word of a refused dismiss as it goes to the shell Try again opened", async () => {
    const replies = [shellRead(), done(), Promise.reject(new Error("away")), done()];
    const { fake, posts } = page(() => replies.shift());
    act(() => fake.view(1, shellBody(1, { state: "failed", started: false })));
    await press("Try again");
    const said = text();
    await press("Try again");
    const closes = posts().slice(1);
    expect(said).toContain("Dismiss didn't go through for larkspur.");
    expect([window.location.pathname, closes.length, new Set(closes).size]).toEqual([
      `/shells/${wireId("term", 9)}`,
      2,
      1,
    ]);
  });

  it("reads as closing in the rail too, from the same close", async () => {
    const { fake, render } = mount(done);
    const opening = { started: false, openedAt: ago(60) };
    render([
      createElement(RailShells, { key: "rail", now: NOW }),
      createElement(ShellPage, { key: "page", id: ID, now: NOW }),
    ]);
    const list = (state: "creating" | "closing") =>
      shellsBody([wireShell(1, { ...opening, state, creatingSince: ago(60) })]);
    act(() => fake.view(1, list("creating")));
    act(() =>
      fake.view(2, shellBody(1, { ...opening, state: "creating", creatingSince: ago(60) })),
    );
    await act(async () =>
      document.querySelector<HTMLButtonElement>(".shell-notice-offers button")?.click(),
    );
    act(() => fake.view(1, list("closing")));
    expect(document.querySelector(".shell-line-open")?.getAttribute("aria-label")).toBe(
      "larkspur, closing",
    );
  });
});
