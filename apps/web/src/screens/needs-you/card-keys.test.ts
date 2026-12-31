// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import { SETTLE_MS } from "../../shell/keys/wait.ts";
import { beginIn } from "../../shell/ScrollPane.tsx";
import { navigate, navigateInstead } from "../../shell/router.tsx";
import { followPresses } from "../../shell/terminal-focus.ts";
import { askedPage, mounted, needRow, needsBody } from "./needs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
  window.history.replaceState(null, "", "/");
});

type Rows = Parameters<typeof needsBody>[0];

/** The page's clock, which only a test moves. */
const clock = { at: 10_000 };
beforeEach(() => {
  vi.spyOn(performance, "now").mockImplementation(() => clock.at);
});

/** Presses `keys` one after the other with no time between, each where focus is then. */
const press = (...keys: string[]) =>
  act(async () => {
    for (const chord of keys) {
      const [key = "", held] = chord.split("+").toReversed();
      const mods = {
        ctrlKey: held === "ctrl",
        shiftKey: held === "shift",
        repeat: held === "held",
      };
      for (const type of ["keydown", "keyup"]) {
        const event = new KeyboardEvent(type, { key, ...mods, bubbles: true, cancelable: true });
        Object.defineProperty(event, "timeStamp", { value: clock.at });
        document.activeElement?.dispatchEvent(event);
      }
    }
  });

/** The same by somebody who reads first: the wait has passed before each. */
async function pressSlowly(...keys: string[]) {
  for (const key of keys) {
    clock.at += SETTLE_MS;
    await press(key);
  }
}

/** Where the cursor is: the card, and the answer, button or box in it. */
function at() {
  const on = document.activeElement;
  const card = on?.closest("[data-need]");
  if (on === null || !card) return "nowhere";
  const place = [...card.querySelectorAll("input")].findIndex((input) => input === on);
  const label = on.querySelector(".button-label")?.textContent;
  const what = on === card ? "card" : on.matches("textarea") ? "box" : label;
  return `${card.getAttribute("data-need")} ${place < 0 ? what : place + 1}`;
}

/** Writes `words` in the box focus is in. */
const type = (words: string) =>
  act(async () => {
    const box = document.activeElement;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(box, words);
    box?.dispatchEvent(new Event("input", { bubbles: true }));
  });

/** Has the element `selector` finds stand from `top` on, `height` high. */
function stands(selector: string, top: number, height: number) {
  const element = document.querySelector(selector);
  if (element === null) throw new Error(`no ${selector}`);
  element.getBoundingClientRect = () => new DOMRect(0, top, 100, height);
}

/** The screen with `rows` open and focus on the first, which has been read. */
function screen(rows: Rows, permission: "default" | "granted" = "granted") {
  const { fake, host, element, render } = mount();
  host.page.permission = permission;
  render(createElement(NeedsYouScreen, { now: 0 }));
  const show = (open: Rows) => act(() => fake.view(fake.subOf("needs_you"), needsBody(open)));
  const focus = (id: string) =>
    act(() => element.querySelector<HTMLElement>(`[data-need="${id}"]`)?.focus());
  show(rows);
  focus(rows[0]?.id ?? "");
  clock.at += SETTLE_MS;
  /** Has the row `id` ask about a page of the notebook, as the daemon says beside the list. */
  const asksPage = (id: string) =>
    act(() =>
      fake.view(fake.subOf("work.asked_pages"), {
        fields: {},
        lists: { pages: [askedPage(id, 2)] },
      }),
    );
  const posted = () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
  const boxes = () => [...element.querySelectorAll("textarea")];
  return { show, asks: asksPage, posted, boxes, element };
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

  it("put the cursor on the button they press, as the one it was on can't be pressed meanwhile", async () => {
    const page = screen([approval("a"), approval("b")]);
    await pressSlowly("j");
    const before = at();
    await pressSlowly("d");
    expect([before, at(), page.posted().length]).toEqual(["a Allow", "a Deny", 1]);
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

const approval = (id: string) =>
  needRow(id, { actions: ["allow", "deny"], agentId: wireId("agent", 1) });
const one = (id: string) => ({ ...question(id, asks(null)), agentId: null });
/** A question answered in the person's words alone, whose box is all it has until they write some. */
const words = (id: string) => needRow(id, { kind: "question", actions: ["reply"], agentId: null });

const NO_MOUSE = {
  matches: false,
  media: "",
  onchange: null,
  addListener: () => undefined,
  removeListener: () => undefined,
};

const none = () => undefined;

const tap = () => act(() => void window.dispatchEvent(new Event("pointerdown")));

function paneOf(element: HTMLElement): HTMLElement {
  const pane = element.querySelector<HTMLElement>(".bz-scroll-pane");
  if (pane === null) throw new Error("no pane");
  return pane;
}

/** The screen with `rows` as the person comes to it: focus is where that puts it. */
function arrive(rows: Rows) {
  const { fake, element, render } = mount();
  render(createElement(NeedsYouScreen, { now: 0 }));
  const show = (open: Rows) => act(() => fake.view(fake.subOf("needs_you"), needsBody(open)));
  show(rows);
  const posted = () => fake.sent.filter((sent) => sent.type === "act");
  return { element, show, posted };
}

/** Asks for the page where it is open already, as its key and its link do. */
function askAgain() {
  act(() => navigate({ name: "needs-you" }));
  return at();
}

/** Whether the page takes `key` where the cursor is. */
async function isTaken(key: string, held: KeyboardEventInit = {}) {
  clock.at += SETTLE_MS;
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...held });
  await act(async () => void document.activeElement?.dispatchEvent(event));
  return event.defaultPrevented;
}

/** Where the cursor is after each of `keys`, pressed with time to read between them. */
async function path(...keys: string[]) {
  const places: string[] = [];
  for (const key of keys) {
    await pressSlowly(key);
    places.push(at());
  }
  return places;
}

describe("the cursor", () => {
  it("goes down by J through the answers and buttons of a card and on to the next, past its box", async () => {
    screen([one("a"), approval("b")]);
    expect(await path("j", "j", "j", "j", "k", "k")).toEqual([
      "a 1",
      "a 2",
      "b Allow",
      "b Deny",
      "b Allow",
      "a 2",
    ]);
  });

  it("goes by the arrows into a box too, and out of it where the caret has no line to go to", async () => {
    screen([one("a"), approval("b")]);
    const into = await path("ArrowDown", "ArrowRight", "ArrowDown");
    vi.useFakeTimers();
    await press("ArrowDown");
    act(() => void vi.runAllTimers());
    vi.useRealTimers();
    expect([...into, at()]).toEqual(["a 1", "a 2", "a box", "b Allow"]);
  });

  it("goes by Tab from card to card and round, and on a card alone to where that begins", async () => {
    const { show } = screen([approval("a"), one("b"), approval("c")]);
    const round = await path("Tab", "Tab", "Tab", "shift+Tab", "shift+Tab");
    await pressSlowly("shift+Tab");
    show([approval("a")]);
    expect([round, await path("j", "Tab", "j", "shift+Tab", "Tab")]).toEqual([
      ["b 1", "c Allow", "a Allow", "c Allow", "b 1"],
      ["a Deny", "a Allow", "a Deny", "a Allow", "a Allow"],
    ]);
  });

  it("goes by Tab on a card alone from Send to its first answer, and is answered there at once", async () => {
    const page = screen([one("a")]);
    await pressSlowly("3");
    await type("later");
    const toSend = await isTaken("Tab");
    await pressSlowly("Escape");
    const places = [at(), ...(await path("Tab", "Tab"))];
    await press("Tab", "Enter");
    expect([toSend, places, page.posted().length]).toEqual([false, ["a Send", "a 1", "a Send"], 1]);
  });

  it("goes by Tab from a box to the card beside, round too, but for the browser's way to more of its own", async () => {
    screen([words("a"), approval("b"), words("c")]);
    const places = await path("r", "Tab", "shift+Tab", "r", "shift+Tab", "r", "Tab", "r");
    await type("later");
    expect([places, await isTaken("Tab")]).toEqual([
      ["a box", "b Allow", "a card", "a box", "c card", "c box", "a card", "a box"],
      false,
    ]);
  });

  it("goes up from the first card to what stands above the list, and back, but not by a held arrow", async () => {
    screen([one("a"), approval("b")], "default");
    await pressSlowly("ArrowDown", "ArrowDown", "held+ArrowUp", "held+ArrowUp");
    const held = at();
    await pressSlowly("ArrowUp");
    const above = document.activeElement?.textContent;
    expect([held, above, await path("ArrowDown", "k", "j")]).toEqual([
      "a 1",
      "Notify me in this browser",
      ["a 1", "nowhere", "a 1"],
    ]);
  });

  it("answers nothing for half a second on the card that Tab came round to", async () => {
    const page = screen([approval("a"), approval("b")]);
    await pressSlowly("Tab", "Tab");
    await press("a");
    const early = page.posted().length;
    await pressSlowly("a");
    expect([early, page.posted().map(([to]) => to)]).toEqual([0, ["/v1/attention/a/answer"]]);
  });

  it("begins on the first card for who comes to the page by a click, and is seen there", () => {
    const stop = followPresses();
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    tap();
    arrive([approval("a"), one("b")]);
    stop();
    expect([at(), focus.mock.lastCall]).toEqual([
      "a Allow",
      [expect.objectContaining({ focusVisible: true })],
    ]);
  });

  it("answers nothing for half a second where the person has just come to, and opens the agent's terminal by T after", async () => {
    const { posted } = arrive([approval("a"), one("b")]);
    await press("a", "t", "Enter");
    const early = [posted(), window.location.pathname];
    await pressSlowly("t");
    expect([early, window.location.pathname]).toEqual([[[], "/"], `/agents/${wireId("agent", 1)}`]);
  });

  it("begins on no card by itself where there is no mouse, but by a key", async () => {
    vi.spyOn(window, "matchMedia").mockReturnValue(Object.assign(new EventTarget(), NO_MOUSE));
    const stop = followPresses();
    tap();
    const { element } = arrive([approval("a"), one("b")]);
    const byTap = at();
    act(() => paneOf(element).focus());
    const [byArrow] = await path("ArrowDown");
    unmount();
    arrive([approval("a")]);
    stop();
    expect([byTap, byArrow, at()]).toEqual(["nowhere", "a Allow", "a Allow"]);
  });

  it("begins on the first card as the page is asked for again, from where it isn't seen", () => {
    const { element } = arrive([approval("a"), approval("b")]);
    const isSeen = vi.spyOn(paneOf(element), "querySelector");
    const second = element.querySelector<HTMLElement>("[data-need=b]");
    act(() => second?.focus());
    const seen = askAgain();
    isSeen.mockImplementationOnce(() => null);
    expect([seen, askAgain()]).toEqual(["b card", "a Allow"]);
  });

  it("goes to no card as focus comes to the list by itself, as with its window or a click on its ground", () => {
    const { element } = arrive([approval("a")]);
    act(() => element.querySelector<HTMLElement>(":focus")?.blur());
    act(() => paneOf(element).focus());
    expect(at()).toBe("nowhere");
  });

  it("begins, as the shell takes focus to the list, on the card that lost it with its button, and else on the first", () => {
    const id = wireId("attn", 2);
    const about = needRow(id, { ...question(id), kind: "escalation" });
    const { element, asks: asksPage } = screen([approval("a"), about]);
    asksPage(id);
    act(() => element.querySelector<HTMLElement>("[data-stop=page]")?.focus());
    asksPage("another");
    const fell = at();
    act(() => beginIn(paneOf(element)));
    const back = at();
    act(() => element.querySelector<HTMLElement>(":focus")?.blur());
    act(() => beginIn(paneOf(element)));
    expect([fell, back, at()]).toEqual(["nowhere", `${id} card`, "a Allow"]);
  });

  it("begins on the first card to come to the empty list, unless the person has gone elsewhere", () => {
    const { show } = arrive([]);
    show([approval("a")]);
    const waited = at();
    unmount();
    const { element, show: showLater } = arrive([]);
    act(() => element.querySelector<HTMLElement>(":focus")?.blur());
    showLater([approval("a")]);
    expect([waited, at()]).toEqual(["a Allow", "nowhere"]);
  });

  it("begins on the next card to come once a key has done with the last, and not once a click has", async () => {
    const stop = followPresses();
    const { show } = arrive([approval("a")]);
    await pressSlowly("a");
    show([]);
    show([approval("b")]);
    const byKey = at();
    tap();
    show([]);
    show([approval("c")]);
    stop();
    expect([byKey, at()]).toEqual(["b Allow", "nowhere"]);
  });

  it("begins on no card where the page came up by itself, in place of one that is gone", () => {
    window.history.replaceState(null, "", "/shells/gone");
    navigateInstead({ name: "needs-you" });
    const { show } = arrive([]);
    show([approval("a")]);
    const byItself = at();
    expect([byItself, askAgain()]).toEqual(["nowhere", "a Allow"]);
  });

  it("begins on Send where a card has words not sent", async () => {
    screen([one("a"), approval("b")]);
    await pressSlowly("3");
    await type("later");
    await pressSlowly("Escape", "Tab", "shift+Tab");
    expect(at()).toBe("a Send");
  });
});

describe("an answer by keys", () => {
  it("is picked by its number, which stays on it, and sent by Enter", async () => {
    const page = screen([one("a"), approval("b")]);
    await press("1", "2");
    expect([at(), page.posted()]).toEqual(["a 2", []]);
    await press("Enter");
    expect(page.posted()).toMatchObject([["/v1/attention/a/reply", { body: "No" }]]);
  });

  it("is ticked and taken back by its number where more than one may be", async () => {
    const page = screen([question("a", asks(null, true))]);
    await press("1", "2", "1");
    const ticked = [...page.element.querySelectorAll("input")].map(({ checked }) => checked);
    expect([ticked, at(), page.posted()]).toEqual([[false, true], "a 1", []]);
  });

  it("is only ticked by Enter where more than one may be, and sent by the next", async () => {
    const page = screen([question("a", asks(null, true))]);
    await pressSlowly("j", "Enter");
    const ticked = [at(), page.posted()];
    await pressSlowly("Enter");
    expect([ticked, page.posted()]).toMatchObject([
      ["a 1", []],
      [["/v1/attention/a/reply", { body: "Yes" }]],
    ]);
  });

  it("goes on by Enter to the next question with none, and from the last to Send, which sends all", async () => {
    const page = screen([question("a", asks("Which?"), asks("When?"))]);
    expect(await path("2", "Enter", "Enter")).toEqual(["a 2", "a 3", "a Send"]);
    await press("Enter");
    expect(page.posted()).toEqual([]);
    await pressSlowly("Enter");
    expect(page.posted()).toHaveLength(1);
  });

  it("is written after the number past the last, and Esc goes from the words to Send", async () => {
    const page = screen([one("a")]);
    await press("3");
    const inBox = at();
    await type("Not yet");
    await press("Escape");
    expect([inBox, at(), page.posted()]).toEqual(["a box", "a Send", []]);
  });

  it("is where Esc goes from an empty box, and from an empty reason to what opened it", async () => {
    const page = screen([one("a"), approval("b")]);
    await press("3", "Escape");
    const first = at();
    await pressSlowly("Tab", "r");
    const inReason = at();
    await press("Escape");
    expect([first, inReason, at(), page.posted()]).toEqual([
      "a 1",
      "b box",
      "b Deny with a reason",
      [],
    ]);
  });

  it("is given by no Space on its button, which reads on", async () => {
    const page = screen([approval("a")]);
    await pressSlowly("j", " ", " ");
    expect([at(), page.posted()]).toEqual(["a Allow", []]);
  });

  it("is given by A to no card an arrow came to a moment ago, down or up", async () => {
    const rows = ["a", "b"].map((id) => needRow(id, { actions: ["allow"], agentId: null }));
    const page = screen(rows);
    await pressSlowly("j", "ArrowDown");
    await press("a");
    const down = [at(), page.posted()];
    await pressSlowly("ArrowUp");
    await press("a");
    expect([down, at(), page.posted()]).toEqual([["b Allow", []], "a Allow", []]);
  });

  it("is given by Enter to no card it came to a moment ago, by itself or by a key", async () => {
    const rows = ["a", "b", "c"].map(approval);
    const page = screen(rows);
    await pressSlowly("Tab");
    await press("Enter", "a");
    expect([at(), page.posted()]).toEqual(["b Allow", []]);
    await pressSlowly("Enter");
    page.show(rows.filter(({ id }) => id !== "b"));
    await press("Enter", " ", "d");
    expect([at(), page.posted()]).toEqual([
      "c Allow",
      [["/v1/attention/b/answer", { decision: "allow" }]],
    ]);
  });
});

describe("a card longer than the screen", () => {
  it("is allowed by no A before its end is in sight, where the first goes", async () => {
    const page = screen([approval("a")]);
    stands(".bz-scroll-pane", 0, 500);
    stands("[data-stop=allow]", 900, 40);
    await pressSlowly("a");
    expect([at(), page.posted()]).toEqual(["a Allow", []]);
    stands("[data-stop=allow]", 400, 40);
    await press("a");
    const quick = page.posted().length;
    await pressSlowly("a");
    expect([quick, page.posted().length]).toEqual([0, 1]);
  });

  it("begins on itself and not on Allow, which one Enter would press unread", async () => {
    screen([approval("a"), approval("b")]);
    Object.defineProperty(document.querySelector("[data-need=b]"), "clientHeight", { value: 900 });
    Object.defineProperty(document.querySelector(".bz-scroll-pane"), "clientHeight", {
      value: 500,
    });
    await pressSlowly("Tab");
    expect(at()).toBe("b card");
  });

  it("is read by Enter, which at its end answers nothing before the cursor is moved", async () => {
    const page = screen([approval("a")]);
    const by = vi.spyOn(Element.prototype, "scrollBy").mockImplementation(() => {});
    stands(".bz-scroll-pane", 0, 500);
    stands("[data-stop=terminal]", 900, 40);
    await pressSlowly("Enter");
    stands("[data-stop=terminal]", 400, 40);
    await pressSlowly("Enter", "Enter");
    const read = [at(), by.mock.calls.length, page.posted()];
    await pressSlowly("ArrowDown", "Enter");
    expect([read, page.posted().length]).toEqual([["a card", 1, []], 1]);
  });

  it.each(["ArrowDown", "j"])(
    "is read by %s from itself, which goes to Allow only once that is in sight",
    async (key) => {
      const page = screen([approval("a")]);
      act(() => page.element.querySelector<HTMLElement>("[data-need=a]")?.focus());
      const by = vi.spyOn(Element.prototype, "scrollBy").mockImplementation(() => {});
      stands(".bz-scroll-pane", 0, 500);
      stands("[data-stop=allow]", 900, 40);
      await pressSlowly(key, "Enter");
      const read = [at(), by.mock.calls.length, page.posted().length];
      stands("[data-stop=allow]", 400, 40);
      await pressSlowly(key);
      expect([read, at()]).toEqual([["a card", 1, 0], "a Allow"]);
    },
  );

  it("goes by an arrow from an answer to the next though that is out of sight, as nothing is between", async () => {
    screen([one("a")]);
    stands(".bz-scroll-pane", 0, 500);
    stands("[data-stop=answer-0-1]", 600, 40);
    await pressSlowly("ArrowDown", "ArrowDown");
    expect(at()).toBe("a 2");
  });
});

describe("what a key is not for", () => {
  it("goes by Enter to the page a card asks about, where that is known only after the card", async () => {
    const id = wireId("attn", 1);
    const page = screen([needRow(id, { ...question(id), kind: "escalation" })]);
    const before = at();
    page.asks(id);
    const shown = at();
    await pressSlowly("Enter");
    expect([before, shown, at()]).toEqual([`${id} card`, `${id} card`, `${id} Open the page`]);
    expect(page.posted()).toEqual([]);
  });

  it("opens the page a card asks about by O and its agent's terminal by T, each only where there is one", async () => {
    const id = wireId("attn", 1);
    const asked = needRow(id, { ...question(id), kind: "escalation", agentId: wireId("agent", 1) });
    const opened: string[] = [];
    for (const [row, give] of [
      [asked, (page: ReturnType<typeof screen>) => page.asks(id)],
      [asked, none],
      [one("b"), none],
    ] as const) {
      for (const key of ["o", "t"]) {
        window.history.replaceState(null, "", "/needs-you");
        give(screen([row]));
        await pressSlowly(key);
        opened.push(`${key} ${window.location.pathname}`);
        unmount();
      }
    }
    const terminal = `t /agents/${wireId("agent", 1)}`;
    expect(opened).toEqual([
      "o /notebook/tasks/LK-1/a%20page.html",
      terminal,
      "o /needs-you",
      terminal,
      "o /needs-you",
      "t /needs-you",
    ]);
  });

  it("types O and T in a box, on a card with a page too", async () => {
    const id = wireId("attn", 1);
    const page = screen([needRow(id, { kind: "escalation", actions: ["reply"] })]);
    page.asks(id);
    await pressSlowly("r");
    expect([at(), await isTaken("o"), await isTaken("t")]).toEqual([`${id} box`, false, false]);
  });

  it("says for a moment that a key came too early, where a screen reader hears it", async () => {
    const page = screen([approval("a"), approval("b")]);
    const status = () => page.element.querySelector(".needs-you-scope [role=status]")?.textContent;
    await pressSlowly("Tab");
    const before = status();
    vi.useFakeTimers();
    await press("a");
    const early = status();
    act(() => void vi.runAllTimers());
    vi.useRealTimers();
    expect([before, early, status()]).toEqual(["", "Too early, not taken.", ""]);
  });

  it("answers by no letter from Send, where it may be meant as a word, but writes on by R", async () => {
    const rows = [needRow("a", { ...question("a", asks(null)), actions: ["reply", "dismiss"] })];
    const page = screen(rows);
    await press("3");
    await type("Not yet");
    await press("Escape", "d");
    const onSend = [at(), page.posted()];
    await press("r");
    expect([onSend, at()]).toEqual([["a Send", []], "a box"]);
  });

  it("leaves a link its own Enter, and sends nothing from one", async () => {
    screen([{ ...one("a"), summary: "See https://example.com/a for it" }]);
    const link = document.querySelector<HTMLElement>("[data-need=a] a[href]");
    act(() => link?.focus());
    const taken = ["Enter", "Enter+ctrl"].map((chord) => {
      const [key = "", held] = chord.split("+");
      const init = { key, ctrlKey: held === "ctrl", bubbles: true, cancelable: true };
      const event = new KeyboardEvent("keydown", init);
      act(() => void link?.dispatchEvent(event));
      return event.defaultPrevented;
    });
    expect([link === null, taken]).toEqual([false, [false, false]]);
  });
});

describe("Ctrl and Enter with several questions", () => {
  it("goes to the one with no answer, and sends once each has one", async () => {
    const page = screen([question("a", asks("Which?"), asks("When?"))]);
    await pressSlowly("1", "ctrl+Enter");
    const open = [at(), page.posted()];
    await pressSlowly("2", "ctrl+Enter");
    expect([open, page.posted().length]).toEqual([["a 3", []], 1]);
  });
});

describe("Ctrl and Enter in a box", () => {
  it("goes on to the next card once what is written has gone", async () => {
    const rows = [question("a", asks(null)), approval("b")];
    const page = screen(rows);
    await pressSlowly("r");
    await type("Not yet");
    await pressSlowly("ctrl+Enter");
    page.show(rows.slice(1));
    expect([page.posted().length, at()]).toEqual([1, "b Allow"]);
  });
});

describe("a card that was scrolled out of sight", () => {
  it.each([
    ["a", "allow", "a Allow"],
    ["d", "deny", "a Deny"],
    ["Enter", "allow", "a Allow"],
  ])(
    "is only brought back by %s, while its button isn't all in sight, and not answered by one more at once",
    async (key, button, there) => {
      const page = screen([approval("a"), approval("b")]);
      await pressSlowly("j");
      stands(".bz-scroll-pane", 0, 500);
      const back = vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(() => {});
      // A pixel of it is left to see.
      stands(`[data-stop=${button}]`, -39, 40);
      await pressSlowly(key);
      const brought = [at(), back.mock.calls.length];
      stands(`[data-stop=${button}]`, 100, 40);
      await press(key);
      const quick = page.posted().length;
      await pressSlowly(key);
      expect([brought, quick, page.posted().length]).toEqual([[there, 1], 0, 1]);
    },
  );
});

describe("a Send that isn't in sight", () => {
  it.each([
    ["ctrl+Enter", "the card", "[data-need=a]"],
    ["ctrl+Enter", "an answer", "[data-stop=answer-0-0]"],
    ["ctrl+Enter", "the box", "textarea"],
    ["Enter", "an answer", "[data-stop=answer-0-0]"],
  ])("is gone to by %s from %s, and pressed by the next", async (key, _from, selector) => {
    const page = screen([one("a")]);
    await press("1");
    stands(".bz-scroll-pane", 0, 500);
    stands("[data-stop=send]", 600, 40);
    act(() => page.element.querySelector<HTMLElement>(selector)?.focus());
    await pressSlowly(key);
    const first = [at(), page.posted().length];
    stands("[data-stop=send]", 400, 40);
    await press(key);
    const quick = page.posted().length;
    await pressSlowly(key);
    expect([first, quick, page.posted().length]).toEqual([["a Send", 0], 0, 1]);
  });

  it("is gone to by the Enter that picks the answer too", async () => {
    const page = screen([one("a")]);
    stands(".bz-scroll-pane", 0, 500);
    stands("[data-stop=send]", 600, 40);
    await pressSlowly("ArrowDown", "Enter");
    expect([at(), page.posted().length]).toEqual(["a Send", 0]);
  });
});

describe("a card that focus comes to by no key of the page", () => {
  it("is answered by none at once, as after the browser's own Shift and Tab from a box", async () => {
    const page = screen([approval("a"), question("b")]);
    await pressSlowly("Tab", "r");
    const inBox = at();
    act(() =>
      page.element.querySelector<HTMLElement>("[data-need=a] [data-stop=terminal]")?.focus(),
    );
    await press("d");
    const quick = page.posted().length;
    await pressSlowly("d");
    expect([inBox, quick, page.posted().length]).toEqual(["b box", 0, 1]);
  });
});

describe("a denial's reason put away", () => {
  it("is said on the plain answers, which don't send it, and on its own button", async () => {
    const page = screen([approval("a")]);
    const says = () =>
      [...page.element.querySelectorAll(".need .button-label")].map((b) => b.textContent);
    await pressSlowly("r");
    await type("Not on main.");
    const written = says();
    await act(async () => page.element.querySelector<HTMLElement>("[data-stop=cancel]")?.click());
    expect([written, says()]).toEqual([
      ["Deny, with your words", "Cancel", "Open terminal, agent api"],
      [
        "Allow, without your words",
        "Deny, without your words",
        "Deny with a reason",
        "Open terminal, agent api",
      ],
    ]);
  });
});
