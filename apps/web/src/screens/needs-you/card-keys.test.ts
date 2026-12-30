// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import { mounted, needRow, needsBody } from "./needs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

type Rows = Parameters<typeof needsBody>[0];

/** Presses `keys` one after the other, each where focus is then. */
const press = (...keys: string[]) =>
  act(async () => {
    for (const key of keys) {
      const init = { key, bubbles: true, cancelable: true };
      document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", init));
    }
  });

/** The screen with `rows` open and focus on the first. */
function screen(rows: Rows) {
  const { fake, element, render } = mount();
  render(createElement(NeedsYouScreen, { now: 0 }));
  const show = (open: Rows) => act(() => fake.view(fake.subOf("needs_you"), needsBody(open)));
  const focus = (id: string) =>
    act(() => element.querySelector<HTMLElement>(`[data-need="${id}"]`)?.focus());
  show(rows);
  focus(rows[0]?.id ?? "");
  const posted = () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
  const boxes = () => [...element.querySelectorAll("textarea")];
  return { show, posted, boxes, element };
}

const option = (label: string) => ({ label, why: null, recommended: false });
const asks = (question: string | null, many = false) => ({
  question,
  options: ["Yes", "No"].map(option),
  many,
});
const question = (id: string, ...asked: ReturnType<typeof asks>[]) =>
  needRow(id, { kind: "question", label: "Question", actions: ["reply"], asks: asked });

describe("a card's keys", () => {
  it("answer one card by A, then J, K and A at once as it closes", async () => {
    const rows = ["a", "b", "c"].map((id) => needRow(id, { actions: ["allow"] }));
    const { show, posted } = screen(rows);
    await press("a");
    show(rows.slice(1));
    await press("j", "k", "a");
    expect(posted()).toEqual([["/v1/attention/a/answer", { decision: "allow" }]]);
  });

  it("go to the words by R after a number, with what it picked kept", async () => {
    const { boxes, element } = screen([question("a", asks(null))]);
    await press("2", "r");
    const picked = [...element.querySelectorAll("input")].map(({ checked }) => checked);
    expect([document.activeElement === boxes()[0], picked]).toEqual([true, [false, true]]);
  });

  it("go by R to the words of the question focus is in, though it has an answer", async () => {
    const { boxes } = screen([question("a", asks("Which?", true), asks("When?"))]);
    await press("1", "r");
    expect(boxes().findIndex((box) => box === document.activeElement)).toBe(0);
  });
});
