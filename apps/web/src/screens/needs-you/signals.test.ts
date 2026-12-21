// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted, needRow, needsBody } from "./needs.fixture.ts";
import { NEEDS_YOU_ROUTE, NeedsYouSignals } from "./signals.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** The signals over a fake client and host, the page hidden unless `shown`. */
function signals(shown = false) {
  const page = mount();
  page.host.page.shown = shown;
  page.render(createElement(NeedsYouSignals));
  const sub = page.fake.opened(1).sub;
  return {
    ...page,
    show: (...bodies: Parameters<typeof needsBody>[]) => {
      for (const body of bodies) act(() => page.fake.view(sub, needsBody(...body)));
    },
  };
}

const rows = (...ids: string[]) => ids.map((id) => needRow(id));

describe("NeedsYouSignals", () => {
  it("counts every open row, a notice's too, on the badge", () => {
    const { show, host } = signals();
    show([[needRow("a"), needRow("n", { source: "notice", agentLabel: null })]], [[needRow("a")]]);
    expect(host.badges).toEqual([2, 1]);
  });

  it("notifies of an item opened after the first body, by its agent and kind only", () => {
    const { show, host } = signals();
    show([[needRow("a")]], [[needRow("a"), needRow("b", { label: "Question" })]]);
    expect(host.notified).toEqual([
      { title: "api", body: "Question: needs you", route: NEEDS_YOU_ROUTE },
    ]);
  });

  it("doesn't notify of what was open when the page loaded", () => {
    const { show, host } = signals();
    show([[needRow("a"), needRow("b")]]);
    expect(host.notified).toEqual([]);
  });

  it("doesn't notify while the page is shown", () => {
    const { show, host } = signals(true);
    show([[]], [[needRow("a")]]);
    expect(host.notified).toEqual([]);
  });

  it("doesn't notify of a notice", () => {
    const { show, host } = signals();
    show([[]], [[needRow("n", { source: "notice", agentLabel: null })]]);
    expect(host.notified).toEqual([]);
  });

  it("clears the badge when it goes", () => {
    const { show, host } = signals();
    show([[needRow("a")]]);
    unmount();
    expect(host.badges).toEqual([1, 0]);
  });

  it("notifies of more than three new items at once as one, of how many", () => {
    const { show, host } = signals();
    show([[]], [rows("a", "b", "c")], [rows("a", "b", "c", "d", "e", "f", "g")]);
    expect(host.notified.map((n) => [n.title, n.body])).toEqual([
      ["api", "Approval: needs you"],
      ["api", "Approval: needs you"],
      ["api", "Approval: needs you"],
      ["Needs you", "4 need you"],
    ]);
  });

  it("doesn't notify again of an item still open", () => {
    const { show, host } = signals();
    show([[]], [[needRow("a")]], [[needRow("a")]], [[needRow("a"), needRow("b")]]);
    expect(host.notified.map((n) => n.title)).toEqual(["api", "api"]);
  });
});
