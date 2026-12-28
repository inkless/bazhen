// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HostContext } from "../../host/hooks.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import type { Host } from "../../host/host.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { DESKTOP_PAIRS_MS } from "../../subjects/pairing.ts";
import { PairBrowser } from "./PairBrowser.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.useRealTimers();
});

const PAIRED = { deviceId: wireId("dev", 1), name: "Phone" };

/** The form over a fake client that answers each pairing with `answer`. */
function open(answer: () => unknown = () => PAIRED, where?: Host["platform"]["host"]) {
  const fake = fakeSubjects(answer);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const { host } = fakeHost("granted", where);
  const page = createElement(fake.Provide, null, createElement(PairBrowser));
  act(() => root.render(createElement(HostContext, { value: host }, page)));
  const asked = () => fake.sent.flatMap((sent) => (sent.type === "pair" ? [sent.body] : []));
  return { fake, asked };
}

const fields = () => [...document.querySelectorAll("input")];

/** Whether the code field is marked wrong. */
const marked = () => fields()[0]?.getAttribute("aria-invalid");

/** Types `values` in the form's fields, in order, and submits it, letting the answer land. */
async function submit(...values: string[]) {
  act(() => {
    for (const [index, value] of values.entries()) {
      const input = fields()[index];
      if (input === undefined) throw new Error(`no field ${index}`);
      // Through the prototype, past React's own tracking of the value, as typing sets it.
      Reflect.set(HTMLInputElement.prototype, "value", value, input);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    }
  });
  await act(async () => {
    document
      .querySelector("form")
      ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

const WORDS = "the daemon's own words";

/** An answer that fails with the daemon's `code`, as the client's problems carry it. */
const refuse =
  (code: string | null, words = WORDS) =>
  () => {
    throw Object.assign(new Error(words), { problem: { code } });
  };

const STILL_REFUSED =
  "Bazhen took that code but still refuses this browser. Reload this page before you use another code.";

const problem = () => document.querySelector("[role=alert]")?.textContent;

describe("the pairing form", () => {
  it("is there at once in a browser, and in the desktop app once it didn't pair by itself", () => {
    vi.useFakeTimers();
    const browser = open().fake;
    const inBrowser = fields().length;
    const desktop = open(undefined, "desktop").fake;
    const before = fields().length - inBrowser;
    act(() => {
      vi.advanceTimersByTime(DESKTOP_PAIRS_MS);
    });
    expect([inBrowser, before, fields().length - inBrowser]).toEqual([2, 0, 2]);
    expect([browser.tried.count, desktop.tried.count]).toEqual([0, 1]);
  });

  it("comes under the mark that the desktop app's window shows from the start", () => {
    vi.useFakeTimers();
    open(undefined, "desktop");
    const mark = document.querySelector(".bz-shell-mark");
    const before = [mark !== null, fields().length];
    act(() => {
      vi.advanceTimersByTime(DESKTOP_PAIRS_MS);
    });
    const next = mark?.nextElementSibling?.tagName;
    expect([before, mark?.isConnected, next]).toEqual([[true, 0], true, "FORM"]);
  });

  it("sends the code and the device's name, leaving a blank name to the daemon", async () => {
    const { asked } = open();
    await submit("abcd-efgh", " Phone ");
    await submit("abcd-efgh", " ");
    expect(asked()).toEqual([{ code: "abcd-efgh", name: "Phone" }, { code: "abcd-efgh" }]);
  });

  it("says that pairing isn't taken from this address, and keeps what was typed", async () => {
    open(refuse("origin_not_allowed"));
    await submit("WRONG", "Phone");
    expect([problem(), fields().map((input) => input.value)]).toEqual([
      "Bazhen doesn't accept pairing from this address.",
      ["WRONG", "Phone"],
    ]);
  });

  it("says why a code wasn't taken in the daemon's words, its commands set as code", async () => {
    open(refuse("pairing_failed", "That code ran out. Run `bazhen devices pair`."));
    await submit("WRONG", "Phone");
    const commands = [...document.querySelectorAll("[role=alert] code")].map((c) => c.textContent);
    expect([problem(), commands, fields().map((input) => input.value)]).toEqual([
      "That code ran out. Run bazhen devices pair.",
      ["bazhen devices pair"],
      ["WRONG", "Phone"],
    ]);
  });

  it("asks for a code of the computer this page comes from, not of another", () => {
    open();
    expect(document.querySelector("form > p")?.textContent).toBe(
      "Run bazhen devices pair in a terminal on the computer this page comes from, then enter the code it prints. A code from another computer doesn't work here.",
    );
  });

  it("says any other failure in its own words", async () => {
    open(refuse(null));
    await submit("ABCD-EFGH");
    expect(problem()).toBe(WORDS);
  });

  it("marks the code wrong while it says why, and not before", async () => {
    open(refuse("pairing_failed"));
    const before = marked();
    await submit("WRONG");
    expect([before, marked()]).toEqual(["false", "true"]);
  });

  it("says a code was taken yet the browser is still refused, though drawn anew since", async () => {
    const { fake } = open();
    act(() => fake.unpair());
    act(() => fake.pair());
    act(() => fake.unpair());
    expect(problem()).toBe(STILL_REFUSED);
  });

  it.each([
    ["new", null],
    ["removed", "This browser is no longer paired: it was removed, or wasn't used for 30 days."],
    [
      "here",
      "This browser was paired on Bazhen's own computer, which counts only there. Pair it again from here.",
    ],
  ] as const)("says why a browser once paired is asked again: %s", (why, said) => {
    const { fake } = open();
    act(() => fake.unpair(why));
    const words = [...document.querySelectorAll("form p")].map((line) => line.textContent);
    expect(words.slice(0, -1)).toEqual([said].filter((line) => line !== null));
  });

  it("sends a code once while its answer is awaited", async () => {
    const { asked } = open(() => new Promise(() => undefined));
    await submit("ABCD-EFGH");
    await submit("ABCD-EFGH");
    expect(asked()).toHaveLength(1);
  });
});
