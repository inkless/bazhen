// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { failureOf } from "./NeedRowView.tsx";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import { DEVICE, answered, mounted, needRow, needsBody } from "./needs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** The screen over a fake client and host; `open` is the first view it asked for. */
function screen(answer?: (path: string) => unknown) {
  const page = mount(answer);
  page.render(createElement(NeedsYouScreen, { now: Date.parse("2026-12-20T10:05:00Z") }));
  const sub = (n: number) => page.fake.opened(n).sub;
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
    const found = page.element.querySelector(`[data-need="${id}"]`);
    if (found === null) throw new Error(`no row ${id}`);
    return found;
  };
  return { ...page, sub, text, press, row };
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

/** The keys the actions were posted under. */
const keysOf = (sent: ReturnType<typeof screen>["fake"]["sent"]) =>
  sent.flatMap((s) => (s.type === "act" ? [s.key] : []));

/** The args of each view opened. */
const opensOf = (sent: ReturnType<typeof screen>["fake"]["sent"]) =>
  sent.flatMap((s) => (s.type === "open" ? [s.args] : []));

/** The actions posted, as path and body. */
const posted = (sent: ReturnType<typeof screen>["fake"]["sent"]) =>
  sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));

const refused = () => ({ refused: true });

describe("NeedsYouScreen", () => {
  it("draws each open row in the daemon's order, with its kind, agent, summary and wait", () => {
    const { fake, text, sub } = screen();
    act(() =>
      fake.view(
        sub(1),
        needsBody([needRow("b", { label: "Question", tone: "caution" }), needRow("a")]),
      ),
    );
    expect(text("[data-need]")).toEqual(["QuestionapiAllow b5 min", "ApprovalapiAllow a5 min"]);
  });

  it("says nothing needs you when nothing is open", () => {
    const { fake, text, sub } = screen();
    act(() => fake.view(sub(1), needsBody([])));
    expect(text(".empty-state-title")).toEqual(["Nothing needs you."]);
  });

  it("says why it can't show what needs you when the view fails", () => {
    const { fake, text, sub } = screen();
    act(() =>
      fake.tell({ type: "gone", sub: sub(1), gen: fake.opened(1).gen, reason: "too_large" }),
    );
    expect(text(".error-state-message")).toHaveLength(1);
  });

  it("offers exactly the actions the daemon lists for a row", () => {
    const { fake, text, sub } = screen();
    act(() =>
      fake.view(
        sub(1),
        needsBody([
          needRow("a", { actions: ["allow", "deny"] }),
          needRow("b", { kind: "undeliverable", actions: ["reply", "resend", "dismiss"] }),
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

  it("shows what an approval asks to run", () => {
    const { fake, sub, text } = screen();
    const detail = { tool: "Bash", command: "rm -rf build", path: null, cwd: "/w", cut: [] };
    act(() => fake.view(sub(1), needsBody([needRow("a", { detail })])));
    expect(text("[data-need] code")).toEqual(["rm -rf build"]);
  });

  it("names a pairing notice's device, and dismisses it as a notice", async () => {
    const { fake, sub, press, text } = screen();
    const notice = needRow("n", {
      source: "notice",
      kind: "device_paired",
      label: "Paired",
      agentLabel: null,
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
      source: "notice",
      agentLabel: null,
      device: DEVICE,
      actions: ["dismiss"],
    });
    act(() => fake.view(sub(1), needsBody([notice])));
    await press("Dismiss");
    expect(refusals()).toEqual(["Dismiss didn't go through for \u201cPixel\u201d."]);
  });

  it("tells a device that can't dismiss a notice where it can", () => {
    const { fake, sub, text } = screen();
    const notice = needRow("n", { source: "notice", agentLabel: null, device: DEVICE });
    act(() => fake.view(sub(1), needsBody([notice])));
    expect(text("[data-need] .need-note")).toEqual([
      `Dismiss it on this machine with bazhen devices dismiss ${DEVICE.id}`,
    ]);
  });

  it("asks for closed rows only when shown them, then 20 more at a time", async () => {
    const { fake, sub, press, text } = screen();
    act(() => fake.view(sub(1), needsBody([], [], 45)));
    const before = fake.sent.filter((s) => s.type === "open").length;
    await press("Show closed (45)");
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
