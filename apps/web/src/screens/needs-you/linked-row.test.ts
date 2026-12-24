// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import { mounted, needRow, needsBody } from "./needs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
  window.history.replaceState(null, "", "/");
});

/** The screen over a fake client; `sub` is the nth subscription it opened of its needs. */
function screen() {
  const page = mount();
  page.render(createElement(NeedsYouScreen, { now: Date.parse("2026-12-20T10:05:00Z") }));
  const opens = () =>
    page.fake.sent.flatMap((s) => (s.type === "open" && s.view === "needs_you" ? [s.sub] : []));
  const sub = (n: number) => opens()[n - 1] ?? -1;
  const text = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent?.trim());
  const found = (selector: string) => {
    const element = page.element.querySelector<HTMLElement>(selector);
    if (element === null) throw new Error(`no ${selector}`);
    return element;
  };
  const row = (id: string) => found(`[data-need="${id}"]`);
  return { ...page, sub, text, row, field: () => found("textarea") };
}

/** An agent's question to the person, which has a box to answer in. */
const question = (id: string) =>
  needRow(id, { kind: "escalation", label: "Question", actions: ["reply", "dismiss"] });

/** The open row focus is on, if it is on one. */
const focused = () => document.activeElement?.getAttribute("data-need");

/** Follows a link to row `id` on the page already open: what has focus after. */
function follow(id: string) {
  act(() => {
    window.history.replaceState(null, "", `/needs-you#${id}`);
    window.dispatchEvent(new HashChangeEvent("hashchange"));
  });
  return document.activeElement;
}

describe("useLinkedRow", () => {
  it("gives focus to the row the address names in the middle of the view as the list loads, and once", () => {
    window.history.replaceState(null, "", "/needs-you#attn_b");
    const scrolled = vi.spyOn(Element.prototype, "scrollIntoView");
    const { fake, sub, element, text } = screen();
    act(() =>
      fake.view(sub(1), needsBody([needRow("attn_a"), needRow("attn_b"), needRow("attn_c")])),
    );
    const first = focused();
    element.querySelector<HTMLElement>('[data-need="attn_c"]')?.focus();
    act(() =>
      fake.view(sub(1), needsBody([needRow("attn_a"), needRow("attn_b"), needRow("attn_c")])),
    );
    const later = focused();
    act(() => fake.view(sub(1), needsBody([needRow("attn_a"), needRow("attn_c")])));
    expect([first, later, focused(), text(".need-note[role=status]")]).toEqual([
      "attn_b",
      "attn_c",
      "attn_c",
      [],
    ]);
    expect(scrolled.mock.calls).toEqual([[{ block: "center" }]]);
  });

  it("gives focus to the row another link names, but not while the person types", () => {
    const { fake, sub, row, field } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("attn_a"), needRow("attn_b"), question("q")])));
    const linked = [follow("attn_b"), follow("attn_a")];
    act(() => field().focus());
    expect([...linked, follow("attn_b")]).toEqual([row("attn_b"), row("attn_a"), field()]);
  });

  it("says so where the row the address names has closed or isn't shown, and gives it no focus later", () => {
    window.history.replaceState(null, "", "/needs-you#attn_gone");
    const { fake, sub, text } = screen();
    const said = () => text(".need-note[role=status]");
    const says = [said()];
    act(() => fake.view(sub(1), needsBody([needRow("attn_a")])));
    says.push(said());
    act(() => fake.view(sub(1), needsBody([needRow("attn_a")], [], 0, 9)));
    says.push(said());
    act(() => fake.view(sub(1), needsBody([needRow("attn_a"), needRow("attn_gone")])));
    expect([...says, said(), focused(), window.location.hash]).toEqual([
      [],
      ["The request from your alert is already closed."],
      ["The request from your alert isn't among those shown here."],
      [],
      null,
      "",
    ]);
  });

  it("follows only a request's name, and leaves any other in the address", () => {
    window.history.replaceState(null, "", "/gallery.html#needs-you");
    const { fake, sub, text, row } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("attn_a")])));
    const other = [window.location.hash, text(".need-note[role=status]"), focused()];
    expect([...other, follow("attn_a"), window.location.hash]).toEqual([
      "#needs-you",
      [],
      null,
      row("attn_a"),
      "",
    ]);
  });
});
