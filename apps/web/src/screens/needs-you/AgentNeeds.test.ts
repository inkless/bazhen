// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DETAILS_PANE } from "../../shell/ScrollPane.tsx";
import { SETTLE_MS } from "../../shell/keys/wait.ts";
import { followPresses } from "../../shell/terminal-focus.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { AgentNeeds } from "./AgentNeeds.tsx";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import { askedPage, mounted, needRow, needsBody, point, scrolledIn } from "./needs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

type Rows = Parameters<typeof needsBody>[0];

const { mount, unmount } = mounted();
/** The page's clock, which only a test moves. */
const clock = { at: 10_000 };
let stopPresses = () => {};
beforeEach(() => {
  vi.spyOn(performance, "now").mockImplementation(() => clock.at);
  stopPresses = followPresses();
});
afterEach(() => {
  stopPresses();
  unmount();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const AGENT = wireId("agent", 1);
const approval = (id: string, agentId = AGENT) =>
  needRow(id, { actions: ["allow", "deny"], agentId });
const question = (id: string) =>
  needRow(id, {
    kind: "question",
    label: "Question",
    actions: ["reply", "dismiss"],
    asks: [
      {
        question: null,
        options: ["Yes", "No"].map((label) => ({ label, why: null, recommended: false })),
        many: false,
      },
    ],
  });

/** The agent's terminal as the page has it beside Details: its input. */
function terminal() {
  const input = document.createElement("textarea");
  input.className = "xterm-helper-textarea";
  const boxes = ["terminal-host", "docked-room-main", "agent-room"].map((name) => {
    const box = document.createElement("div");
    box.className = name;
    return box;
  });
  const room = boxes.reduce<HTMLElement>((inner, box) => {
    box.append(inner);
    return box;
  }, input);
  room.dataset["agent"] = AGENT;
  document.body.append(room);
  return input;
}

/** The part `selector` finds in the agent's card `id`, in its Details. */
const partOf = (id: string, selector: string) =>
  document.querySelector<HTMLElement>(`.agent-needs [data-need="${id}"] ${selector}`);

/** The agent's cards, out of sight unless `isShown`. */
const own = (isShown: boolean) =>
  createElement(AgentNeeds, { key: "own", id: AGENT, now: 0, isShown });

/** Clicks the button `stop` of the agent's card `id`, in its Details. */
const click = (id: string, stop: string) =>
  point(partOf(id, `[data-stop="${stop}"]`) ?? document.body);

/** The cards of the agent with `rows` open, which have stood long enough to be pressed. */
function cards(rows: Rows, draws: "details" | "both" = "details") {
  const { fake, element, render } = mount();
  render(
    draws === "both"
      ? [own(true), createElement(NeedsYouScreen, { key: "all", now: 0 })]
      : own(true),
  );
  const show = (open: Rows) => act(() => fake.view(fake.subOf("needs_you"), needsBody(open)));
  show(rows);
  clock.at += SETTLE_MS;
  return {
    fake,
    element,
    show,
    ids: () =>
      [...element.querySelectorAll(".agent-needs [data-need]")].map((card) =>
        card.getAttribute("data-need"),
      ),
    focus: (id: string, selector: string) => act(() => partOf(id, selector)?.focus()),
    posted: () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : [])),
  };
}

/** Presses `key` where focus is, long after the last; whether the page took it. */
async function press(key: string, held: KeyboardEventInit = {}) {
  clock.at += SETTLE_MS;
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...held });
  Object.defineProperty(event, "timeStamp", { value: clock.at });
  await act(async () => {
    document.activeElement?.dispatchEvent(event);
    document.activeElement?.dispatchEvent(new KeyboardEvent("keyup", { key, bubbles: true }));
  });
  return event.defaultPrevented;
}

/** Writes `words` in the box focus is in. */
const type = (words: string) =>
  act(async () => {
    const box = document.activeElement;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(box, words);
    box?.dispatchEvent(new Event("input", { bubbles: true }));
  });

describe("an agent's cards in its Details", () => {
  it("are all of its own, in the order of Needs you, and no other agent's", () => {
    const other = approval("other", wireId("agent", 2));
    const { ids } = cards([question("q"), other, approval("a"), question("r")]);
    expect(ids()).toEqual(["q", "a", "r"]);
  });

  it("are nothing at all where none is open", () => {
    const { element } = cards([approval("other", wireId("agent", 2))]);
    expect(element.querySelector(".agent-needs")?.childNodes.length).toBe(0);
  });

  it("ask the daemon what they ask in Needs you, and go once it says they closed", async () => {
    const { posted, show, ids } = cards([approval("a"), approval("b"), question("q")]);
    await click("a", "allow");
    await click("b", "deny");
    await click("q", "dismiss");
    show([question("q")]);
    expect([posted(), ids()]).toEqual([
      [
        ["/v1/attention/a/answer", { decision: "allow" }],
        ["/v1/attention/b/answer", { decision: "deny" }],
        ["/v1/attention/q/dismiss", {}],
      ],
      ["q"],
    ]);
  });

  it("say neither whose they are nor lead to the terminal, which is beside them", () => {
    const asked = needRow("q", { kind: "question", actions: ["reply"] });
    const { element } = cards([asked], "both");
    const has = (place: string) => [
      ...[".need-where", '[data-stop="terminal"]'].map(
        (part) => element.querySelector(`${place} ${part}`) !== null,
      ),
      element.querySelector(place)?.textContent.includes("@api"),
    ];
    expect([has(".agent-needs"), has(".needs-you")]).toEqual([
      [false, false, false],
      [true, true, true],
    ]);
  });

  it("have no number at their answers, as none picks one there", () => {
    const { element } = cards([question("q")], "both");
    const isNumbered = (place: string) =>
      element.querySelector(`${place} [data-need][data-numbered] .need-choice`) !== null;
    expect([isNumbered(".agent-needs"), isNumbered(".needs-you")]).toEqual([false, true]);
  });

  it("have the page a card asks about", () => {
    const id = wireId("attn", 1);
    const { fake, element } = cards([question(id)]);
    act(() =>
      fake.view(fake.subOf("work.asked_pages"), {
        fields: {},
        lists: { pages: [askedPage(id, 2)] },
      }),
    );
    expect(element.querySelector(".agent-needs")?.textContent).toContain("Question 2?");
  });
});

describe("the keys on an agent's card in its Details", () => {
  it("answer nothing and leave Tab to the page", async () => {
    const { focus, posted } = cards([approval("a"), question("q")]);
    focus("a", '[data-stop="allow"]');
    const onButton = [];
    for (const key of ["a", "d", "r", "o", "t", "j", "1", "ArrowDown", "Tab"])
      onButton.push(await press(key));
    focus("q", "input");
    const onAnswer = [];
    for (const key of ["2", "r", "Tab"]) onAnswer.push(await press(key));
    expect([[...onButton, ...onAnswer].includes(true), posted()]).toEqual([false, []]);
  });

  it("send by Ctrl+Enter what is written in the box, and show no key but that", async () => {
    const { focus, posted, element } = cards([question("q")]);
    focus("q", "textarea");
    await type("later");
    const shown = [...element.querySelectorAll(".agent-needs [data-stop]:has(.button-kbd)")].map(
      (button) => button.getAttribute("data-stop"),
    );
    await press("Enter", { ctrlKey: true });
    expect([shown, posted()]).toMatchObject([
      ["send"],
      [["/v1/attention/q/reply", { body: "later" }]],
    ]);
  });
});

describe("a click on an agent's card in its Details", () => {
  it("presses nothing within half a second of the card's coming, and does after", async () => {
    const { show, posted } = cards([]);
    show([approval("a")]);
    clock.at += SETTLE_MS - 1;
    await click("a", "allow");
    const early = posted().length;
    clock.at += SETTLE_MS;
    await click("a", "allow");
    expect([early, posted().length]).toEqual([0, 1]);
  });

  it("presses nothing at first on one there as Details open, or as a file over it closes", async () => {
    const { fake, render } = mount();
    const all = createElement(NeedsYouScreen, { key: "all", now: 0 });
    const allow = async () => {
      await click("a", "allow");
      return fake.sent.filter((s) => s.type === "act").length;
    };
    // Read before Details open, as the shell always has it.
    render([all]);
    act(() => fake.view(fake.subOf("needs_you"), needsBody([approval("a")])));
    clock.at += SETTLE_MS;
    render([own(true), all]);
    const opened = await allow();
    render([own(false), all]);
    clock.at += SETTLE_MS;
    render([own(true), all]);
    const closed = await allow();
    clock.at += SETTLE_MS;
    expect([opened, closed, await allow()]).toEqual([0, 0, 1]);
  });

  it("presses nothing on one that has just moved up as another closed", async () => {
    const { show, posted } = cards([approval("a"), approval("b")]);
    show([approval("b")]);
    await click("b", "allow");
    expect(posted()).toEqual([]);
  });
});

describe("focus, as an agent's cards come and go in its Details", () => {
  it("stays in the terminal", () => {
    const { show } = cards([approval("a")]);
    const input = terminal();
    input.focus();
    const held = [[approval("b"), approval("a")], [approval("a")], []].map((rows) => {
      show(rows);
      return document.activeElement === input;
    });
    expect(held).toEqual([true, true, true]);
  });

  it("goes from an answered card to the terminal after a click, and by the keys to the next card", async () => {
    const { show, focus } = cards([approval("a"), approval("b"), approval("c")]);
    const input = terminal();
    focus("a", '[data-stop="allow"]');
    await press("Enter");
    show([approval("b"), approval("c")]);
    const byKey = document.activeElement?.getAttribute("data-need");
    clock.at += SETTLE_MS;
    await click("b", "allow");
    show([approval("c")]);
    expect([byKey, document.activeElement === input]).toEqual(["b", true]);
  });

  it("goes by the keys to the terminal from the last card", async () => {
    const { show, focus } = cards([approval("a")]);
    const input = terminal();
    focus("a", '[data-stop="allow"]');
    await press("Enter");
    show([]);
    expect(document.activeElement).toBe(input);
  });
});

describe("an answer picked in an agent's card in its Details", () => {
  it("goes with its card as the question is answered elsewhere, and focus goes on by the keys", async () => {
    const { show, focus, ids, posted } = cards([question("a"), question("b")]);
    const input = terminal();
    focus("a", "input");
    await press(" ");
    await act(async () => partOf("a", "input")?.click());
    show([question("b")]);
    const next = [ids(), document.activeElement?.getAttribute("data-need")];
    focus("b", "input");
    await press(" ");
    await act(async () => partOf("b", "input")?.click());
    show([]);
    expect([next, ids(), document.activeElement === input, posted()]).toEqual([
      [["b"], "b"],
      [],
      true,
      [],
    ]);
  });

  it("goes after a click with its card, and focus to the terminal", async () => {
    const { show, focus, ids } = cards([question("a"), question("b")]);
    const input = terminal();
    focus("a", "input");
    await click("a", "answer-0-0");
    const isPicked = partOf("a", "input:checked") !== null;
    show([question("b")]);
    expect([isPicked, ids(), document.activeElement === input]).toEqual([true, ["b"], true]);
  });

  it("stays with words written beside it", async () => {
    const { show, focus, ids } = cards([question("a")]);
    await act(async () => partOf("a", "input")?.click());
    focus("a", "textarea");
    await type("not yet");
    focus("a", "[data-stop=terminal], [data-stop=dismiss]");
    show([]);
    expect([ids(), partOf("a", ".need-over")?.textContent]).toEqual([
      ["a"],
      "This was closed or answered elsewhere, so your answer wasn't sent. Copy it if you still need it.",
    ]);
  });
});

describe("words in an agent's card in its Details", () => {
  it("stay with the cursor as other cards come and go, and are in Needs you too", async () => {
    const { show, focus, element } = cards([approval("a"), question("q")], "both");
    focus("q", "textarea");
    await type("not yet");
    const box = document.activeElement;
    show([approval("new"), question("q")]);
    const there = element.querySelector<HTMLTextAreaElement>('.needs-you [data-need="q"] textarea');
    expect([document.activeElement === box, there?.value]).toEqual([true, "not yet"]);
  });

  it("stay in sight as a phone's keyboard takes room from Details, and move nothing in a wide window", () => {
    const body = createElement(
      "div",
      { className: DETAILS_PANE },
      createElement(AgentNeeds, { id: AGENT, now: 0, isShown: true }),
    );
    const onPhone = scrolledIn(mount(), createElement("div", null, body), 390);
    unmount();
    expect([onPhone, scrolledIn(mount(), createElement("div", null, body), 1200)]).toEqual([60, 0]);
  });
});
