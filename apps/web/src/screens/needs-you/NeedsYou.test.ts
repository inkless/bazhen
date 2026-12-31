// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { tasksBody } from "../fleet/fleet.fixture.ts";
import { failureOf } from "../../subjects/refusal.ts";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import {
  NOTICE,
  NO_MORE,
  agentOf,
  answered,
  mounted,
  needRow,
  needsBody,
  inputOf,
} from "./needs.fixture.ts";
import { becomesNo } from "./waited.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.history.replaceState(null, "", "/");
});

/** The screen over a fake client and host; `sub` is the nth subscription it opened of its needs. */
function screen(answer?: (path: string) => unknown) {
  const page = mount(answer);
  page.render(createElement(NeedsYouScreen, { now: Date.parse("2026-12-20T10:05:00Z") }));
  const opens = (view: string) =>
    page.fake.sent.flatMap((s) => (s.type === "open" && s.view === view ? [s.sub] : []));
  const sub = (n: number) => opens("needs_you")[n - 1] ?? -1;
  const tasks = () => opens("work.assignments")[0] ?? -1;
  const text = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent?.trim());
  const press = async (label: string, within: ParentNode = page.element) => {
    const button = [...within.querySelectorAll("button")].find(
      (b) => b.textContent?.trim() === label,
    );
    if (button === undefined)
      throw new Error(`no button "${label}" in ${text("button").join(", ")}`);
    await act(async () => button.click());
  };
  const row = (id: string) => {
    const found = page.element.querySelector<HTMLElement>(`[data-need="${id}"]`);
    if (found === null) throw new Error(`no row ${id}`);
    return found;
  };
  return { ...page, sub, tasks, text, press, row };
}

/** The label of the button pending in `row`, if one is. */
const pendingIn = (row: Element) => row.querySelector("button[data-pending]")?.textContent;

/** The key of each action `sent`. */
const keysSent = (sent: ReturnType<typeof screen>["fake"]["sent"]) =>
  sent.flatMap((s) => (s.type === "act" ? [s.key] : []));

/** The reply's box of `row`. */
function fieldOf(row: Element) {
  const field = row.querySelector("textarea");
  if (field === null) throw new Error("no reply field");
  return field;
}

/** An agent's question to the person, which offers a reply and a dismissal. */
const question = (id: string, over: Parameters<typeof needRow>[1] = {}) =>
  needRow(id, { kind: "escalation", label: "Question", actions: ["reply", "dismiss"], ...over });

/** An approval, which a stray letter would answer. */
const approval = (id: string) => needRow(id, { actions: ["allow", "deny"] });

/** The daemon's own no, in its words. */
const saysNo = (message: string) =>
  Object.assign(new Error(message), { problem: { code: "conflict", message } });

/** Types `value` into the textarea of `row`, as a person would. */
function typeInto(row: Element, value: string) {
  const field = fieldOf(row);
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(
      field,
      value,
    );
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

/** The refusals the toasts say, leaving out one sliding away as it closes. */
const refusals = () =>
  [...document.querySelectorAll(".toast:not([data-exiting]) [role=alert]")].map((e) =>
    e.textContent?.trim(),
  );

/** The toasts' region, which mounts beside the page. */
function toastRegion() {
  const region = document.querySelector(".toasts");
  if (region === null) throw new Error("no toasts");
  return region;
}

/** The button named `label` in `within`. */
function buttonIn(within: ParentNode, label: string) {
  const button = [...within.querySelectorAll("button")].find((b) => b.textContent === label);
  if (button === undefined) throw new Error(`no button "${label}"`);
  return button;
}

/** The closed row `id` in `within`. */
function closedIn(within: ParentNode, id: string) {
  const found = within.querySelector(`[data-closed="${id}"]`);
  if (found === null) throw new Error(`no closed row ${id}`);
  return found;
}

/** The keys the actions were posted under. */
const keysOf = (sent: ReturnType<typeof screen>["fake"]["sent"]) =>
  sent.flatMap((s) => (s.type === "act" ? [s.key] : []));

/** The args its needs were opened with, each time. */
const opensOf = (sent: ReturnType<typeof screen>["fake"]["sent"]) =>
  sent.flatMap((s) => (s.type === "open" && s.view === "needs_you" ? [s.args] : []));

/** The actions posted, as path and body. */
const posted = (sent: ReturnType<typeof screen>["fake"]["sent"]) =>
  sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));

const refused = () => ({ refused: true });

/** What the page that the question `id` is about asks, `done` of its `count` decisions answered. */
const askedPage = (id: string, count: number, done: number[] = []) => {
  const all = Array.from({ length: count }, (_, at) => ({
    number: at + 1,
    question: `Question ${at + 1}?`,
    isAnswered: done.includes(at + 1),
  }));
  return {
    id,
    address: "tasks/LK-1/a%20page.html",
    decisionCount: count,
    answeredCount: done.length,
    decisions: all.filter(({ isAnswered }) => count <= 4 || !isAnswered).slice(0, 4),
  };
};

const ABOUT = wireId("attn", 1);

/** The screen with one question, about a page that asks `count` decisions, those `done` answered. */
function pageScreen(count: number, done: number[] = []) {
  const page = screen();
  const { fake, sub, row } = page;
  act(() => fake.view(sub(1), needsBody([question(ABOUT, { summary: "How is it?" })])));
  act(() =>
    fake.view(fake.subOf("work.asked_pages"), {
      fields: {},
      lists: { pages: [askedPage(ABOUT, count, done)] },
    }),
  );
  return { ...page, card: () => row(ABOUT) };
}

/** Presses `button` as a finger, pen or mouse does; `.click()` is a screen reader's press. */
async function point(
  button: Element,
  pointerType = "mouse",
  whileDown = () => {},
  afterUp = () => {},
) {
  const init = { bubbles: true, cancelable: true, button: 0, detail: 1, pointerType };
  const contact = { pointerId: 1, width: 1, height: 1 };
  await act(async () => {
    button.dispatchEvent(
      new PointerEvent("pointerdown", { ...init, ...contact, pressure: 0.5, buttons: 1 }),
    );
  });
  // Drawn between the two, as in a browser.
  act(whileDown);
  await act(async () => {
    button.dispatchEvent(new PointerEvent("pointerup", { ...init, ...contact }));
    // The rest of a tap comes in a task of its own.
    await new Promise((resolve) => setTimeout(resolve));
  });
  act(afterUp);
  await act(async () => {
    button.dispatchEvent(new PointerEvent("click", init));
  });
}

/** Presses `key` where focus is, giving the open row focus is on after, if it is on one. */
function pressKey(key: string, held: KeyboardEventInit = {}) {
  const init = { key, bubbles: true, cancelable: true, ...held };
  const event = new KeyboardEvent("keydown", init);
  act(() => void document.activeElement?.dispatchEvent(event));
  return document.activeElement?.getAttribute("data-need");
}

/** A screen with a card of an agent on "Merge the log"; `where` is what its card says. */
function working() {
  const page = screen();
  const { fake, sub, tasks, text } = page;
  act(() => fake.view(sub(1), needsBody([needRow("a")])));
  act(() => fake.view(tasks(), tasksBody({ 1: "Merge the log" })));
  return { ...page, named: () => text(".need-task") };
}

const NAMED = ["Task Merge the log"];

/** How far the list goes for a reply's box 60 px past its end, as it gets smaller in a window `width` wide. */
function scrolledIn(width: number) {
  vi.spyOn(window, "innerWidth", "get").mockReturnValue(width);
  const told: (() => void)[] = [];
  class Observer {
    constructor(tell: () => void) {
      told.push(tell);
    }
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  vi.stubGlobal("ResizeObserver", Observer);
  const { fake, sub, row, element } = screen();
  act(() => fake.view(sub(1), needsBody([question("a")])));
  const pane = element.querySelector<HTMLElement>(".bz-scroll-pane");
  if (pane === null) throw new Error("no pane");
  pane.style.overflowY = "auto";
  const field = fieldOf(row("a"));
  vi.spyOn(pane, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 100, 300, 200));
  vi.spyOn(field, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 320, 300, 40));
  act(() => field.focus());
  act(() => {
    for (const tell of told) tell();
  });
  return pane.scrollTop;
}

describe("NeedsYouScreen", () => {
  it("brings the reply's box back into sight as a phone's keyboard takes from the list, and moves nothing in a wide window", () => {
    const onPhone = scrolledIn(390);
    unmount();
    expect([onPhone, scrolledIn(1200)]).toEqual([60, 0]);
  });

  it("names the task of a row's agent apart from it, whole and as a link, though both are one name", () => {
    const { fake, sub, tasks, text, element } = screen();
    const rows = [needRow("a", agentOf("LK-214")), needRow("b", { agentId: wireId("agent", 2) })];
    act(() => fake.view(sub(1), needsBody(rows)));
    act(() => fake.view(tasks(), tasksBody({ 1: "Sync", 2: "Merge" }, { 1: "LK-214" })));
    const links = [...element.querySelectorAll(".need-task a")].map((a) => a.getAttribute("href"));
    expect([text(".need-where"), text(".need-task"), links]).toEqual([
      ["web \u00b7 agent @LK-214", "web \u00b7 agent @api"],
      ["Task LK-214 Sync", "Task Merge"],
      ["/tasks/LK-214", `/tasks/${wireId("task", 2)}`],
    ]);
  });

  it("moves by J and K among its open rows, and opens on Enter the agent of the one it is on", () => {
    const { fake, sub, element, row } = screen();
    const [first, second] = [wireId("agent", 1), wireId("agent", 2)];
    const rows = [
      needRow("a", { agentId: first, actions: ["allow"] }),
      needRow("b", { agentId: second }),
      needRow("none", { agentId: null }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    const enter = () => {
      pressKey("Enter");
      return window.location.pathname;
    };
    buttonIn(row("a"), "Allow").focus();
    const paths = [enter()];
    element.querySelector<HTMLElement>(".bz-scroll-pane")?.focus();
    expect(["j", "k", "k"].map((key) => pressKey(key))).toEqual(["a", "none", "b"]);
    pressKey("j");
    paths.push(enter());
    pressKey("k");
    paths.push(enter());
    expect(paths).toEqual(["/", "/", `/agents/${second}`]);
  });

  it("answers by A and D the row focus is on or in, by its own buttons' actions", async () => {
    const { fake, sub, row } = screen();
    const rows = [
      needRow("a", { actions: ["allow", "deny"] }),
      needRow("b", { actions: ["allow", "deny"] }),
      needRow("c", { kind: "failed", actions: ["dismiss"] }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    buttonIn(row("a"), "Deny").focus();
    await act(async () => void pressKey("a"));
    for (const id of ["b", "c"]) {
      act(() => row(id).focus());
      await act(async () => void pressKey("d"));
    }
    expect(posted(fake.sent)).toEqual([
      ["/v1/attention/a/answer", { decision: "allow" }],
      ["/v1/attention/b/answer", { decision: "deny" }],
      ["/v1/attention/c/dismiss", {}],
    ]);
  });

  it("answers nothing by a key held, pressed again while one is in flight, or with no row in focus", async () => {
    const { fake, sub, row, element } = screen();
    const rows = [
      needRow("a", { actions: ["allow", "deny", "reply"] }),
      needRow("b", { actions: ["deny"] }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    const tries: number[] = [];
    const attempt = async (key: string, held?: KeyboardEventInit) => {
      await act(async () => void pressKey(key, held));
      tries.push(posted(fake.sent).length);
    };
    element.querySelector<HTMLElement>(".bz-scroll-pane")?.focus();
    await attempt("a");
    act(() => row("b").focus());
    await attempt("a");
    act(() => row("a").focus());
    await attempt("a", { repeat: true });
    await attempt("a", { ctrlKey: true });
    await attempt("a", { isComposing: true });
    await attempt("a", { keyCode: 229 });
    await attempt("a");
    await attempt("d");
    await attempt("r");
    expect(tries).toEqual([0, 0, 0, 0, 0, 0, 1, 1, 1]);
    expect(row("a").querySelector("textarea")).toBeNull();
  });

  it("answers nothing by a key on the reply's own buttons, only on the rest of its row", async () => {
    const { fake, sub, row } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("a", { actions: ["reply", "deny"] })])));
    act(() => row("a").focus());
    pressKey("r");
    const tries: number[] = [];
    for (const from of [buttonIn(row("a"), "Cancel"), row("a")]) {
      act(() => from.focus());
      await act(async () => void pressKey("d"));
      tries.push(posted(fake.sent).length);
    }
    expect(tries).toEqual([0, 1]);
  });

  it("answers nothing by D on a row that offers neither Deny nor Dismiss", async () => {
    const { fake, sub, row } = screen();
    const rows = [
      needRow("a", { actions: ["allow", "reply", "resend"] }),
      needRow("b", { actions: ["deny"] }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    for (const id of ["a", "b"]) {
      act(() => row(id).focus());
      await act(async () => void pressKey("d"));
    }
    expect(posted(fake.sent)).toEqual([["/v1/attention/b/answer", { decision: "deny" }]]);
  });

  it("answers the next row by no second tap of A that comes as the first closes its own", async () => {
    const { fake, sub, row } = screen();
    const rows = ["a", "b"].map((id) => needRow(id, { actions: ["allow"] }));
    act(() => fake.view(sub(1), needsBody(rows)));
    act(() => row("a").focus());
    await act(async () => void pressKey("a"));
    act(() => fake.view(sub(1), needsBody(rows.slice(1))));
    await act(async () => void pressKey("a"));
    expect([document.activeElement === row("b"), posted(fake.sent)]).toEqual([
      true,
      [["/v1/attention/a/answer", { decision: "allow" }]],
    ]);
  });

  it("answers the next row by no second click that comes as the first closes its own", async () => {
    const { fake, sub, row } = screen();
    const rows = ["a", "b"].map((id) => needRow(id, { actions: ["allow"] }));
    act(() => fake.view(sub(1), needsBody(rows)));
    await point(buttonIn(row("a"), "Allow"));
    act(() => fake.view(sub(1), needsBody(rows.slice(1))));
    await point(buttonIn(row("b"), "Allow"));
    expect(posted(fake.sent)).toEqual([["/v1/attention/a/answer", { decision: "allow" }]]);
  });

  it("takes a click at once on a row above the one that closed", async () => {
    const { fake, sub, row } = screen();
    const rows = ["a", "b"].map((id) => needRow(id, { actions: ["allow"] }));
    act(() => fake.view(sub(1), needsBody(rows)));
    act(() => fake.view(sub(1), needsBody(rows.slice(0, 1))));
    await point(buttonIn(row("a"), "Allow"));
    expect(posted(fake.sent)).toEqual([["/v1/attention/a/answer", { decision: "allow" }]]);
  });

  it("answers no row from the first whose task just changed, as its name may wrap and move them", async () => {
    const { fake, sub, tasks, row } = screen();
    const rows = [2, 1, 3].map((n) =>
      needRow(`of-${n}`, { agentId: wireId("agent", n), actions: ["allow"] }),
    );
    act(() => fake.view(sub(1), needsBody(rows)));
    act(() => fake.view(tasks(), tasksBody({ 1: "Merge the log" })));
    for (const { id } of rows) await point(buttonIn(row(id), "Allow"));
    expect(posted(fake.sent)).toEqual([["/v1/attention/of-2/answer", { decision: "allow" }]]);
  });

  it.each([
    ["is replaced", { 1: "Tag the release" }, []],
    ["is cleared", {}, []],
    ["stays as another agent's changes", { 1: "Merge the log", 9: "Ship" }, ["allow"]],
  ])("answers a row by a click as its task's title %s", async (_, titles, answers) => {
    const { fake, sub, tasks, row } = screen();
    act(() => fake.view(tasks(), tasksBody({ 1: "Merge the log" })));
    act(() => fake.view(sub(1), needsBody([needRow("a", { actions: ["allow"] })])));
    act(() => fake.view(tasks(), tasksBody(titles)));
    await point(buttonIn(row("a"), "Allow"));
    expect(posted(fake.sent).map(([, body]) => body)).toEqual(
      answers.map((decision) => ({ decision })),
    );
  });

  it("opens no reply on a row that just moved", async () => {
    const { fake, sub, row } = screen();
    const rows = ["a", "b"].map((id) => needRow(id, { actions: ["reply"] }));
    act(() => fake.view(sub(1), needsBody(rows)));
    act(() => fake.view(sub(1), needsBody(rows.slice(1))));
    await point(buttonIn(row("b"), "Reply"));
    expect(row("b").querySelector("textarea")).toBe(null);
  });

  it.each(["touch", "pen"])("answers no row that just moved by a %s press", async (pointer) => {
    const { fake, sub, row } = screen();
    const rows = ["a", "b"].map((id) => needRow(id, { actions: ["allow"] }));
    act(() => fake.view(sub(1), needsBody(rows)));
    act(() => fake.view(sub(1), needsBody(rows.slice(1))));
    await point(buttonIn(row("b"), "Allow"), pointer);
    expect(posted(fake.sent)).toEqual([]);
  });

  it("takes a screen reader's press on a row that just moved, which goes where it reads", async () => {
    const { fake, sub, row } = screen();
    const rows = ["a", "b"].map((id) => needRow(id, { actions: ["allow"] }));
    act(() => fake.view(sub(1), needsBody(rows)));
    act(() => fake.view(sub(1), needsBody(rows.slice(1))));
    await act(async () => buttonIn(row("b"), "Allow").click());
    expect(posted(fake.sent)).toEqual([["/v1/attention/b/answer", { decision: "allow" }]]);
  });

  it("takes Enter on a moved row's button, which goes where focus is", async () => {
    const { fake, sub, row } = screen();
    const rows = ["a", "b"].map((id) => needRow(id, { actions: ["allow"] }));
    act(() => fake.view(sub(1), needsBody(rows)));
    act(() => fake.view(sub(1), needsBody(rows.slice(1))));
    act(() => buttonIn(row("b"), "Allow").focus());
    await act(async () => void pressKey("Enter"));
    await act(async () => {
      document.activeElement?.dispatchEvent(
        new KeyboardEvent("keyup", { key: "Enter", bubbles: true }),
      );
    });
    expect(posted(fake.sent)).toEqual([["/v1/attention/b/answer", { decision: "allow" }]]);
  });

  it("opens a message to the agent of a row that isn't a question by R, and goes back to the row on Cancel", async () => {
    const { fake, sub, row, press } = screen();
    const actions = ["reply" as const, "dismiss" as const];
    const failed = needRow("a", { kind: "failed", agentLabel: "@lark-3", actions });
    act(() => fake.view(sub(1), needsBody([failed])));
    act(() => row("a").focus());
    pressKey("r");
    const field = document.activeElement === fieldOf(row("a"));
    const name = fieldOf(row("a")).labels[0]?.textContent;
    await act(async () => void pressKey("d"));
    await press("Cancel");
    expect([field, name, posted(fake.sent), document.activeElement === row("a")]).toEqual([
      true,
      "Your message to agent @lark-3",
      [],
      true,
    ]);
    expect(row("a").querySelector("textarea")).toBeNull();
  });

  it("carries on by J from the row that followed, as the one its button answered closes", () => {
    const { fake, sub, row } = screen();
    const rows = ["a", "b", "c"].map((id) => needRow(id, { actions: ["allow"] }));
    act(() => fake.view(sub(1), needsBody(rows)));
    act(() => buttonIn(row("a"), "Allow").focus());
    act(() => fake.view(sub(1), needsBody(rows.slice(1))));
    expect(document.activeElement).toBe(row("b"));
    expect(pressKey("j")).toBe("c");
  });

  it("opens the agent of a row by its last button, and offers none for a row of no agent", async () => {
    const { fake, sub, row, press } = screen();
    const id = wireId("agent", 1);
    const agent = { agentId: id, actions: ["allow" as const, "deny" as const] };
    act(() => fake.view(sub(1), needsBody([needRow("a", agent), needRow("b", { agentId: null })])));
    const buttons = (of: string) =>
      [...row(of).querySelectorAll("button")].map((b) => b.textContent);
    expect([buttons("a"), buttons("b")]).toEqual([
      ["Allow", "Deny", "Deny with a reason", "Open terminal"],
      [],
    ]);
    expect(buttonIn(row("a"), "Open terminal").getAttribute("aria-label")).toBe(
      "Open terminal, agent api",
    );
    await press("Open terminal", row("a"));
    expect(window.location.pathname).toBe(`/agents/${id}`);
  });

  it("draws each open row in the daemon's order, with its kind, project, agent, wait and summary", () => {
    const { fake, text, sub } = screen();
    act(() =>
      fake.view(
        sub(1),
        needsBody([needRow("b", { label: "Question", tone: "caution" }), needRow("a")]),
      ),
    );
    expect(text("[data-need]")).toEqual([
      "Questionweb \u00b7 agent @api5 minAllow bOpen terminal",
      "Approvalweb \u00b7 agent @api5 minAllow aOpen terminal",
    ]);
  });

  it("says on a row's meta line its agent's project, then the agent, by short id if it has no name", () => {
    const { fake, text, sub } = screen();
    const nameless = needRow("b", {
      agentLabel: "web (3f9a2c)",
      agentShortLabel: "3f9a2c",
    });
    act(() => fake.view(sub(1), needsBody([needRow("a"), nameless, needRow("n", NOTICE)])));
    expect(text("[data-need] .need-where")).toEqual(["web \u00b7 agent @api", "web \u00b7 3f9a2c"]);
  });

  it("names the task of a row's agent once known, and the next as the agent's changes", () => {
    const { fake, sub, tasks, text } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("a")])));
    const named = [text(".need-task")];
    for (const title of ["Merge the log", "Tag the release"]) {
      act(() => fake.view(tasks(), tasksBody({ 1: title })));
      named.push(text(".need-task"));
    }
    expect(named).toEqual([[], ["Task Merge the log"], ["Task Tag the release"]]);
  });

  it("names no task while the tasks can't be read, as the one it had may be over, and again after", () => {
    const { fake, tasks, named } = working();
    const seen = [named()];
    act(() => fake.gone(tasks(), "unavailable"));
    seen.push(named());
    act(() => fake.up());
    act(() => fake.view(tasks(), tasksBody({ 1: "Merge the log" })));
    expect([...seen, named()]).toEqual([NAMED, [], NAMED]);
  });

  it("names no task while the tasks alone lost track of their changes", () => {
    const { fake, tasks, named } = working();
    const before = named();
    act(() => fake.changes(tasks(), [{ op: "drop", list: "assignments", id: "none" }]));
    expect([before, named()]).toEqual([NAMED, []]);
  });

  it("goes on naming a task while the connection is down, as old as the card it is on", () => {
    const { fake, named } = working();
    act(() => fake.down());
    expect(named()).toEqual(NAMED);
  });

  it("names no task from before the connection dropped on a card read since", () => {
    const { fake, sub, named } = working();
    act(() => fake.down());
    act(() => fake.up());
    const before = named();
    act(() => fake.view(sub(1), needsBody([needRow("a")])));
    expect([before, named()]).toEqual([NAMED, []]);
  });

  it("keeps a task's title in an element of its own, however it is worded", () => {
    const { fake, sub, tasks, text } = screen();
    const title = "Merge \u00b7 http://host from 10.0.0.1";
    act(() => fake.view(sub(1), needsBody([needRow("a")])));
    act(() => fake.view(tasks(), tasksBody({ 1: title })));
    expect(text(".need-task bdi")).toEqual([title]);
  });

  it("describes a row by whose it is and its task, for a move to it to say", () => {
    const { fake, sub, tasks, row, element } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("a"), needRow("bare", NOTICE)])));
    act(() => fake.view(tasks(), tasksBody({ 1: "Merge the log" })));
    const described = ["a", "bare"].map((id) => row(id).getAttribute("aria-describedby"));
    const said = [".need-where", ".need-task"].map((part) => element.querySelector(part));
    expect([said.map((each) => each?.textContent), described]).toEqual([
      ["web \u00b7 agent @api", "Task Merge the log"],
      [said.map((each) => each?.id).join(" "), null],
    ]);
  });

  it("describes a row by when its answer becomes no too, where one does", () => {
    const { fake, sub, row, element } = screen();
    const refusesAt = "2026-12-20T10:30:00Z";
    act(() =>
      fake.view(
        sub(1),
        needsBody([needRow("a", { refusesAt }), needRow("b", { ...NOTICE, refusesAt })]),
      ),
    );
    const described = ["a", "b"].map((id) =>
      row(id)
        .getAttribute("aria-describedby")
        ?.split(" ")
        .map((of) => element.querySelector(`[id="${of}"]`)?.textContent),
    );
    const no = becomesNo(refusesAt, Date.parse("2026-12-20T10:05:00Z"));
    expect(described).toEqual([["web \u00b7 agent @api", no], [no]]);
  });

  it("names no task on a row of no agent, or of an agent that holds none or several", () => {
    const { fake, sub, tasks, text } = screen();
    const rows = [
      needRow("one"),
      needRow("none", { agentId: wireId("agent", 2) }),
      needRow("several", { agentId: wireId("agent", 3) }),
      needRow("notice", NOTICE),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    const assignments = [
      { agent: 1, title: "Merge" },
      { agent: 3, title: "Ship" },
      { agent: 3, title: "Tag" },
    ].map(({ agent, title }, n) => ({
      id: wireId("asgn", n),
      agentId: wireId("agent", agent),
      taskId: wireId("task", n),
      shortId: null,
      title,
      preset: "worker",
    }));
    const fields = { openTasks: 3, assignmentCount: 3 };
    act(() => fake.view(tasks(), { fields, lists: { assignments } }));
    expect(text(".need-task")).toEqual(["Task Merge"]);
  });

  it("counts the open rows in its head, and counts again as one goes", () => {
    const { fake, text, sub } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("a"), needRow("b")])));
    const before = text(".needs-you-count");
    act(() =>
      fake.changes(sub(1), [
        { op: "drop", list: "open", id: "a" },
        { op: "set", field: "openCount", value: 1 },
      ]),
    );
    expect([before, text(".needs-you-count")]).toEqual([["2 open"], ["1 open"]]);
  });

  it("counts every open one in its head, and says how many more there are than its rows", () => {
    const { fake, text, sub } = screen();
    const open = [needRow("a"), needRow("b")];
    const said = [14, 3, 2].map((count) => {
      act(() => fake.view(sub(1), needsBody(open, [], 0, count)));
      return [text(".needs-you-count"), text(".needs-you-more")];
    });
    expect(said).toEqual([
      [["14 open"], ["12 more are open. They show here as these close."]],
      [["3 open"], ["1 more is open. It shows here as these close."]],
      [["2 open"], []],
    ]);
  });

  it("makes the first action a row offers its primary one, in the order they're drawn", () => {
    const { fake, sub, row } = screen();
    act(() =>
      fake.view(
        sub(1),
        needsBody([
          needRow("a", { actions: ["deny", "allow"] }),
          needRow("b", { kind: "undeliverable", actions: ["dismiss", "resend", "reply"] }),
        ]),
      ),
    );
    const variants = (id: string) =>
      [...row(id).querySelectorAll("button")].map((b) => [
        b.textContent,
        b.classList.contains("button-primary"),
      ]);
    expect([variants("a"), variants("b")]).toEqual([
      [
        ["Allow", true],
        ["Deny", false],
        ["Deny with a reason", false],
        ["Open terminal", false],
      ],
      [
        ["Reply with new text", true],
        ["Send the message again", false],
        ["Dismiss", false],
        ["Open terminal", false],
      ],
    ]);
  });

  it("says nothing needs you when nothing is open", () => {
    const { fake, text, sub } = screen();
    act(() => fake.view(sub(1), needsBody([])));
    expect(text(".mark-page-title")).toEqual(["Nothing needs you."]);
  });

  it("shows the mark while nothing is open and no closed ones are asked for", async () => {
    const { element, fake, press, sub } = screen();
    const isMarked = () => element.querySelector(".bz-shell-mark") !== null;
    const seen = [isMarked()];
    act(() => fake.view(sub(1), needsBody([needRow("a")], [], 3)));
    seen.push(isMarked());
    act(() => fake.view(sub(1), needsBody([], [], 3)));
    seen.push(isMarked());
    await press("Show closed");
    seen.push(isMarked());
    act(() => fake.view(sub(2), needsBody([], [], 3)));
    await press("Hide closed");
    seen.push(isMarked());
    expect(seen).toEqual([false, false, true, false, true]);
  });

  it("keeps focus on the button that shows the closed ones as the mark goes and comes", async () => {
    const { element, fake, press, sub } = screen();
    act(() => fake.view(sub(1), needsBody([], [], 3)));
    act(() => buttonIn(element, "Show closed").focus());
    await press("Show closed");
    act(() => fake.view(sub(2), needsBody([], [], 3)));
    const shown = document.activeElement?.textContent;
    await press("Hide closed");
    expect([shown, document.activeElement?.textContent]).toEqual(["Hide closed", "Show closed"]);
  });

  it("says why it can't show what needs you when the view fails", () => {
    const { fake, text, sub } = screen();
    act(() =>
      fake.tell({ type: "gone", sub: sub(1), gen: fake.opened(sub(1)).gen, reason: "too_large" }),
    );
    expect(text(".error-state-message")).toEqual([
      "Couldn't read what needs you: this view is too large for the daemon to send",
    ]);
  });

  it("shows a card whose actions this page doesn't know with its terminal, and none in their place", async () => {
    const { fake, sub, row } = screen();
    const names = (id: string) =>
      [...row(id).querySelectorAll("button")].map((button) => button.textContent);
    const open = [
      { ...needRow("a", { agentId: wireId("agent", 1) }), actions: ["snooze"] },
      { ...needRow("b", { agentId: wireId("agent", 1) }), actions: ["allow_once", "deny"] },
    ];
    act(() => fake.view(sub(1), { ...needsBody([]), lists: { open, closed: [] } }));
    act(() => row("b").focus());
    await act(async () => void pressKey("a"));
    expect([names("a"), names("b"), posted(fake.sent)]).toEqual([
      ["Open terminal"],
      ["Deny", "Deny with a reason", "Open terminal"],
      [],
    ]);
  });

  it("offers exactly the actions the daemon lists for a row", () => {
    const { fake, text, sub } = screen();
    act(() =>
      fake.view(
        sub(1),
        needsBody([
          needRow("a", { agentId: null, actions: ["allow", "deny"] }),
          needRow("b", {
            agentId: null,
            kind: "undeliverable",
            actions: ["reply", "resend", "dismiss"],
          }),
        ]),
      ),
    );
    expect(text("[data-need] button")).toEqual([
      "Allow",
      "Deny",
      "Deny with a reason",
      "Reply with new text",
      "Send the message again",
      "Dismiss",
    ]);
  });

  it("answers an approval under a key, and stays pending until the row changes", async () => {
    const { fake, sub, press, row } = screen();
    const asked = needRow("a", { actions: ["allow", "deny"] });
    act(() => fake.view(sub(1), needsBody([asked])));
    await press("Allow");
    const pending = pendingIn(row("a"));
    act(() => fake.changes(sub(1), [{ op: "drop", list: "open", id: "a" }]));
    expect([posted(fake.sent), pending, fake.sent.at(-1)?.type]).toEqual([
      [["/v1/attention/a/answer", { decision: "allow" }]],
      "Allow",
      "act",
    ]);
  });

  it("stays pending while its answer is in flight, though the row comes again whole", async () => {
    let land: (() => void) | undefined;
    const held = (path: string) =>
      new Promise((done) => {
        land = () => done(answered(path));
      });
    const { fake, sub, press, row } = screen(held);
    const asked = needRow("a", { actions: ["allow", "deny"] });
    act(() => fake.view(sub(1), needsBody([asked])));
    await press("Allow");
    act(() => fake.view(sub(1), needsBody([{ ...asked }])));
    const flying = pendingIn(row("a"));
    await press("Allow");
    await act(async () => land?.());
    expect([flying, keysOf(fake.sent), pendingIn(row("a"))]).toEqual([
      "Allow",
      ["key-1"],
      undefined,
    ]);
  });

  it("says a refusal in a toast, offers the row's actions again, and retries under one key", async () => {
    const { fake, sub, press, row } = screen(refused);
    act(() => fake.view(sub(1), needsBody([needRow("a", { actions: ["dismiss"] })])));
    await press("Dismiss");
    const said = refusals();
    const offered = buttonIn(row("a"), "Dismiss").hasAttribute("data-disabled");
    await press("Try again", toastRegion());
    const keys = keysOf(fake.sent);
    expect([said, offered, keys.length, new Set(keys).size]).toEqual([
      ["Dismiss didn't go through for agent @api."],
      false,
      2,
      1,
    ]);
  });

  it("closes a refusal's toast once its row is gone", async () => {
    const { fake, sub, press } = screen(refused);
    act(() => fake.view(sub(1), needsBody([needRow("a", { actions: ["dismiss"] })])));
    await press("Dismiss");
    const said = refusals();
    act(() => fake.changes(sub(1), [{ op: "drop", list: "open", id: "a" }]));
    expect([said, refusals()]).toEqual([["Dismiss didn't go through for agent @api."], []]);
  });

  it("sends a reply's text", async () => {
    const { fake, sub, press, row } = screen();
    act(() =>
      fake.view(sub(1), needsBody([needRow("a", { kind: "question", actions: ["reply"] })])),
    );
    typeInto(row("a"), "yes, go on");
    await press("Send");
    expect(posted(fake.sent)).toEqual([["/v1/attention/a/reply", { body: "yes, go on" }]]);
  });

  it("says an item is answered in the terminal when it offers nothing here", () => {
    const { fake, sub, text } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("a", { answersInTerminal: true })])));
    expect(text("[data-need] .need-note")).toEqual(["Answer it in the agent's terminal."]);
  });

  it("says when a request nobody answers becomes no, and nothing of a time where it has none", () => {
    const { fake, sub, text } = screen();
    const refusesAt = "2026-12-20T10:30:00Z";
    act(() => fake.view(sub(1), needsBody([needRow("a", { refusesAt }), needRow("b")])));
    const now = Date.parse("2026-12-20T10:05:00Z");
    expect(text("[data-need] .need-note")).toEqual([becomesNo(refusesAt, now)]);
  });

  it("draws no row of actions where a row has none to offer", () => {
    const { fake, sub, text } = screen();
    act(() =>
      fake.view(
        sub(1),
        needsBody([
          needRow("a", { agentId: null, answersInTerminal: true }),
          needRow("c", { agentId: null, actions: ["allow"] }),
        ]),
      ),
    );
    expect(text("[data-need] .need-actions")).toEqual(["Allow"]);
  });

  it("shows what an approval asks to run, after the tool that runs it", () => {
    const { fake, sub, text } = screen();
    const detail = {
      tool: "Bash",
      ...NO_MORE,
      command: "rm -rf build",
      path: null,
      cwd: "/w",
      files: null,
      cut: [],
    };
    act(() => fake.view(sub(1), needsBody([needRow("a", { detail })])));
    expect([text("[data-need] .need-tool"), text("[data-need] code")]).toEqual([
      ["Bash"],
      ["rm -rf build"],
    ]);
  });

  const LS = {
    ...NO_MORE,
    tool: "Bash",
    command: "ls",
    path: null,
    cwd: null,
    files: null,
    cut: [],
  };

  it("says a command once, where the title has all of it, and again where the title is cut", () => {
    const { fake, sub, row } = screen();
    const titled = { ...LS, titled: true };
    const rows = [
      needRow("title", { summary: "ls", detail: titled }),
      needRow("box", { summary: "ls", detail: LS }),
      needRow("cut", { summary: "l", summaryCut: true, detail: titled }),
      needRow("bare", { summary: "CronList", detail: { ...LS, tool: "CronList", command: null } }),
      needRow("named", { summary: "x: y", detail: { ...LS, tool: "mcp__x__y", command: null } }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    const shown = (id: string) => [
      row(id).querySelector(".need-summary")?.textContent,
      row(id).querySelector(".need-detail")?.textContent,
    ];
    expect(["title", "box", "cut", "bare", "named"].map(shown)).toEqual([
      ["ls", undefined],
      ["ls", "Bash  ls"],
      ["l\u2026", "Bash  ls"],
      ["CronList", undefined],
      ["x: y", "mcp__x__y"],
    ]);
  });

  it("shows what loosens a guard before the command, even one the title has all of", () => {
    const { fake, sub, row, text } = screen();
    const input = [
      inputOf("dangerouslyDisableSandbox", "true", { loosens: true }),
      inputOf("timeout", "600"),
    ];
    const rows = [
      needRow("long", { detail: { ...LS, input } }),
      needRow("short", { summary: "ls", detail: { ...LS, input, titled: true } }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    const box = (id: string) => row(id).querySelector(".need-detail")?.textContent;
    expect(["long", "short"].map(box)).toEqual([
      "dangerouslyDisableSandboxtrueBash  lstimeout600",
      "dangerouslyDisableSandboxtruetimeout600",
    ]);
    expect(text("[data-need=short] [data-loosens]")).toEqual(["dangerouslyDisableSandboxtrue"]);
  });

  it("marks an input that is cut, names it above the actions, and spells out what is not drawn", () => {
    const { fake, sub, text } = screen();
    const input = [
      inputOf("file_path", "/w/a\u202eb"),
      inputOf("content", "one\n\ttwo", { cut: true }),
    ];
    const detail = { ...LS, tool: "Write", command: null, input, cut: ["input" as const] };
    act(() => fake.view(sub(1), needsBody([needRow("a", { detail })])));
    expect(text("[data-need] .need-inputs dd")).toEqual([
      "/w/a\\u{202e}b",
      "one\n\ttwo \u2026 cut short here",
    ]);
    expect(text("[data-need] .need-cut")).toEqual([
      "This request is cut short here, in content. Read all of it in the agent's terminal before you allow it.",
    ]);
  });

  it("says the agent's own words as the agent's, below what the request asks", () => {
    const { fake, sub, text } = screen();
    const detail = { ...LS, says: "Only a look" };
    act(() => fake.view(sub(1), needsBody([needRow("a", { detail }), needRow("b")])));
    expect(text("[data-need] .need-detail + .need-note")).toEqual(["The agent says: Only a look"]);
    expect(text("[data-need] .need-note")).toHaveLength(1);
  });

  it("names the path a command is asked to reach, but for one its title ends with", () => {
    const { fake, sub, row } = screen();
    const detail = { ...LS, path: "/etc/*" };
    const rows = [
      needRow("told", { summary: "Reach outside its folder: /etc/*", detail }),
      needRow("untold", { summary: "x: y", detail }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    const box = (id: string) => row(id).querySelector(".need-detail")?.textContent;
    expect(["told", "untold"].map(box)).toEqual(["Bash  ls", "Bash  lspath/etc/*"]);
  });

  it("says above an approval's actions that it is cut short, and where all of it is", () => {
    const { fake, sub, row } = screen();
    const detail = {
      ...NO_MORE,
      tool: "Bash",
      command: "make",
      path: null,
      cwd: null,
      files: null,
      cut: [],
    };
    const actions = ["allow", "deny"] as const;
    const rows = [
      needRow("whole", { detail, actions: [...actions] }),
      needRow("cut", { detail: { ...detail, cut: ["command"] }, actions: [...actions] }),
      needRow("summary", { summaryCut: true, actions: [...actions] }),
      needRow("other", { kind: "escalation", summaryCut: true, actions: ["dismiss"] }),
      needRow("mail", { kind: "undeliverable", summaryCut: true, actions: ["dismiss"] }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    const aboveActions = (id: string) =>
      row(id).querySelector(".need-cut:has(+ .need-actions)")?.textContent;
    const told =
      "This request is cut short here. Read all of it in the agent's terminal before you allow it.";
    expect(["whole", "cut", "summary", "other", "mail"].map(aboveActions)).toEqual([
      undefined,
      told,
      told,
      "This is cut short here. Read all of it in the agent's terminal.",
      "This message is cut short here. Whoever sent it has all of it.",
    ]);
  });

  it("names every file a request would change, then how many more it would", () => {
    const { fake, sub, row } = screen();
    const asked = { ...NO_MORE, tool: "fileChange", command: null, path: null, cwd: null };
    const names = ["/w/a.rs", "/w/deep/b.rs"];
    const rows = [
      needRow("all", { detail: { ...asked, files: { names, total: 2 }, cut: [] } }),
      needRow("some", { detail: { ...asked, files: { names, total: 3 }, cut: ["files"] } }),
      needRow("many", { detail: { ...asked, files: { names, total: 90 }, cut: ["files"] } }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    const shown = (id: string) => [
      [...row(id).querySelectorAll(".need-files li")].map((file) => file.textContent),
      row(id).querySelector(".need-more")?.textContent,
      row(id).querySelector(".need-cut")?.textContent,
    ];
    const cut =
      "This request is cut short here. Read all of it in the agent's terminal before you allow it.";
    expect(["all", "some", "many"].map(shown)).toEqual([
      [names, undefined, undefined],
      [names, "and 1 more file", cut],
      [names, "and 88 more files", cut],
    ]);
  });

  it("says the files are only in the terminal where it can name none, and never lists none", () => {
    const { fake, sub, row } = screen();
    const asked = { ...NO_MORE, tool: "fileChange", command: null, path: null, cwd: null };
    const unnamed = (total: number | null) => ({
      detail: { ...asked, files: { names: [], total }, cut: ["files" as const] },
    });
    act(() =>
      fake.view(
        sub(1),
        needsBody([needRow("unknown", unnamed(null)), needRow("long", unnamed(2))]),
      ),
    );
    const shown = (id: string) => [
      row(id).querySelector(".need-files"),
      row(id).querySelector(".need-more")?.textContent,
      row(id).querySelector(".need-cut")?.textContent,
    ];
    const told =
      "The files it would change are shown only in the agent's terminal. Read them there before you allow it.";
    expect(["unknown", "long"].map(shown)).toEqual([
      [null, undefined, told],
      [null, "2 files", told],
    ]);
  });

  it("spells out what a file's name holds that is not drawn, or turns the text around it", () => {
    const { fake, sub, text } = screen();
    const files = { names: ["/w/notes\u202egnp.sh", "/w\n/b\u200b.rs", "/w/\u05d0.rs"], total: 3 };
    const detail = {
      ...NO_MORE,
      tool: "fileChange",
      command: null,
      path: null,
      cwd: null,
      files,
      cut: [],
    };
    act(() => fake.view(sub(1), needsBody([needRow("a", { detail })])));
    expect(text("[data-need] .need-files li")).toEqual([
      "/w/notes\\u{202e}gnp.sh",
      "/w\\u{a}/b\\u{200b}.rs",
      "/w/\u05d0.rs",
    ]);
  });

  it("says that the request is cut short too where neither its files nor all its reason show", () => {
    const { fake, sub, text } = screen();
    const files = { names: [], total: null };
    const cut = ["files" as const];
    const detail = {
      ...NO_MORE,
      tool: "fileChange",
      command: null,
      path: null,
      cwd: null,
      files,
      cut,
    };
    act(() => fake.view(sub(1), needsBody([needRow("a", { detail, summaryCut: true })])));
    expect(text("[data-need] .need-cut")).toEqual([
      "This request is cut short here, and the files it would change are shown only in the agent's terminal. Read all of it there before you allow it.",
    ]);
  });

  it("says a folder a change asks to write in is not what allowing it gives", () => {
    const { fake, sub, text } = screen();
    const files = { names: ["/w/a.rs"], total: 1 };
    const detail = {
      ...NO_MORE,
      tool: "fileChange",
      command: null,
      path: "/w",
      cwd: null,
      files,
      cut: [],
    };
    act(() => fake.view(sub(1), needsBody([needRow("a", { detail })])));
    expect(text("[data-need] .need-note")).toEqual([
      "It also asks to write anywhere in /w. Allowing it here allows only this change.",
    ]);
  });

  it("notes where an approval runs, but not over saying to answer it in the terminal", () => {
    const { fake, sub, text } = screen();
    const detail = {
      tool: "Bash",
      ...NO_MORE,
      command: "make",
      path: null,
      cwd: "/home/dev/api",
      files: null,
      cut: [],
    };
    act(() =>
      fake.view(
        sub(1),
        needsBody([
          needRow("a", { detail }),
          needRow("b", { detail, answersInTerminal: true }),
          needRow("c"),
        ]),
      ),
    );
    expect(text("[data-need] .need-note")).toEqual([
      "Working directory /home/dev/api",
      "Answer it in the agent's terminal.",
    ]);
  });

  it("asks for closed rows only when shown them, then 20 more at a time", async () => {
    const { fake, sub, press, text } = screen();
    act(() => fake.view(sub(1), needsBody([], [], 45)));
    const before = opensOf(fake.sent).length;
    await press("Show closed");
    const closed = Array.from({ length: 20 }, (_, i) =>
      needRow(`c${i}`, { closedAt: "2026-12-20T10:01:00Z", closeText: "answered here" }),
    );
    act(() => fake.view(sub(2), needsBody([], closed, 45)));
    const drawn = text("[data-closed]").length;
    await press("Show more");
    const opens = opensOf(fake.sent);
    expect([before, drawn, opens]).toEqual([
      1,
      20,
      [{ closed: 0 }, { closed: 20 }, { closed: 40 }],
    ]);
  });

  it("stops offering more closed rows once it shows as many as the daemon will", async () => {
    const { fake, sub, press, text } = screen();
    const show = (nth: number, shown: number) => {
      const closed = Array.from({ length: shown }, (_, i) =>
        needRow(`c${i}`, { closedAt: "2026-12-20T10:01:00Z", closeText: "answered here" }),
      );
      act(() => fake.view(sub(nth), needsBody([], closed, 145)));
    };
    show(1, 0);
    await press("Show closed");
    for (const [i, shown] of [20, 40, 60, 80].entries()) {
      show(i + 2, shown);
      await press("Show more");
    }
    show(6, 100);
    expect([text("[data-closed]").length, text(".needs-you-closed button")]).toEqual([
      100,
      ["Hide closed"],
    ]);
  });

  it("says how many rows are closed beside the toggle, and nothing once none are", () => {
    const { fake, sub, text } = screen();
    act(() => fake.view(sub(1), needsBody([], [], 45)));
    const before = text(".needs-you-closed");
    act(() => fake.view(sub(1), needsBody([], [], 0)));
    expect([before, text(".needs-you-closed")]).toEqual([["45 closed.Show closed"], []]);
  });

  it("still offers the closed rows when how many there are can't be read", () => {
    const { fake, sub, text } = screen();
    act(() => fake.view(sub(1), { ...needsBody([]), fields: { closedCount: "45" } }));
    expect(text(".needs-you-closed")).toEqual(["How many are closed can't be read.Show closed"]);
  });

  it("hides the closed rows again, asking the view for none", async () => {
    const { fake, sub, press, text } = screen();
    act(() => fake.view(sub(1), needsBody([], [], 2)));
    await press("Show closed");
    const closed = [needRow("c0", { closeText: "answered here" }), needRow("c1")];
    act(() => fake.view(sub(2), needsBody([], closed, 2)));
    const shown = text("[data-closed]");
    await press("Hide closed");
    expect([shown, opensOf(fake.sent).at(-1), text("[data-closed]")]).toEqual([
      ["\u2713 answered hereAllow c0web \u00b7 agent @api", "Allow c1web \u00b7 agent @api"],
      { closed: 0 },
      [],
    ]);
  });

  it("counts in its foot what became no in the last 24 hours, with nothing open too", () => {
    const { fake, sub, text } = screen();
    const foot = (unansweredAt: readonly string[]) => {
      act(() => fake.view(sub(1), needsBody([], [], 12, 0, [], unansweredAt)));
      return text(".needs-you-closed > span");
    };
    const [late, early, before] = [
      "2026-12-20T03:10:00Z",
      "2026-12-19T10:05:01Z",
      "2026-12-19T10:05:00Z",
    ];
    expect([foot([late, early, before]), foot([late]), foot([before]), foot([])]).toEqual([
      ["2 refused in the last 24 hours, because nobody answered. 12 closed."],
      ["1 refused in the last 24 hours, because nobody answered. 12 closed."],
      ["12 closed."],
      ["12 closed."],
    ]);
  });

  it("says on a closed row whose it was and how long ago it closed", async () => {
    const { fake, sub, press, text } = screen();
    act(() => fake.view(sub(1), needsBody([], [], 3)));
    await press("Show closed");
    const closed = [
      needRow("c0", { closedAt: "2026-12-20T10:04:50Z" }),
      needRow("c1", { closedAt: "2026-12-20T03:05:00Z" }),
      needRow("c2", { ...NOTICE, closedAt: "2026-12-18T10:05:00Z" }),
    ];
    act(() => fake.view(sub(2), needsBody([], closed, 3)));
    expect(text(".need-closed-where")).toEqual([
      "web \u00b7 agent @api \u00b7 just now",
      "web \u00b7 agent @api \u00b7 7 h ago",
      "2 d ago",
    ]);
  });

  it("ticks no closed row nobody answered, as nobody decided it", async () => {
    const { fake, sub, press, text } = screen();
    act(() => fake.view(sub(1), needsBody([], [], 2)));
    await press("Show closed");
    const closed = [
      needRow("c0", { closeText: "nobody answered: refused", unanswered: true }),
      needRow("c1", { closeText: "answered here" }),
    ];
    act(() => fake.view(sub(2), needsBody([], closed, 2)));
    expect([text(".need-closed-how"), text("[data-unanswered]")]).toEqual([
      ["\u2013 nobody answered: refused", "\u2713 answered here"],
      ["\u2013 nobody answered: refused"],
    ]);
  });

  it("undoes a dismissal only where a closed row offers it, pending until the row reopens", async () => {
    const { fake, sub, press, text, element } = screen();
    act(() => fake.view(sub(1), needsBody([], [], 2)));
    await press("Show closed");
    const closed = [
      needRow("c0", { closeText: "dismissed here", reopenable: true }),
      needRow("c1", { closeText: "answered here" }),
    ];
    act(() => fake.view(sub(2), needsBody([], closed, 2)));
    const offered = text("[data-closed] button");
    await press("Undo");
    const pending = pendingIn(closedIn(element, "c0"));
    act(() =>
      fake.changes(sub(2), [
        { op: "drop", list: "closed", id: "c0" },
        { op: "put", list: "open", row: needRow("c0", { actions: ["dismiss"] }) },
      ]),
    );
    expect([offered, posted(fake.sent), pending, text("[data-closed]")]).toEqual([
      ["Undo"],
      [["/v1/needs/c0/reopen", {}]],
      "Undo",
      ["\u2713 answered hereAllow c1web \u00b7 agent @api"],
    ]);
  });

  it("says a refused undo in a toast naming whom the row is about", async () => {
    const { fake, sub, press } = screen(refused);
    act(() => fake.view(sub(1), needsBody([], [], 1)));
    await press("Show closed");
    act(() => fake.view(sub(2), needsBody([], [needRow("c0", { reopenable: true })], 1)));
    await press("Undo");
    expect(refusals()).toEqual(["Undo didn't go through for agent @api."]);
  });

  it("offers to notify only while the browser hasn't been asked", async () => {
    const page = mount(answered);
    page.host.page.permission = "default";
    page.render(createElement(NeedsYouScreen, { now: 0 }));
    const button = buttonIn(page.element, "Notify me in this browser");
    page.host.page.permission = "granted";
    await act(async () => button.click());
    expect([page.host.page.asked, page.element.textContent?.includes("Notify me")]).toEqual([
      1,
      false,
    ]);
  });
});

/** A screen showing `rows`, with the box of the first focused and `words` typed in it. */
function typing(
  rows: ReturnType<typeof needRow>[],
  words: string,
  answer?: (path: string) => unknown,
) {
  const page = screen(answer);
  act(() => page.fake.view(page.sub(1), needsBody(rows)));
  const first = page.row(rows[0]?.id ?? "");
  act(() => fieldOf(first).focus());
  typeInto(first, words);
  return { ...page, field: fieldOf(first) };
}

const CLOSED_ELSEWHERE =
  "This was closed or answered elsewhere, so your words weren't sent. Copy them if you still need them.";

/** Where each link in `within` leads. */
const linksIn = (within: ParentNode) =>
  [...within.querySelectorAll("a")].map((a) => a.getAttribute("href"));

describe("what an agent asks", () => {
  const summary = "Ship it on Monday?\n\nIt is ready.\n\n- one\n- two";

  it("names its card by its first line, with the rest as text and lists below", () => {
    const { fake, sub, row } = screen();
    act(() => fake.view(sub(1), needsBody([question("a", { summary })])));
    const parts = ["h2", ".need-text p", "li"].map((part) =>
      [...row("a").querySelectorAll(part)].map((e) => e.textContent),
    );
    expect([row("a").getAttribute("aria-label"), ...parts]).toEqual([
      "Question: Ship it on Monday?",
      ["Ship it on Monday?"],
      ["It is ready."],
      ["one", "two"],
    ]);
  });

  it("is normal text without a title where its first line is as long as they once were", () => {
    const { fake, sub, row } = screen();
    const long = "word ".repeat(40).trim();
    act(() => fake.view(sub(1), needsBody([question("a", { summary: long })])));
    expect([
      row("a").querySelector("h2"),
      row("a").querySelector(".need-text")?.textContent,
      row("a").getAttribute("aria-label"),
    ]).toEqual([null, long, `Question: ${long}`]);
  });

  it("is its first line once closed, and nothing an approval says is taken apart", async () => {
    const { fake, sub, row, element, press } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("b", { summary })], [], 1)));
    expect([row("b").querySelector("h2")?.textContent, row("b").querySelector("ul")]).toEqual([
      summary,
      null,
    ]);
    await press("Show closed");
    // One asked in a long line of its own, before titles were, is whole.
    const long = "\u8239 \uD83D\uDE00 ".repeat(100).trim();
    const undone = { reopenable: true, closeText: "dismissed" };
    const closed = [
      question("a", { summary, ...undone }),
      question("c", { summary: long, ...undone }),
    ];
    act(() => fake.view(sub(2), needsBody([], closed)));
    const said = ["a", "c"].map((id) => [
      closedIn(element, id).querySelector(".need-closed-what")?.textContent,
      closedIn(element, id).querySelector("button")?.getAttribute("aria-label"),
    ]);
    expect(said).toEqual([
      ["Ship it on Monday?", "Undo: dismissed, Ship it on Monday?"],
      [long, `Undo: dismissed, ${long}`],
    ]);
  });
});

describe("a notice about a plugin", () => {
  it("leads to the plugins in Settings, and one about a program nowhere", () => {
    const { fake, sub, row } = screen();
    const kinds = ["plugin_confirmed", "plugin_stopped", "plugin_failed", "program_confirmed"];
    const rows = kinds.map((kind) => needRow(kind, { ...NOTICE, kind }));
    act(() => fake.view(sub(1), needsBody(rows)));
    const plugins = ["/settings/plugins"];
    expect(kinds.map((kind) => linksIn(row(kind)))).toEqual([plugins, plugins, plugins, []]);
  });
});

describe("the addresses in what an agent asks", () => {
  const PAGE = `${window.location.origin}/tasks/LK-1`;
  const summary = `Merge ${PAGE}? See https://a.example/x.`;

  it("are links in an open question and an answered one, and in nothing else a row says", async () => {
    const { fake, sub, row, element, press } = screen();
    const detail = {
      command: `curl ${PAGE}`,
      cut: [],
      cwd: null,
      files: null,
      path: null,
      tool: "Bash",
      ...NO_MORE,
    };
    const others = [
      needRow("allow", { summary, detail, actions: ["allow", "deny"] }),
      needRow("mail", { summary, kind: "undeliverable", actions: ["dismiss"] }),
      needRow("notice", { ...NOTICE, summary, kind: "program_confirmed" }),
    ];
    const asked = [question("a", { summary }), question("b", { summary, kind: "question" })];
    act(() => fake.view(sub(1), needsBody([...asked, ...others], [], 2)));
    expect(["a", "b", "allow", "mail", "notice"].map((id) => linksIn(row(id)))).toEqual([
      ["/tasks/LK-1", "https://a.example/x"],
      ["/tasks/LK-1", "https://a.example/x"],
      [],
      [],
      [],
    ]);
    await press("Show closed");
    const closed = [question("c", { summary }), needRow("d", { summary })];
    act(() => fake.view(sub(2), needsBody([], closed)));
    expect(["c", "d"].map((id) => linksIn(closedIn(element, id)))).toEqual([
      ["/tasks/LK-1", "https://a.example/x"],
      [],
    ]);
  });

  it("are plain where the question is cut within one", () => {
    const { fake, sub, row } = screen();
    const asks = { summary: `See ${PAGE}` };
    const asked = [question("whole", asks), question("cut", { ...asks, summaryCut: true })];
    act(() => fake.view(sub(1), needsBody(asked)));
    expect(["whole", "cut"].map((id) => linksIn(row(id)))).toEqual([["/tasks/LK-1"], []]);
  });

  it("are links in the title and in the text below it, a path in the notebook among them", () => {
    const { fake, sub, row } = screen();
    const lines = `Merge ${PAGE}?\n\n- Why: /home/dev/notebook/projects/lark/plan.md\n- See ${PAGE}`;
    const body = needsBody([question("a", { summary: lines })]);
    act(() =>
      fake.view(sub(1), { ...body, fields: { ...body.fields, filesFolder: "/home/dev/notebook" } }),
    );
    const linked = ["h2 a", "ul a"].map((part) =>
      [...row("a").querySelectorAll(part)].map((a) => a.getAttribute("href")),
    );
    expect(linked).toEqual([["/tasks/LK-1"], ["/notebook/projects/lark/plan.md", "/tasks/LK-1"]]);
  });

  it("open their page by a press, which answers and dismisses nothing", () => {
    const { fake, sub, row } = screen();
    act(() => fake.view(sub(1), needsBody([question("a", { summary })])));
    act(() => row("a").querySelector("a")?.click());
    expect([window.location.pathname, posted(fake.sent)]).toEqual(["/tasks/LK-1", []]);
  });
});

describe("a question's reply", () => {
  it("shows its box from the start, named for its agent, and takes no focus", () => {
    const { fake, sub, row } = screen();
    const rows = [
      question("a", { agentLabel: "@lark-3" }),
      question("b", { kind: "question", agentLabel: null, agentId: null }),
      needRow("c", { kind: "failed", actions: ["reply", "dismiss"] }),
    ];
    act(() => fake.view(sub(1), needsBody(rows)));
    const labels = ["a", "b"].map((id) => fieldOf(row(id)).labels[0]?.textContent);
    expect([labels, row("c").querySelector("textarea"), document.activeElement]).toEqual([
      ["Your answer to agent @lark-3", "Your answer"],
      null,
      document.body,
    ]);
  });

  it("has one row of buttons under its box: Send first, then the terminal and Dismiss", () => {
    const { fake, sub, row } = screen();
    act(() => fake.view(sub(1), needsBody([question("a")])));
    const drawn = [...row("a").querySelectorAll("textarea, button")];
    expect(drawn[0]).toBe(fieldOf(row("a")));
    expect(drawn.slice(1).map((b) => b.textContent)).toEqual(["Send", "Open terminal", "Dismiss"]);
    expect(row("a").querySelectorAll(".need-actions")).toHaveLength(1);
  });

  it("leaves J and K to go from card to card past its box, and types them in it", () => {
    const { fake, sub, row } = screen();
    act(() => fake.view(sub(1), needsBody([question("a"), question("b"), approval("c")])));
    act(() => row("a").focus());
    const steps = [pressKey("j"), pressKey("j"), pressKey("k")];
    act(() => fieldOf(row("b")).focus());
    pressKey("j");
    expect([steps, document.activeElement === fieldOf(row("b"))]).toEqual([["b", "c", "b"], true]);
  });

  it("goes into its box by R, and back to its card by Escape with the words kept", () => {
    const { fake, sub, row } = screen();
    act(() => fake.view(sub(1), needsBody([question("a")])));
    act(() => row("a").focus());
    pressKey("r");
    const entered = document.activeElement === fieldOf(row("a"));
    typeInto(row("a"), "main");
    pressKey("Escape", { isComposing: true });
    const composing = document.activeElement === fieldOf(row("a"));
    pressKey("Escape");
    expect([entered, composing, document.activeElement === row("a")]).toEqual([true, true, true]);
    expect(fieldOf(row("a")).value).toBe("main");
  });

  it("keeps each question's words apart, over an update of the cards", () => {
    const { fake, sub, row } = screen();
    act(() => fake.view(sub(1), needsBody([question("a"), question("b")])));
    typeInto(row("a"), "main");
    typeInto(row("b"), "both");
    const update = [approval("new"), question("a", { summary: "Which one?" }), question("b")];
    act(() => fake.view(sub(1), needsBody(update)));
    expect(["a", "b"].map((id) => fieldOf(row(id)).value)).toEqual(["main", "both"]);
  });

  it("keeps the words as the person leaves the page and comes back", () => {
    const { fake, sub, row, render } = typing([question("a")], "main");
    render(null);
    render(createElement(NeedsYouScreen, { now: 0 }));
    act(() => fake.view(sub(2), needsBody([question("a")])));
    expect(fieldOf(row("a")).value).toBe("main");
  });

  it("shows words left on a page whose question closed meanwhile", () => {
    const { fake, sub, row, render } = typing([question("a")], "main");
    render(null);
    render(createElement(NeedsYouScreen, { now: 0 }));
    act(() => fake.view(sub(2), needsBody([])));
    expect([fieldOf(row("a")).value, row("a").textContent]).toEqual([
      "main",
      expect.stringContaining(CLOSED_ELSEWHERE),
    ]);
  });

  it("lets its card go as it is dismissed here, and has the words again once that is undone", async () => {
    const { fake, sub, row, press, element } = typing([question("a")], "main");
    await press("Dismiss");
    act(() => fake.view(sub(1), needsBody([])));
    const gone = element.querySelector("[data-need]");
    act(() => fake.view(sub(1), needsBody([question("a")])));
    expect([gone, fieldOf(row("a")).value]).toEqual([null, "main"]);
  });

  it("lets its card go as its answer lands, and focus go on to the next", async () => {
    const { fake, sub, row, element } = typing([question("a"), question("b")], "main");
    act(() => buttonIn(row("a"), "Send").focus());
    await act(async () => buttonIn(row("a"), "Send").click());
    act(() => fake.view(sub(1), needsBody([question("b")])));
    expect([
      posted(fake.sent),
      element.querySelector('[data-need="a"]'),
      document.activeElement === row("b"),
    ]).toEqual([[["/v1/attention/a/reply", { body: "main" }]], null, true]);
  });

  it("stays as it closes with its answer on the way, and keeps the words if that is refused", async () => {
    let refuse: (() => void) | undefined;
    const held = () =>
      new Promise((_, fail) => {
        refuse = () => fail(saysNo("That is closed."));
      });
    const { fake, sub, row, press } = typing([question("a")], "main", held);
    await press("Send");
    act(() => fake.view(sub(1), needsBody([])));
    const flying = [pendingIn(row("a")), row("a").textContent?.includes(CLOSED_ELSEWHERE)];
    await act(async () => refuse?.());
    expect([flying, fieldOf(row("a")).value]).toEqual([["Send", false], "main"]);
    expect(row("a").textContent).toContain(CLOSED_ELSEWHERE);
  });

  it("says it isn't known whether an answer arrived, where no word came back, until one does", async () => {
    const replies = [answered, () => Promise.reject(new Error("offline"))];
    const lost = (path: string) => replies.pop()?.(path);
    const { fake, sub, row, press, element } = typing([question("a")], "main", lost);
    await press("Send");
    act(() => fake.view(sub(1), needsBody([])));
    const doubt = row("a").querySelector(".need-over")?.textContent;
    const toast = refusals().join();
    await press("Try again", document);
    expect([doubt, toast]).toEqual([
      "This has closed, and it isn't known whether your answer arrived. Look in the agent's terminal before you send it again.",
      expect.stringMatching(
        /^It isn't known whether your answer reached agent @api\..*Try again sends the words you sent/,
      ),
    ]);
    expect(keysSent(fake.sent)).toEqual(["key-1", "key-1"]);
    act(() => row("a").focus());
    expect(element.querySelector('[data-need="a"]')).toBeNull();
  });

  it("stays under a person back in its box as their dismissal lands, and goes as they leave", async () => {
    let land: (() => void) | undefined;
    const slow = (path: string) =>
      new Promise((resolve) => {
        land = () => resolve(answered(path));
      });
    const { fake, sub, row, press, field, element } = typing([question("a")], "main", slow);
    await press("Dismiss");
    act(() => field.focus());
    await act(async () => land?.());
    act(() => fake.view(sub(1), needsBody([])));
    const said = row("a").querySelector(".need-over")?.textContent;
    const stayed = document.activeElement === field;
    pressKey("Escape");
    expect([said, stayed, element.querySelector("[data-need]")]).toEqual([
      "You dismissed this, so your words weren't sent. Copy them if you still need them.",
      true,
      null,
    ]);
  });

  it.each([
    ["takes focus", (button: HTMLElement) => button.focus()],
    ["takes no focus, as in some browsers", (_: HTMLElement, field: HTMLElement) => field.blur()],
  ])(
    "opens the terminal of a closed card with an empty box by a press that %s",
    async (_, move) => {
      const id = wireId("agent", 1);
      const { fake, sub, row, field } = typing([question("a", { agentId: id })], "");
      act(() => fake.view(sub(1), needsBody([])));
      const button = buttonIn(row("a"), "Open terminal");
      await point(button, "mouse", () => move(button, field));
      expect(window.location.pathname + window.location.hash).toContain(id);
    },
  );

  it("opens the terminal of a closed card with an empty box by a tap that takes focus once it lifts", async () => {
    const id = wireId("agent", 1);
    const { fake, sub, row, field } = typing([question("a", { agentId: id })], "");
    act(() => fake.view(sub(1), needsBody([])));
    await point(
      buttonIn(row("a"), "Open terminal"),
      "touch",
      () => {},
      () => field.blur(),
    );
    expect(window.location.pathname + window.location.hash).toContain(id);
  });

  it("keeps a closed card with an empty box as Tab goes from its box to its button", () => {
    const { fake, sub, row } = typing([question("a"), approval("b")], "");
    act(() => fake.view(sub(1), needsBody([approval("b")])));
    const button = buttonIn(row("a"), "Open terminal");
    act(() => button.focus());
    expect(document.activeElement).toBe(button);
    expect(row("a").contains(button)).toBe(true);
  });

  it("keeps no card for an empty box the person was in as they left the page", () => {
    const { fake, sub, element, render } = typing([question("a")], "");
    render(null);
    render(createElement(NeedsYouScreen, { now: 0 }));
    act(() => fake.view(sub(2), needsBody([])));
    expect(element.querySelector("[data-need]")).toBeNull();
  });

  it("lets a closed card with an empty box go once a press on it ends off its buttons", async () => {
    const { fake, sub, row, field, element } = typing([question("a")], "");
    act(() => fake.view(sub(1), needsBody([])));
    await point(row("a"), "mouse", () => field.blur());
    await act(() => new Promise((resolve) => setTimeout(resolve)));
    expect(element.querySelector("[data-need]")).toBeNull();
  });

  it("keeps focus on its card as it closes under a Dismiss, its agent taking no messages", () => {
    const { fake, sub, row } = typing([question("a")], "main");
    act(() => fake.view(sub(1), needsBody([question("a", { actions: ["dismiss"] })])));
    act(() => buttonIn(row("a"), "Dismiss").focus());
    act(() => fake.view(sub(1), needsBody([])));
    expect(document.activeElement).toBe(row("a"));
  });

  it("stays as its agent is called when it closes, not as when its words were begun", () => {
    const { fake, sub, row } = typing([question("a", { agentLabel: "api" })], "main");
    act(() => fake.view(sub(1), needsBody([question("a", { agentLabel: "@lark-3" })])));
    act(() => fake.view(sub(1), needsBody([])));
    expect(fieldOf(row("a")).labels[0]?.textContent).toBe("Your answer to agent @lark-3");
  });

  it("dismisses nothing by D on its Send", async () => {
    const { fake, row } = typing([question("a")], "main");
    act(() => buttonIn(row("a"), "Send").focus());
    await act(async () => void pressKey("d"));
    expect(posted(fake.sent)).toEqual([]);
  });

  it("says its answer was sent, to a person back in its box as it closes", async () => {
    const { fake, sub, row, press, field, element } = typing(
      [question("a"), approval("b")],
      "main",
    );
    await press("Send");
    act(() => fake.view(sub(1), needsBody([approval("b")])));
    await act(async () => void pressKey("a"));
    const said = row("a").querySelector(".need-over")?.textContent;
    const stayed = document.activeElement === field;
    pressKey("Escape");
    expect([said, stayed, element.querySelector('[data-need="a"]')]).toEqual([
      "Your reply was sent.",
      true,
      null,
    ]);
    expect(posted(fake.sent)).toHaveLength(1);
  });

  it("keeps the words to copy as its agent stops taking messages, and only offers to dismiss", () => {
    const { fake, sub, row, field } = typing([question("a")], "main");
    act(() => fake.view(sub(1), needsBody([question("a", { actions: ["dismiss"] })])));
    expect([
      field.value,
      document.activeElement === field,
      row("a").querySelector(".need-over")?.textContent,
      [...row("a").querySelectorAll("button")].map((b) => b.textContent),
    ]).toEqual([
      "main",
      true,
      "This agent takes no messages now, so your words can't be sent. Copy them if you still need them.",
      ["Copy", "Open terminal", "Dismiss"],
    ]);
  });

  it("sends nothing by a tap on a card that has just moved", async () => {
    const { fake, sub, row } = screen();
    act(() => fake.view(sub(1), needsBody([approval("a"), question("b")])));
    typeInto(row("b"), "main");
    act(() => fake.view(sub(1), needsBody([question("b")])));
    await point(buttonIn(row("b"), "Send"), "touch");
    expect(posted(fake.sent)).toEqual([]);
  });

  it.each([
    ["words in it", "y"],
    ["nothing in it yet", ""],
  ])("answers no other card by letters typed as its own closes, with %s", async (_, words) => {
    const { fake, sub, row, field } = typing([question("a"), approval("b")], words);
    act(() => fake.view(sub(1), needsBody([approval("b")])));
    for (const key of ["e", "s", ",", " ", "a", "d", "j", "d", "r", "a"]) {
      await act(async () => void pressKey(key));
    }
    expect([posted(fake.sent), document.activeElement === field]).toEqual([[], true]);
    expect(row("a").contains(field)).toBe(true);
  });

  it("answers no other card by an input method's keys as its own closes under them", async () => {
    const { fake, sub, field } = typing([question("a"), approval("b")], "");
    act(
      () => void field.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true })),
    );
    await act(async () => void pressKey("d", { isComposing: true }));
    act(() => fake.view(sub(1), needsBody([approval("b")])));
    await act(async () => void pressKey("a", { isComposing: true }));
    await act(async () => void pressKey("a", { keyCode: 229 }));
    act(() => void field.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })));
    for (const key of ["a", "d"]) await act(async () => void pressKey(key));
    expect([posted(fake.sent), document.activeElement === field]).toEqual([[], true]);
  });

  it("says its card closed elsewhere, and offers the words to copy or discard, not to send", async () => {
    const { fake, sub, row, press, host, element } = typing([question("a")], "main");
    act(() => fake.view(sub(1), needsBody([])));
    const said = row("a").querySelector(".need-over")?.textContent;
    const offered = [...row("a").querySelectorAll("button")].map((b) => b.textContent);
    await press("Copy");
    await press("Discard");
    expect([said, offered, host.copied]).toEqual([
      CLOSED_ELSEWHERE,
      ["Copy", "Open terminal", "Discard"],
      ["main"],
    ]);
    expect(element.querySelector("[data-need]")).toBeNull();
  });

  it("says the agent took its question back, and keeps the words written to it", () => {
    const { fake, sub, row } = typing([question("a")], "main");
    act(() => fake.view(sub(1), needsBody([], [], 1)));
    const closed = needRow("a", { closeText: "the agent took it back" });
    act(() => fake.view(sub(2), needsBody([], [closed], 1)));
    expect([row("a").querySelector(".need-over")?.textContent, fieldOf(row("a")).value]).toEqual([
      "This has closed (the agent took it back), so your words weren't sent. Copy them if you still need them.",
      "main",
    ]);
  });

  it("discards no words by a tap as their card closes under it", async () => {
    const { fake, sub, row } = typing([question("a")], "main");
    act(() => fake.view(sub(1), needsBody([])));
    await point(buttonIn(row("a"), "Discard"), "touch");
    expect(fieldOf(row("a")).value).toBe("main");
  });

  it("lets a closed card with an empty box go as focus leaves the box", () => {
    const { fake, sub, row, element } = typing([question("a"), approval("b")], "");
    act(() => fake.view(sub(1), needsBody([approval("b")])));
    const said = row("a").querySelector(".need-over")?.textContent;
    pressKey("Escape");
    expect([said, element.querySelector('[data-need="a"]')]).toEqual([
      "This was closed or answered elsewhere.",
      null,
    ]);
    expect(document.activeElement).toBe(row("b"));
  });

  it("still offers to send from a card that left a list too long to show whole", () => {
    const { fake, sub, row } = typing([question("a")], "main");
    act(() => fake.view(sub(1), needsBody([approval("b")], [], 0, 2)));
    expect(buttonIn(row("a"), "Send")).toBeDefined();
    expect(row("a").querySelector(".need-over")).toBeNull();
  });

  it("keeps its card's place as it closes among others", () => {
    const { fake, sub, row, element } = screen();
    act(() => fake.view(sub(1), needsBody([approval("a"), question("b"), approval("c")])));
    typeInto(row("b"), "main");
    act(() => fake.view(sub(1), needsBody([approval("a"), approval("c")])));
    const drawn = [...element.querySelectorAll<HTMLElement>("[data-need]")];
    expect(drawn.map((card) => card.dataset["need"])).toEqual(["a", "b", "c"]);
  });
});

/** A page whose approval "a" has `words` in its reason's box, each denial answered by `answer`. */
async function reasoning(words: string, answer?: (path: string) => unknown) {
  const page = screen(answer);
  act(() => page.fake.view(page.sub(1), needsBody([approval("a"), question("b")])));
  await page.press("Deny with a reason", page.row("a"));
  if (words !== "") typeInto(page.row("a"), words);
  const close = () => act(() => page.fake.view(page.sub(1), needsBody([question("b")])));
  return { ...page, close };
}
/** A denial's answer, saying whether the agent was given its reason, or nothing of it. */
const told = (reasonGiven?: boolean) => () => ({
  eventIds: [1],
  ...(reasonGiven !== undefined && { reasonGiven }),
});
/** What the buttons of `row` say, in their order. */
const buttonsOf = (row: Element) =>
  [...row.querySelectorAll("button")].map((button) => button.textContent);

/** The screen with `rows` open, and what is picked in a row's card. */
function choosing(rows: Parameters<typeof needsBody>[0], answer?: (path: string) => unknown) {
  const page = screen(answer);
  act(() => page.fake.view(page.sub(1), needsBody(rows)));
  const inputs = (id: string) => [...page.row(id).querySelectorAll("input")];
  return {
    ...page,
    inputs,
    focus: (id: string) => act(() => page.row(id).focus()),
    picked: (id: string) => inputs(id).map(({ checked }) => checked),
    sends: (id: string) => buttonIn(page.row(id), "Send"),
  };
}

const option = (label: string) => ({ label, why: null, recommended: false });
const ask = (asked: string | null, labels: readonly string[], more = {}) => ({
  question: asked,
  options: labels.map(option),
  many: false,
  ...more,
});
const asked = (id: string, asks: ReturnType<typeof ask>[], more = {}) =>
  question(id, {
    kind: "question",
    actions: ["reply"],
    summary: "Tabs? / Where?",
    asks,
    ...more,
  });
const THREE = [
  ask("Tabs?", ["Yes", "No"]),
  ask("Where?", ["Code", "Docs"], { many: true }),
  ask("Whose name?", []),
];
const groups = (row: Element) => [...row.querySelectorAll('[role="group"][data-question]')];
const boxes = (row: Element) => [...row.querySelectorAll("textarea")];
const part = (row: Element, at: number) => row.querySelector(`[data-question="${at}"]`) ?? row;
const left = (row: Element) => row.querySelector(".need-left[role=status]")?.textContent;

describe("what a harness asks", () => {
  it("is drawn as a question each, with its answers and a box, and not as one line", () => {
    const { row } = choosing([asked("a", THREE)]);
    expect(groups(row("a")).map((one) => one.getAttribute("aria-label"))).toEqual([
      "Tabs?",
      "Where?",
      "Whose name?",
    ]);
    const headings = [...row("a").querySelectorAll("h2")].map((one) => one.textContent);
    expect([headings, boxes(row("a")).length]).toEqual([["Tabs?", "Where?", "Whose name?"], 3]);
  });

  it("is sent as one once each has an answer, with the answers apart", async () => {
    const { fake, row, inputs, sends } = choosing([asked("a", THREE)]);
    await act(async () => inputs("a")[1]?.click());
    await act(async () => inputs("a")[3]?.click());
    await act(async () => inputs("a")[2]?.click());
    typeInto(part(row("a"), 1), "not the old ones");
    const early = [sends("a").disabled, left(row("a"))];
    typeInto(part(row("a"), 2), "Ada's");
    const ready = left(row("a"));
    await act(async () => sends("a").click());
    const body = "Tabs?\nNo\n\nWhere?\nCode\nDocs\n\nnot the old ones\n\nWhose name?\nAda's";
    const answers = [
      { picks: ["No"] },
      { picks: ["Code", "Docs"], words: "not the old ones" },
      { picks: [], words: "Ada's" },
    ];
    expect([early, ready, posted(fake.sent)]).toEqual([
      [true, "1 of 3 has no answer yet"],
      "",
      [["/v1/attention/a/reply", { body, answers }]],
    ]);
  });

  it("takes its numbers one question after the other, and goes on to Send after the last", async () => {
    const asks = [ask("Tabs?", ["Yes", "No"]), ask("Now?", ["Now", "Later"])];
    const { row, inputs, focus, picked, sends } = choosing([asked("a", asks)]);
    focus("a");
    await act(async () => void pressKey("2"));
    const onSecond = groups(row("a"))[1]?.contains(document.activeElement);
    await act(async () => void pressKey("1"));
    const onSend = document.activeElement === sends("a");
    act(() => inputs("a")[0]?.focus());
    await act(async () => void pressKey("1"));
    expect([onSecond, onSend, picked("a")]).toEqual([true, true, [true, false, true, false]]);
  });

  it("keeps a number in a question that takes several answers", async () => {
    const asks = [ask("Where?", ["Code", "Docs"], { many: true }), ask("Now?", ["Now", "Later"])];
    const { focus, picked } = choosing([asked("a", asks)]);
    focus("a");
    await act(async () => void pressKey("2"));
    await act(async () => void pressKey("1"));
    expect(picked("a")).toEqual([true, true, false, false]);
  });

  it("has no box where only what it offers is taken", async () => {
    const asks = [ask(null, ["Yes", "No"], { picksOnly: true })];
    const { fake, row, focus, sends } = choosing([asked("a", asks)]);
    focus("a");
    await act(async () => void pressKey("1"));
    await act(async () => sends("a").click());
    expect([boxes(row("a")).length, posted(fake.sent)]).toEqual([
      0,
      [["/v1/attention/a/reply", { body: "Yes", answers: [{ picks: ["Yes"] }] }]],
    ]);
  });

  it("shows its answers to read, and the way to the terminal, where only that takes one", () => {
    const only = { actions: [], answersInTerminal: true };
    const { row, inputs, focus } = choosing([asked("a", [ask(null, ["Yes", "No"])], only)]);
    focus("a");
    pressKey("1");
    const shown = [...row("a").querySelectorAll(".need-choices li")].map((one) => one.textContent);
    const note = row("a").querySelector(".need-note")?.textContent;
    expect([shown, inputs("a").length, boxes(row("a")).length, note]).toEqual([
      ["Yes", "No"],
      0,
      0,
      "Answer it in the agent's terminal.",
    ]);
  });
});

describe("the answers a question offers", () => {
  const YES = { label: "Yes", why: "it is ready", recommended: true };
  const NO = { label: "Not yet", why: null, recommended: false };
  const offering = (id: string) =>
    question(id, { asks: [{ question: null, options: [YES, NO], many: false }] });

  it("are sent by Send alone, one picked with the words beside it, as one message", async () => {
    const { fake, row, inputs, picked, sends } = choosing([offering("a")]);
    const before = [picked("a"), sends("a").disabled];
    await act(async () => inputs("a")[1]?.click());
    const after = [picked("a"), sends("a").disabled, posted(fake.sent)];
    typeInto(row("a"), "Ask me on Monday.");
    await act(async () => sends("a").click());
    expect([before, after, posted(fake.sent)]).toEqual([
      [[false, false], true],
      [[false, true], false, []],
      [["/v1/attention/a/reply", { body: "Not yet\n\nAsk me on Monday." }]],
    ]);
  });

  it("are picked by their number, which goes on to Send and answers nothing by itself", async () => {
    const { fake, focus, picked, sends } = choosing([offering("a")]);
    focus("a");
    for (const key of ["3", "2", "1", "2"]) await act(async () => void pressKey(key));
    const onSend = document.activeElement === sends("a");
    pressKey("1", { repeat: true });
    expect([picked("a"), onSend, posted(fake.sent)]).toEqual([[false, true], true, []]);
  });

  it("leave a number typed in the box beside them a word, and one on another card nothing", () => {
    const { row, focus, picked } = choosing([offering("a"), question("b")]);
    act(() => fieldOf(row("a")).focus());
    pressKey("1");
    focus("b");
    pressKey("1");
    expect([picked("a"), document.activeElement === row("b")]).toEqual([[false, false], true]);
  });

  it("keep the arrows to themselves, and leave J to go from card to card", () => {
    const { row, inputs } = choosing([offering("a"), question("b")]);
    act(() => inputs("a")[0]?.focus());
    pressKey("ArrowDown");
    const stayed = document.activeElement === inputs("a")[0];
    pressKey("j");
    expect([stayed, document.activeElement === row("b")]).toEqual([true, true]);
  });

  it("take no tap or number meant for the card that was there before", async () => {
    const { fake, sub, inputs, focus, picked } = choosing([approval("a"), offering("b")]);
    focus("a");
    act(() => fake.view(sub(1), needsBody([offering("b")])));
    await act(async () => inputs("b")[0]?.click());
    pressKey("1");
    expect(picked("b")).toEqual([false, false]);
  });

  it("stay picked as the person leaves the page and comes back", () => {
    const { fake, sub, focus, picked, render } = choosing([offering("a")]);
    focus("a");
    pressKey("2");
    render(null);
    render(createElement(NeedsYouScreen, { now: 0 }));
    act(() => fake.view(sub(2), needsBody([offering("a")])));
    expect(picked("a")).toEqual([false, true]);
  });

  it("say that what was picked wasn't sent, as the question closes elsewhere", async () => {
    const { fake, sub, row, focus, picked, inputs, press, host } = choosing([offering("a")]);
    focus("a");
    pressKey("1");
    act(() => fake.view(sub(1), needsBody([])));
    const said = row("a").querySelector(".need-over")?.textContent;
    await press("Copy");
    expect([said, picked("a"), inputs("a").map((i) => i.disabled), host.copied]).toEqual([
      "This was closed or answered elsewhere, so your answer wasn't sent. Copy it if you still need it.",
      [true, false],
      [true, true],
      ["Yes"],
    ]);
  });

  it("let their card go as the answer lands", async () => {
    const { fake, sub, focus, sends, element } = choosing([offering("a")]);
    focus("a");
    pressKey("1");
    await act(async () => sends("a").click());
    act(() => fake.view(sub(1), needsBody([])));
    expect([posted(fake.sent), element.querySelector("[data-need]")]).toEqual([
      [["/v1/attention/a/reply", { body: "Yes" }]],
      null,
    ]);
  });
});

/** A reply of `words` alone, as it is posted. */
const body = (words: string) => ({ body: words });

describe("Enter with Ctrl", () => {
  const CTRL = { ctrlKey: true };
  const sendBy = (held: KeyboardEventInit = {}) =>
    act(async () => void pressKey("Enter", { ...CTRL, ...held }));

  it("sends what is written, from its box, and Enter alone doesn't", async () => {
    const { fake, row } = choosing([question("a")]);
    typeInto(row("a"), "Go on.");
    act(() => fieldOf(row("a")).focus());
    await act(async () => void pressKey("Enter"));
    const before = posted(fake.sent);
    await sendBy();
    expect([before, posted(fake.sent)]).toEqual([[], [["/v1/attention/a/reply", body("Go on.")]]]);
  });

  it("sends an answer picked, from the answer, from the card and from Send", async () => {
    const ids = ["a", "b", "c"];
    const offers = { asks: [ask(null, ["Yes", "No"])] };
    const { fake, row, inputs, sends } = choosing(ids.map((id) => question(id, offers)));
    for (const id of ids) await act(async () => inputs(id)[0]?.click());
    for (const from of [inputs("a")[0], row("b"), sends("c")]) {
      act(() => from?.focus());
      await sendBy();
    }
    expect(posted(fake.sent)).toEqual(ids.map((id) => [`/v1/attention/${id}/reply`, body("Yes")]));
  });

  it("does nothing until each of several questions has an answer", async () => {
    const asks = [ask("Tabs?", ["Yes", "No"]), ask("Now?", ["Now", "Later"])];
    const { fake, inputs } = choosing([asked("a", asks)]);
    await act(async () => inputs("a")[0]?.click());
    act(() => inputs("a")[0]?.focus());
    await sendBy();
    const early = posted(fake.sent).length;
    await act(async () => inputs("a")[2]?.click());
    await sendBy();
    expect([early, posted(fake.sent).length]).toEqual([0, 1]);
  });

  it("presses no Allow, Deny or Dismiss, from the card or from the button itself", async () => {
    const { fake, row } = choosing([approval("a"), question("b")]);
    typeInto(row("b"), "Go on.");
    const from = [
      row("a"),
      buttonIn(row("a"), "Allow"),
      buttonIn(row("a"), "Deny"),
      buttonIn(row("b"), "Dismiss"),
    ];
    for (const one of from) {
      act(() => one.focus());
      await sendBy();
      const up = new KeyboardEvent("keyup", { key: "Enter", bubbles: true, ...CTRL });
      await act(async () => void document.activeElement?.dispatchEvent(up));
    }
    expect(posted(fake.sent)).toEqual([]);
  });

  it("sends once by two quick presses, also where the next card has words of its own", async () => {
    const rows = [question("a"), question("b")];
    const { fake, sub, row } = choosing(rows);
    typeInto(row("b"), "Not yet read.");
    typeInto(row("a"), "Go on.");
    act(() => row("a").focus());
    await sendBy();
    await sendBy();
    act(() => fake.view(sub(1), needsBody(rows.slice(1))));
    await act(async () => void pressKey("Control", CTRL));
    await sendBy();
    expect([document.activeElement === row("b"), posted(fake.sent)]).toEqual([
      true,
      [["/v1/attention/a/reply", body("Go on.")]],
    ]);
  });

  it("opens no terminal as Enter is held on after it, with the next card in focus", async () => {
    const { focus } = choosing([question("a")]);
    focus("a");
    const before = window.location.pathname;
    pressKey("Enter", { repeat: true });
    const held = window.location.pathname;
    pressKey("Enter");
    expect([held === before, window.location.pathname === before]).toEqual([true, false]);
  });

  it("denies with the reason written from its box alone, and not without one", async () => {
    const { fake, row } = await reasoning("");
    act(() => fieldOf(row("a")).focus());
    await sendBy();
    typeInto(row("a"), "Not on main.");
    for (const from of [row("a"), buttonIn(row("a"), "Deny")]) {
      act(() => from.focus());
      await sendBy();
    }
    const before = posted(fake.sent);
    act(() => fieldOf(row("a")).focus());
    await sendBy();
    expect([before, posted(fake.sent)]).toEqual([
      [],
      [["/v1/attention/a/answer", { decision: "deny", reason: "Not on main." }]],
    ]);
  });
});

describe("a denial's reason", () => {
  it("has a box of its own beside Deny, which stays one press", async () => {
    const { fake, sub, row, press } = screen();
    act(() => fake.view(sub(1), needsBody([approval("a")])));
    const before = buttonsOf(row("a"));
    await press("Deny with a reason");
    const box = fieldOf(row("a"));
    const [during, focused, blank] = [
      buttonsOf(row("a")),
      document.activeElement === box,
      buttonIn(row("a"), "Deny").disabled,
    ];
    await press("Cancel");
    expect([before, during, focused, blank, buttonsOf(row("a")), posted(fake.sent)]).toEqual([
      ["Allow", "Deny", "Deny with a reason", "Open terminal"],
      ["Deny", "Cancel", "Open terminal"],
      true,
      true,
      ["Allow", "Deny", "Deny with a reason", "Open terminal"],
      [],
    ]);
  });

  it("goes with the denial, and its card goes once the agent has it", async () => {
    const { fake, element, close, press, row } = await reasoning("Not on main.", told(true));
    act(() => buttonIn(row("a"), "Deny").focus());
    await press("Deny");
    close();
    expect([posted(fake.sent), element.querySelector('[data-need="a"]')]).toEqual([
      [["/v1/attention/a/answer", { decision: "deny", reason: "Not on main." }]],
      null,
    ]);
  });

  it.each([
    [false, "Denied. The agent may not have got your reason. Copy it if you still need it."],
    [
      undefined,
      "Denied. It isn't known whether the agent got your reason. Copy it if you still need it.",
    ],
  ])(
    "stays on its card, with the words, where the answer says it was given: %s",
    async (given, says) => {
      let answer: (() => void) | undefined;
      const held = () =>
        new Promise((done) => {
          answer = () => done(told(given)());
        });
      const { close, press, row } = await reasoning("Not on main.", held);
      await press("Deny");
      // The daemon shows the item closed before its answer to the denial arrives.
      close();
      const flying = [pendingIn(row("a")), row("a").querySelector(".need-over")];
      await act(async () => answer?.());
      expect([
        flying,
        fieldOf(row("a")).value,
        row("a").querySelector(".need-over")?.textContent,
        buttonsOf(row("a")),
      ]).toEqual([["Deny", null], "Not on main.", says, ["Copy", "Open terminal", "Discard"]]);
    },
  );

  it("says what came of it after a try again, where no word came back of the first", async () => {
    const answers = [() => Promise.reject(new Error("offline")), told(false)];
    const { fake, close, press, row } = await reasoning("Not on main.", () => answers.shift()?.());
    await press("Deny");
    close();
    const doubt = [refusals()[0], row("a").querySelector(".need-over")?.textContent];
    await press("Try again", toastRegion());
    const [first, second] = keysSent(fake.sent);
    expect([doubt, first === second, row("a").querySelector(".need-over")?.textContent]).toEqual([
      [
        "It isn't known whether your denial reached agent @api. Try again sends the words you sent, not any written since.",
        "This has closed, and it isn't known whether your answer arrived. Look in the agent's terminal before you send it again.",
      ],
      true,
      "Denied. The agent may not have got your reason. Copy it if you still need it.",
    ]);
  });

  it("isn't lost to an A or D pressed on its card", async () => {
    const { fake, row } = await reasoning("Not on main.");
    act(() => row("a").focus());
    pressKey("a");
    pressKey("d");
    expect([posted(fake.sent), fieldOf(row("a")).value]).toEqual([[], "Not on main."]);
  });

  it("can't be sent once the request waits in the terminal alone, and stays to be copied", async () => {
    const { fake, sub, row } = await reasoning("Not on main.");
    act(() =>
      fake.view(sub(1), needsBody([needRow("a", { actions: [], answersInTerminal: true })])),
    );
    expect([row("a").querySelector(".need-over")?.textContent, fieldOf(row("a")).value]).toEqual([
      "This request can't be answered here now, so your reason can't be sent. Copy it if you still need it.",
      "Not on main.",
    ]);
  });
});

describe("failureOf", () => {
  it("words a refusal in the daemon's words, and anything else as a plain failure", () => {
    const refusal = Object.assign(new Error("x"), { problem: { message: "The agent ended." } });
    expect([failureOf(refusal), failureOf(new Error("boom")), failureOf("nope")]).toEqual([
      "The agent ended.",
      "That didn't go through.",
      "That didn't go through.",
    ]);
  });
});

describe("a question about a page", () => {
  it("has the page's decisions and the way there in place of a box", () => {
    const { card, text } = pageScreen(4, [1, 2]);
    expect(text(".need-page-count")).toEqual(["2 of 4 answered"]);
    expect(text(".need-page li")).toEqual([
      "Question 1?",
      "Question 2?",
      "3.Question 3?",
      "4.Question 4?",
    ]);
    expect([
      card().querySelectorAll('.need-page [aria-label="Answered"]').length,
      text("button"),
    ]).toEqual([2, expect.arrayContaining(["Open the page", "Reply", "Open terminal", "Dismiss"])]);
    expect(card().querySelector("textarea")).toBeNull();
  });

  it("has the first four that are open of more, and how many there are besides", () => {
    const { text } = pageScreen(7, [1]);
    expect(text(".need-page-count")).toEqual(["1 of 7 answered"]);
    expect(text(".need-page li").at(0)).toBe("2.Question 2?");
    expect(text(".need-page .need-more")).toEqual(["and 2 more"]);
  });

  it("opens the page, with its answers beside it", async () => {
    const { fake, press, text } = pageScreen(2);
    fake.stores.pageLayout.showAnswers(false);
    expect(text(".need-page-count")).toEqual(["2 decisions on the page"]);
    await press("Open the page");
    expect([window.location.pathname, fake.stores.pageLayout.current().answers]).toEqual([
      "/notebook/tasks/LK-1/a%20page.html",
      true,
    ]);
  });

  it("says how many answers were given in this browser and not sent", () => {
    const { fake, text } = pageScreen(2);
    const place = "tasks/LK-1/a page.html";
    act(() => {
      fake.stores.pageAnswers.give(place, "Question 1?", { pick: "Yes", shown: "s" });
      fake.stores.pageAnswers.give(place, "Question 2?", { words: " ", shown: "s" });
    });
    expect(text(".need-page-unsent")).toEqual(["1 picked here, not sent yet"]);
  });

  it("takes an answer to all of it in the person's own words", async () => {
    const { fake, card, press, text } = pageScreen(2);
    await press("Reply");
    expect([document.activeElement === fieldOf(card()), text("button")]).toEqual([
      true,
      expect.arrayContaining(["Send", "Cancel", "Open the page", "Open terminal", "Dismiss"]),
    ]);
    typeInto(card(), "All as you recommend");
    await press("Send");
    expect(posted(fake.sent)).toEqual([
      [`/v1/attention/${ABOUT}/reply`, { body: "All as you recommend" }],
    ]);
  });
});
