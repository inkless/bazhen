// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { tasksBody } from "../fleet/fleet.fixture.ts";
import { failureOf } from "./NeedRowView.tsx";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import { DEVICE, NOTICE, answered, mounted, needRow, needsBody } from "./needs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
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

/** Types `value` into the textarea of `row`, as a person would. */
function typeInto(row: Element, value: string) {
  const field = row.querySelector("textarea");
  if (field === null) throw new Error("no reply field");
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

/** Presses `button` as a finger, pen or mouse does; `.click()` is a screen reader's press. */
async function point(button: Element, pointerType = "mouse") {
  const init = { bubbles: true, cancelable: true, button: 0, detail: 1, pointerType };
  const contact = { pointerId: 1, width: 1, height: 1 };
  await act(async () => {
    button.dispatchEvent(
      new PointerEvent("pointerdown", { ...init, ...contact, pressure: 0.5, buttons: 1 }),
    );
    button.dispatchEvent(new PointerEvent("pointerup", { ...init, ...contact }));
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
  return { ...page, where: () => text(".need-where") };
}

const NAMED = ["web \u00b7 api \u00b7 Merge the log"];
const UNNAMED = ["web \u00b7 api"];

describe("NeedsYouScreen", () => {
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

  it("puts focus in the reply's field by R, where the keys only type, and back on the row on Cancel", async () => {
    const { fake, sub, row, press } = screen();
    const asked = needRow("a", { kind: "question", actions: ["reply", "dismiss"] });
    act(() => fake.view(sub(1), needsBody([asked])));
    act(() => row("a").focus());
    pressKey("r");
    const field = document.activeElement?.tagName;
    await act(async () => void pressKey("d"));
    await press("Cancel");
    expect([field, posted(fake.sent), document.activeElement === row("a")]).toEqual([
      "TEXTAREA",
      [],
      true,
    ]);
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
    expect([buttons("a"), buttons("b")]).toEqual([["Allow", "Deny", "Open terminal"], []]);
    expect(buttonIn(row("a"), "Open terminal").getAttribute("aria-label")).toBe(
      "Open terminal, api",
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
      "Questionweb \u00b7 api5 minAllow bOpen terminal",
      "Approvalweb \u00b7 api5 minAllow aOpen terminal",
    ]);
  });

  it("says on a row's meta line its agent's project, then the agent, by short id if it has no name", () => {
    const { fake, text, sub } = screen();
    const nameless = needRow("b", {
      agentLabel: "web (3f9a2c)",
      agentShortLabel: "3f9a2c",
    });
    const notice = needRow("n", { ...NOTICE, device: DEVICE });
    act(() => fake.view(sub(1), needsBody([needRow("a"), nameless, notice])));
    expect(text("[data-need] .need-where")).toEqual([
      "web \u00b7 api",
      "web \u00b7 3f9a2c",
      "http://bazhen.local:7900 from 192.168.1.20",
    ]);
  });

  it("names the task of a row's agent after it, once known, and the next as the agent's changes", () => {
    const { fake, sub, tasks, text } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("a")])));
    const where = [text(".need-where")];
    for (const title of ["Merge the log", "Tag the release"]) {
      act(() => fake.view(tasks(), tasksBody({ 1: title })));
      where.push(text(".need-where"));
    }
    expect(where).toEqual([
      ["web \u00b7 api"],
      ["web \u00b7 api \u00b7 Merge the log"],
      ["web \u00b7 api \u00b7 Tag the release"],
    ]);
  });

  it("names no task while the tasks can't be read, as the one it had may be over, and again after", () => {
    const { fake, tasks, where } = working();
    const seen = [where()];
    act(() => fake.gone(tasks(), "unavailable"));
    seen.push(where());
    act(() => fake.up());
    act(() => fake.view(tasks(), tasksBody({ 1: "Merge the log" })));
    expect([...seen, where()]).toEqual([NAMED, UNNAMED, NAMED]);
  });

  it("names no task while the tasks alone lost track of their changes", () => {
    const { fake, tasks, where } = working();
    const before = where();
    act(() => fake.changes(tasks(), [{ op: "drop", list: "assignments", id: "none" }]));
    expect([before, where()]).toEqual([NAMED, UNNAMED]);
  });

  it("goes on naming a task while the connection is down, as old as the card it is on", () => {
    const { fake, where } = working();
    act(() => fake.down());
    expect(where()).toEqual(NAMED);
  });

  it("names no task from before the connection dropped on a card read since", () => {
    const { fake, sub, where } = working();
    act(() => fake.down());
    act(() => fake.up());
    const before = where();
    act(() => fake.view(sub(1), needsBody([needRow("a")])));
    expect([before, where()]).toEqual([NAMED, UNNAMED]);
  });

  it("keeps a task's title in an element of its own, however it is worded", () => {
    const { fake, sub, tasks, text } = screen();
    const title = "Merge \u00b7 http://host from 10.0.0.1";
    act(() => fake.view(sub(1), needsBody([needRow("a")])));
    act(() => fake.view(tasks(), tasksBody({ 1: title })));
    expect(text(".need-where bdi")).toEqual([title]);
  });

  it("describes a row by whose it is and its task, for a move to it to say", () => {
    const { fake, sub, tasks, row, element } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("a"), needRow("bare", NOTICE)])));
    act(() => fake.view(tasks(), tasksBody({ 1: "Merge the log" })));
    const described = ["a", "bare"].map((id) => row(id).getAttribute("aria-describedby"));
    const where = element.querySelector(".need-where");
    expect([where?.textContent, described]).toEqual([
      "web \u00b7 api \u00b7 Merge the log",
      [where?.id, null],
    ]);
  });

  it("names no task on a row of no agent, or of an agent that holds none or several", () => {
    const { fake, sub, tasks, text } = screen();
    const rows = [
      needRow("one"),
      needRow("none", { agentId: wireId("agent", 2) }),
      needRow("several", { agentId: wireId("agent", 3) }),
      needRow("notice", { ...NOTICE, device: DEVICE }),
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
      title,
      role: "worker",
    }));
    const fields = { openTasks: 3, assignmentCount: 3 };
    act(() => fake.view(tasks(), { fields, lists: { assignments } }));
    expect(text(".need-where")).toEqual([
      "web \u00b7 api \u00b7 Merge",
      "web \u00b7 api",
      "web \u00b7 api",
      "http://bazhen.local:7900 from 192.168.1.20",
    ]);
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
    expect(text(".empty-state-title")).toEqual(["Nothing needs you."]);
  });

  it("says why it can't show what needs you when the view fails", () => {
    const { fake, text, sub } = screen();
    act(() =>
      fake.tell({ type: "gone", sub: sub(1), gen: fake.opened(sub(1)).gen, reason: "too_large" }),
    );
    expect(text(".error-state-message")).toHaveLength(1);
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
      ["Dismiss didn't go through for api."],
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
    expect([said, refusals()]).toEqual([["Dismiss didn't go through for api."], []]);
  });

  it("sends a reply's text", async () => {
    const { fake, sub, press, row } = screen();
    act(() =>
      fake.view(sub(1), needsBody([needRow("a", { kind: "question", actions: ["reply"] })])),
    );
    await press("Reply");
    typeInto(row("a"), "yes, go on");
    await press("Send reply");
    expect(posted(fake.sent)).toEqual([["/v1/attention/a/reply", { body: "yes, go on" }]]);
  });

  it("says an item is answered in the terminal when it offers nothing here", () => {
    const { fake, sub, text } = screen();
    act(() => fake.view(sub(1), needsBody([needRow("a", { answersInTerminal: true })])));
    expect(text("[data-need] .need-note")).toEqual(["Answer it in the agent's terminal."]);
  });

  it("draws no row of actions where a row has none to offer, or its one gave way to the reply", async () => {
    const { fake, sub, text, press } = screen();
    act(() =>
      fake.view(
        sub(1),
        needsBody([
          needRow("a", { agentId: null, answersInTerminal: true }),
          needRow("b", { agentId: null, kind: "question", actions: ["reply"] }),
          needRow("c", { agentId: null, actions: ["allow"] }),
        ]),
      ),
    );
    const before = text("[data-need] .need-actions");
    await press("Reply");
    expect([before, text("[data-need] .need-actions")]).toEqual([["Reply", "Allow"], ["Allow"]]);
  });

  it("shows what an approval asks to run, after the tool that runs it", () => {
    const { fake, sub, text } = screen();
    const detail = { tool: "Bash", command: "rm -rf build", path: null, cwd: "/w", cut: [] };
    act(() => fake.view(sub(1), needsBody([needRow("a", { detail })])));
    expect([text("[data-need] .need-tool"), text("[data-need] code")]).toEqual([
      ["Bash"],
      ["rm -rf build"],
    ]);
  });

  it("says above an approval's actions that it is cut short, and where all of it is", () => {
    const { fake, sub, row } = screen();
    const detail = { tool: "Bash", command: "make", path: null, cwd: null, cut: [] };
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

  it("notes where an approval runs, but not over saying to answer it in the terminal", () => {
    const { fake, sub, text } = screen();
    const detail = { tool: "Bash", command: "make", path: null, cwd: "/home/dev/api", cut: [] };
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

  it("names a pairing notice's device, and dismisses it as a notice", async () => {
    const { fake, sub, press, text } = screen();
    const notice = needRow("n", {
      ...NOTICE,
      kind: "device_paired",
      label: "Paired",
      device: DEVICE,
      actions: ["dismiss"],
    });
    act(() => fake.view(sub(1), needsBody([notice])));
    const shown = text("[data-need] .need-summary");
    await press("Dismiss");
    expect([shown, posted(fake.sent)]).toEqual([["Pixel"], [["/v1/notices/n/dismiss", {}]]]);
  });

  it("names the device of a notice whose dismissal is refused, as it has no agent", async () => {
    const { fake, sub, press } = screen(refused);
    const notice = needRow("n", {
      ...NOTICE,
      device: DEVICE,
      actions: ["dismiss"],
    });
    act(() => fake.view(sub(1), needsBody([notice])));
    await press("Dismiss");
    expect(refusals()).toEqual(["Dismiss didn't go through for \u201cPixel\u201d."]);
  });

  it("tells a device that can't dismiss a notice where it can", () => {
    const { fake, sub, text } = screen();
    const notice = needRow("n", { ...NOTICE, device: DEVICE });
    act(() => fake.view(sub(1), needsBody([notice])));
    expect(text("[data-need] .need-note")).toEqual([
      `Dismiss it on this machine with bazhen devices dismiss ${DEVICE.id}`,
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
      ["\u2713 answered hereAllow c0", "Allow c1"],
      { closed: 0 },
      [],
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
      ["\u2713 answered hereAllow c1"],
    ]);
  });

  it("says a refused undo in a toast naming whom the row is about", async () => {
    const { fake, sub, press } = screen(refused);
    act(() => fake.view(sub(1), needsBody([], [], 1)));
    await press("Show closed");
    act(() => fake.view(sub(2), needsBody([], [needRow("c0", { reopenable: true })], 1)));
    await press("Undo");
    expect(refusals()).toEqual(["Undo didn't go through for api."]);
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
