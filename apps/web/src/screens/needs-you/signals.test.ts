// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DISMISSED_MS, type NeedRow } from "../../subjects/needs-you.ts";
import { NOTICE, mounted, needRow as aRow, needsBody } from "./needs.fixture.ts";
import { NEEDS_YOU_ROUTE, NeedsYouSignals } from "./signals.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.useRealTimers();
});

/** The signals over a fake client and host, the page hidden unless `shown`. */
function signals(shown = false) {
  const page = mount();
  page.host.page.shown = shown;
  page.render(createElement(NeedsYouSignals));
  const sub = page.fake.opened(1).sub;
  let last = 0;
  /** Shows the view as read at the event `at`. */
  const showAt = (at: number, ...body: Parameters<typeof needsBody>) => {
    last = at;
    act(() => page.fake.view(sub, needsBody(...body), at));
  };
  return {
    ...page,
    showAt,
    /** Shows each, read at its latest opening, or where the one before was if that is later. */
    show: (...bodies: Parameters<typeof needsBody>[]) => {
      for (const body of bodies) {
        showAt(
          Math.max(last, ...body[0].map((row) => row.openedEvent), ...(body[4] ?? [])),
          ...body,
        );
      }
    },
  };
}

/** A row opened by the event its id's letter is in the alphabet, unless `over` says. */
const needRow = (id: string, over: Partial<NeedRow> = {}) =>
  aRow(id, { openedEvent: id.charCodeAt(0) - 96, ...over });

const rows = (...ids: string[]) => ids.map((id) => needRow(id));

/** Each notification `host` was told, as its title and body. */
const told = (host: ReturnType<typeof signals>["host"]) =>
  host.notified.map((n) => [n.title, n.body]);

describe("NeedsYouSignals", () => {
  it("counts every open row, a notice's too, on the badge", () => {
    const { show, host } = signals();
    show([[needRow("a"), needRow("n", NOTICE)]], [[needRow("a")]]);
    expect(host.badges).toEqual([2, 1]);
  });

  it("notifies of an item opened after the first body, by its agent and kind only", () => {
    const { show, host } = signals();
    const options = [{ label: "Yes", why: "now", recommended: true }];
    const asks = [{ question: "Go?", options, many: false }];
    show([[needRow("a")]], [[needRow("a"), needRow("b", { label: "Question", asks })]]);
    expect(host.notified).toEqual([
      { title: "@api", body: "Question: needs you", route: NEEDS_YOU_ROUTE },
    ]);
  });

  it("says which computer it is of in the title and in each notification, once that has a name", () => {
    const { show, host, fake } = signals();
    act(() => fake.computer("Mac"));
    show([[]], [[needRow("a")]], [[needRow("a")], [], 0, 2, [2, 1]]);
    expect([host.names, told(host)]).toEqual([
      [null, "Mac"],
      [
        ["Mac: @api", "Approval: needs you"],
        ["Mac: Needs you", "1 more needs you"],
      ],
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
    show([[]], [[needRow("n", NOTICE)]]);
    expect(host.notified).toEqual([]);
  });

  it("counts on the badge what is open past the rows shown", () => {
    const { show, host } = signals();
    show([rows("a"), [], 0, 12]);
    expect(host.badges).toEqual([12]);
  });

  it("doesn't notify of an item that came into view as another closed, though the newest", () => {
    const { show, host } = signals();
    show([rows("a", "b"), [], 0, 3, [3, 2, 1]], [rows("b", "c"), [], 0, 2, [3, 2]]);
    expect(told(host)).toEqual([]);
  });

  it("notifies of a new item no row shows as another closes and an old one takes its row", () => {
    const { show, host } = signals();
    show([rows("b", "c"), [], 0, 3, [3, 2, 1]], [rows("c", "a"), [], 0, 3, [4, 3, 1]]);
    expect(told(host)).toEqual([["Needs you", "1 more needs you"]]);
  });

  it("notifies by name of a new item shown, whatever the clock said as it opened", () => {
    const { show, host } = signals();
    const early = needRow("d", { openedAt: "2026-12-20T09:00:00Z", agentLabel: "early" });
    const tied = needRow("e", { agentLabel: "tied" });
    show(
      [rows("b", "c"), [], 0, 3, [3, 2, 1]],
      [[early, tied, needRow("b")], [], 0, 5, [5, 4, 3, 2, 1]],
    );
    expect(told(host)).toEqual([
      ["early", "Approval: needs you"],
      ["tied", "Approval: needs you"],
    ]);
  });

  it("notifies of new items no row shows, by how many there are", () => {
    const { show, host } = signals();
    show(
      [rows("a", "b")],
      [rows("a", "b"), [], 0, 3, [3, 2, 1]],
      [rows("a", "b"), [], 0, 5, [5, 4, 3, 2, 1]],
    );
    expect(told(host)).toEqual([
      ["Needs you", "1 more needs you"],
      ["Needs you", "2 more need you"],
    ]);
  });

  it("doesn't notify of an item closed before the page loaded that opens again", () => {
    const { showAt, host } = signals();
    showAt(9, []);
    showAt(10, [needRow("a")]);
    expect(told(host)).toEqual([]);
  });

  it("notifies of what opens after the daemon's store is another, whose events start lower", () => {
    const { showAt, host } = signals();
    showAt(9, [needRow("h")]);
    showAt(2, [needRow("b", { agentLabel: "there already" })]);
    showAt(3, [needRow("b"), needRow("c", { agentLabel: "new" })]);
    expect(told(host)).toEqual([["new", "Approval: needs you"]]);
  });

  it("keeps the words of a dismissed item that is open again, whatever screen is open", () => {
    vi.useFakeTimers();
    const { fake, show } = signals();
    const { drafts } = fake.stores;
    for (const row of rows("a", "b")) {
      drafts.write(row, "main");
      drafts.dismiss(row.id);
    }
    show([[]], [rows("a")]);
    vi.advanceTimersByTime(DISMISSED_MS);
    expect([drafts.of("a")?.text, drafts.of("b")]).toEqual(["main", undefined]);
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
      ["@api", "Approval: needs you"],
      ["@api", "Approval: needs you"],
      ["@api", "Approval: needs you"],
      ["Needs you", "4 need you"],
    ]);
  });

  it("doesn't notify again of an item still open", () => {
    const { show, host } = signals();
    show([[]], [[needRow("a")]], [[needRow("a")]], [[needRow("a"), needRow("b")]]);
    expect(host.notified.map((n) => n.title)).toEqual(["@api", "@api"]);
  });
});
