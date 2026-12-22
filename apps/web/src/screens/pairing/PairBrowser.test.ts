// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { PairBrowser } from "./PairBrowser.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const PAIRED = { deviceId: wireId("dev", 1), name: "Phone" };

/** The form over a fake client that answers each pairing with `answer`. */
function open(answer: () => unknown = () => PAIRED) {
  const fake = fakeSubjects(answer);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(PairBrowser))));
  return () => fake.sent.flatMap((sent) => (sent.type === "pair" ? [sent.body] : []));
}

const fields = () => [...document.querySelectorAll("input")];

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
const refuse = (code: string | null) => () => {
  throw Object.assign(new Error(WORDS), { problem: { code } });
};

const problem = () => document.querySelector("[role=alert]")?.textContent;

describe("the pairing form", () => {
  it("sends the code and the device's name, leaving a blank name to the daemon", async () => {
    const asked = open();
    await submit("abcd-efgh", " Phone ");
    await submit("abcd-efgh", " ");
    expect(asked()).toEqual([{ code: "abcd-efgh", name: "Phone" }, { code: "abcd-efgh" }]);
  });

  it.each([
    [
      "pairing_failed",
      "That code is wrong, used or expired. Run bazhen devices pair again for a new one.",
    ],
    ["rate_limited", "Too many tries. Wait a minute, then try again."],
    ["origin_not_allowed", "Bazhen doesn't accept pairing from this address."],
  ] as const)(
    "says what to do about a %s refusal, and keeps what was typed",
    async (code, said) => {
      open(refuse(code));
      await submit("WRONG", "Phone");
      expect([problem(), fields().map((input) => input.value)]).toEqual([said, ["WRONG", "Phone"]]);
    },
  );

  it("says any other failure in its own words", async () => {
    open(refuse(null));
    await submit("ABCD-EFGH");
    expect(problem()).toBe(WORDS);
  });

  it("sends a code once while its answer is awaited", async () => {
    const asked = open(() => new Promise(() => undefined));
    await submit("ABCD-EFGH");
    await submit("ABCD-EFGH");
    expect(asked()).toHaveLength(1);
  });
});
