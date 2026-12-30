// @vitest-environment happy-dom
import type { PageDecisions } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { fleetBody, tasksBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { Answers, type AnswersProps } from "./Answers.tsx";
import { ASKS } from "./task-files.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root;
let element: HTMLElement;
/** The place beside the page. */
let beside: HTMLElement;
beforeEach(() => {
  element = document.createElement("div");
  beside = document.createElement("div");
  const under = document.createElement("div");
  element.append(beside, under);
  document.body.append(element);
  root = createRoot(under);
});
afterEach(() => {
  act(() => root.unmount());
  element.remove();
});

const asks: PageDecisions = { ...ASKS, address: "tasks/LK-214/decide.html" };
const OF: AnswersProps["of"] = {
  project: "larkspur",
  task: { id: wireId("task", 1), shortId: "LK-214", title: "Keep the cart" },
};
const refuse = (code: string) => () => {
  throw Object.assign(new Error(code), { problem: { code, message: `it is ${code}` } });
};

type State = NonNullable<Parameters<typeof wireAgent>[1]>["state"];

/** An agent of the project, `n` counted from 1, in `state`. */
const agent = (n: number, state: State = "running") =>
  wireAgent(n, { name: ["LK-214", "LK-lead"][n - 1] ?? "", project: "larkspur", state });

/** The assignments of the task to each of the agents `on` it. */
const onTask = (...on: number[]) => {
  const { lists, fields } = tasksBody(Object.fromEntries(on.map((n) => [n, "Keep the cart"])));
  const assignments = (lists.assignments ?? []).map((row) => ({ ...row, taskId: OF.task?.id }));
  return { fields, lists: { assignments } };
};

/** The answers beside a page, of two agents those `on` its task. */
async function drawn({
  on = [1],
  states = [],
  reply = () => ({ messageId: wireId("msg", 1) }),
}: { on?: number[]; states?: State[]; reply?: () => unknown } = {}) {
  const is = { on, states };
  const bodyOf = (view: string) =>
    view === "work.assignments"
      ? onTask(...is.on)
      : fleetBody([agent(1, is.states[0]), agent(2, is.states[1])]);
  const fake = fakeSubjects(reply, ({ view }) => ({ body: bodyOf(view) }));
  const onOther = vi.fn<() => void>();
  const onHide = vi.fn<() => void>();
  let props: AnswersProps = {
    place: "tasks/LK-214/decide.html",
    asks,
    readAt: 1,
    of: OF,
    stands: beside,
    width: null,
    room: { current: element },
    onCover: () => undefined,
    hand: { number: 1, goes: false },
    // The page around it keeps the decision at hand.
    onHand: (hand) => {
      props = { ...props, hand };
      render();
    },
    onHide,
    onOther,
  };
  const render = () =>
    root.render(createElement(fake.Provide, null, createElement(Answers, props)));
  const draw = (over: Partial<AnswersProps> = {}) => {
    props = { ...props, ...over };
    return act(async () => render());
  };
  await draw();
  const sent = () => fake.sent.filter(({ type }) => type === "act");
  /** The two agents are on the task `on`, in `states`, by now. */
  const become = (now: { on?: number[]; states?: State[] }) =>
    act(async () => {
      is.on = now.on ?? [];
      is.states = now.states ?? [];
      for (const view of ["agents", "work.assignments"]) {
        fake.view(fake.subOf(view), bodyOf(view), 2);
      }
    });
  return { draw, sent, become, onOther, onHide, hand: () => props.hand };
}

/** The person leaves the page; they come back to it as it is drawn again. */
function leave() {
  act(() => root.unmount());
  const under = document.createElement("div");
  element.append(under);
  root = createRoot(under);
}

/** The question of the agent `n` about the page, with the decisions `answered`, by their numbers. */
const askedBy = (n: number, ...answered: string[]) => ({
  attentionId: wireId("attn", n),
  agentId: wireId("agent", n),
  answered: answered.map((one) => one.repeat(64)),
});
/** What is said of the questions in Needs you. */
const told = () =>
  [...element.querySelectorAll(".answers-foot .answers-said")].map((one) => one.textContent);

/** What `asks` is once decision 1 is what `over` has it, which another hash stands for. */
const changed = (over: Partial<PageDecisions["decisions"][number]>): PageDecisions => {
  const [first, ...rest] = asks.decisions;
  return { ...asks, decisions: [{ ...first!, ...over, shown: "4".repeat(64) }, ...rest] };
};

const named = (words: string) =>
  [...element.querySelectorAll("button")].find((one) => one.textContent.includes(words));
/** What sends them, the last in the panel. */
const sendButton = () => [...element.querySelectorAll("button")].at(-1);
const press = (words: string) => act(async () => named(words)?.click());
const pick = (label: string) =>
  act(async () =>
    [...element.querySelectorAll("label")]
      .find((one) => one.textContent.startsWith(label))
      ?.querySelector("input")
      ?.click(),
  );
/** Writes `text` in the field of the decision at hand, once that is there. */
const write = async (text: string) => {
  if (element.querySelector("textarea") === null) {
    await press(named("Add a note") ? "Add a note" : "Answer in your own words");
  }
  await act(async () => {
    const area = element.querySelector("textarea");
    Reflect.set(HTMLTextAreaElement.prototype, "value", text, area);
    area?.dispatchEvent(new Event("input", { bubbles: true }));
  });
};
/** The decision at hand, by its number, and each of the others as its line has it. */
const atHand = () => element.querySelector("[data-number]")?.getAttribute("data-number");
const lines = () =>
  [...element.querySelectorAll(".answers-line-words")].map((one) => one.lastChild?.textContent);
const count = () => element.querySelector('[role="status"]')?.textContent;

/** Presses the option that begins with `label`, as a pointer does. */
const pressOption = (label: string) =>
  act(async () => {
    const input = [...element.querySelectorAll("label")]
      .find((one) => one.textContent.startsWith(label))
      ?.querySelector("input");
    input?.dispatchEvent(new Event("pointerdown", { bubbles: true }));
    input?.click();
  });
/** Presses Enter with Ctrl where focus is. */
const sendByKey = () =>
  act(async () => {
    const init = { key: "Enter", ctrlKey: true, bubbles: true, cancelable: true };
    document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", init));
    // A button is pressed as the key comes up.
    document.activeElement?.dispatchEvent(new KeyboardEvent("keyup", init));
  });
const soon = () => act(() => new Promise((done) => setTimeout(done, 600)));

describe("Answers", () => {
  it("sends what is picked to the one agent on the page's task, and says so in its place", async () => {
    const { sent } = await drawn();
    expect([count(), named("Send to")?.disabled]).toEqual(["0 of 3 answered", true]);
    await pick("After a day");
    await write("<b>not</b> on a weekend");
    expect(count()).toBe("1 of 3 answered");
    await press("Send to");
    expect(sent()).toMatchObject([
      {
        body: {
          agentId: wireId("agent", 1),
          answers: [
            { shown: "1".repeat(64), pick: "After a day", words: "<b>not</b> on a weekend" },
          ],
          open: ["2".repeat(64), "3".repeat(64)],
        },
      },
    ]);
    expect(lines()).toEqual([
      "After a day · <b>not</b> on a weekend · sent",
      "Not answered",
      "Not answered",
    ]);
    await press("When is the cart cleared?");
    const first = element.querySelector('[data-number="1"]');
    const said = [...element.querySelectorAll('[data-number="1"] p')];
    expect(said.map((one) => one.textContent)).toEqual([
      "After a day <b>not</b> on a weekend",
      expect.stringContaining("Sent to agent @LK-214"),
    ]);
    expect(first?.querySelector("input")).toBeNull();
    await press("Answer again");
    expect(first?.querySelectorAll("input")).toHaveLength(2);
  });

  it("picks what is recommended where it is asked to, and sends nothing by that", async () => {
    const { sent } = await drawn();
    expect(named("Accept")?.textContent).toBe("Accept the 2 recommendations left");
    await press("Accept the 2");
    expect([lines(), atHand()]).toEqual([["Once it is paid", "Yes"], "3"]);
    expect([count(), sent().length, named("Accept")]).toEqual(["2 of 3 answered", 0, undefined]);
  });

  it("sends to nobody before the person chose who, where no agent is on the page's task", async () => {
    await drawn({ on: [] });
    await pick("After a day");
    expect(element.textContent).toContain("Choose an agent");
    expect([sendButton()?.textContent, sendButton()?.disabled]).toEqual(["Send", true]);
  });

  it("keeps what wasn't sent, says why, and has the page read again if it isn't as it was", async () => {
    const { onOther } = await drawn({ reply: refuse("conflict") });
    await pick("After a day");
    await press("Send to");
    expect(element.querySelector('[role="alert"]')?.textContent).toBe("Not sent: it is conflict.");
    expect([count(), onOther.mock.calls.length]).toEqual(["1 of 3 answered", 1]);
  });

  it("sends no answer to what a decision asked before, until the person picks again", async () => {
    const { draw, sent } = await drawn();
    await pick("After a day");
    const options = [{ label: "After a day", why: "and every order with it", recommended: false }];
    await draw({ asks: changed({ options }) });
    expect(element.textContent).toContain("changed since you picked “After a day”. Pick again.");
    await write("at night");
    expect([count(), sendButton()?.disabled]).toEqual(["0 of 3 answered", true]);
    await pick("After a day");
    await press("Send to");
    const answers = [{ shown: "4".repeat(64), pick: "After a day", words: "at night" }];
    expect(sent()).toMatchObject([{ body: { answers } }]);
  });

  it("keeps the words written to what a decision asked before, for the person to say yes to", async () => {
    const { draw } = await drawn();
    await write("yes, do that");
    await draw({ asks: changed({}) });
    expect([element.textContent.includes("since you wrote your answer"), count()]).toEqual([
      true,
      "0 of 3 answered",
    ]);
    await write("yes, do it");
    await draw({ asks });
    expect([element.textContent.includes("since you wrote your answer"), count()]).toEqual([
      true,
      "0 of 3 answered",
    ]);
    await press("Keep my words");
    expect([element.querySelector("textarea")?.value, count()]).toEqual([
      "yes, do it",
      "1 of 3 answered",
    ]);
  });

  it("goes to nobody in place of the agent it was to go to", async () => {
    const { become } = await drawn();
    await pick("After a day");
    await become({ on: [2] });
    expect(sendButton()?.textContent).toBe("Send to agent @LK-214");
    await become({ on: [2], states: ["closed"] });
    expect([sendButton()?.textContent, sendButton()?.disabled]).toEqual(["Send", true]);
    expect(element.textContent).toContain("@LK-214 takes no messages any more.");
  });

  it("goes to the same agent once the person comes back to answers that aren't sent", async () => {
    const { draw, become } = await drawn();
    await pick("After a day");
    await become({ on: [2] });
    leave();
    await draw();
    expect(sendButton()?.textContent).toBe("Send to agent @LK-214");
  });

  it("goes to who is on the task by then where nothing was left to send", async () => {
    const { draw, become } = await drawn();
    await become({ on: [2] });
    leave();
    await draw();
    expect(sendButton()?.textContent).toBe("Send to agent @LK-lead");
  });

  it("chooses no agent by itself that has ended", async () => {
    await drawn({ states: ["lost"] });
    expect([sendButton()?.textContent, element.textContent.includes("Choose an agent")]).toEqual([
      "Send",
      true,
    ]);
  });

  it("says that the agent they go to has ended since", async () => {
    const { become } = await drawn();
    await become({ on: [1], states: ["lost"] });
    expect(element.textContent).toContain("isn't running. It gets them once it is started again.");
  });

  it("goes on with a send, and who it goes to, as it moves from beside the page to over it", async () => {
    const reply = Promise.withResolvers<unknown>();
    const { draw, sent } = await drawn({ reply: () => reply.promise });
    await pick("After a day");
    await press("Send to");
    await draw({ stands: "over" });
    await draw({ stands: beside });
    await press("Send to");
    await act(async () => reply.resolve({ messageId: wireId("msg", 1) }));
    expect([sent().length, sendButton()?.textContent, count()]).toEqual([
      1,
      "Send to agent @LK-214",
      "1 of 3 answered",
    ]);
  });

  it("takes no press on what sends as the sheet comes up, where the button was that brought it", async () => {
    const { draw } = await drawn({ on: [1] });
    await draw({ asks: { ...asks, decisions: asks.decisions.slice(0, 1) } });
    await pick("After a day");
    await press("Send to");
    await press("When is the cart cleared?");
    await press("Answer again");
    await pick("Once it is paid");
    await draw({ stands: "over" });
    await press("Review and send");
    expect(named("Send to")?.disabled).toBe(true);
    await vi.waitFor(() => expect(named("Send to")?.disabled).toBe(false), { timeout: 3000 });
  });

  it("sends by Enter with Ctrl what Send would, from the words and the title, and nothing before", async () => {
    const { sent } = await drawn();
    act(() => element.querySelector<HTMLElement>(".answers-title")?.focus());
    await sendByKey();
    const before = sent().length;
    await write("Once it is paid, please.");
    act(() => element.querySelector("textarea")?.focus());
    await sendByKey();
    await sendByKey();
    expect([before, sent().length, count()]).toEqual([0, 1, "1 of 3 answered"]);
  });

  it("sends by no key from a button that does something else", async () => {
    const { sent } = await drawn();
    await pick("After a day");
    act(() => named("Accept")?.focus());
    await sendByKey();
    expect([sent().length, count()]).toEqual([0, "1 of 3 answered"]);
  });

  it("sends by a key from the sheet only once it shows all of the answers, and is still", async () => {
    const { draw, sent } = await drawn();
    await pick("After a day");
    await draw({ stands: "over" });
    await press("Answer");
    act(() => element.querySelector<HTMLElement>(".answers-title")?.focus());
    await soon();
    await soon();
    await sendByKey();
    const half = sent().length;
    await act(async () => element.querySelector<HTMLElement>(".answers-handle")?.click());
    await sendByKey();
    const early = sent().length;
    await vi.waitFor(() => expect(named("Send to")?.disabled).toBe(false), { timeout: 3000 });
    await sendByKey();
    expect([half, early, sent().length]).toEqual([0, 0, 1]);
  });

  it("goes to the agent that asked, and says that its question closes with the last answer", async () => {
    const { draw, onOther } = await drawn({ on: [1, 2] });
    await draw({ asks: { ...asks, asked: [askedBy(2, "1", "2")] } });
    expect([count(), sendButton()?.textContent]).toEqual([
      "2 of 3 answered",
      "Send to agent @LK-lead",
    ]);
    expect(lines()).toEqual(["Answered", "Not answered"]);
    await press("Who hears");
    await pick("Nobody");
    expect(told()).toEqual(["This closes agent @LK-lead's question in Needs you."]);
    await act(async () => sendButton()?.click());
    expect(onOther).toHaveBeenCalledOnce();
  });

  it("says which question stays open, and which agent is told that others got the answers", async () => {
    const { draw } = await drawn({ on: [1] });
    await draw({ asks: { ...asks, asked: [askedBy(1), askedBy(2, "2", "3")] } });
    expect(told()).toEqual([]);
    await pick("After a day");
    expect(told()).toEqual([
      "agent @LK-214's question stays in Needs you until the rest is answered.",
      "This closes agent @LK-lead's question in Needs you, and tells it that you answered.",
    ]);
  });

  it("says that nothing is left to answer of a question whose open decisions are gone", async () => {
    const { draw } = await drawn();
    await draw({ asks: { ...asks, asked: [askedBy(1, "1", "2", "3")] }, hand: null });
    expect(element.textContent).toContain("Nothing is left to answer here.");
    expect(named("Send to")).toBeUndefined();
  });

  it("doesn't say so while what was sent isn't counted yet", async () => {
    const { draw } = await drawn({ on: [1] });
    await draw({
      asks: { ...asks, asked: [askedBy(1, "1", "2")] },
      hand: { number: 3, goes: false },
    });
    await pick("Nobody");
    await press("Send to");
    expect([count(), element.textContent.includes("Nothing is left")]).toEqual([
      "All answered",
      false,
    ]);
  });

  it("keeps in mind what was answered elsewhere once the question about the page is closed", async () => {
    const { draw } = await drawn({ on: [1] });
    await draw({
      asks: { ...asks, asked: [askedBy(1, "1", "2")] },
      hand: { number: 3, goes: false },
    });
    await pick("Nobody");
    await press("Send to");
    await draw({ asks });
    expect([count(), lines()]).toEqual(["All answered", ["Answered", "Answered", "Nobody · sent"]]);
    await draw({ asks: { ...asks, asked: [askedBy(2)] }, readAt: Date.now() + 1000 });
    expect(count()).toBe("0 of 3 answered");
  });

  it("sends the same once more where no reply came, though less is open by then", async () => {
    const reply = vi.fn<() => unknown>(() => ({ messageId: wireId("msg", 1) }));
    reply.mockImplementationOnce(() => {
      throw new Error("cut off");
    });
    const { draw, sent } = await drawn({ reply });
    await pick("After a day");
    await press("Send to");
    await draw({ asks: { ...asks, asked: [askedBy(1, "1", "2")] } });
    await press("Send to");
    const [first, second] = sent();
    expect(second).toEqual(first);
    expect([sent().length, count()]).toEqual([2, "2 of 3 answered"]);
  });

  it("names what is wrong with what the page asks", async () => {
    const { draw } = await drawn();
    const mistakes = [
      { number: 4, question: "Why?", says: "it has one answer" },
      { number: null, question: null, says: "an answer stands before the first" },
    ];
    await draw({ asks: { ...asks, mistakes } });
    expect(element.textContent).toContain("4. Why? can't be answered here: it has one answer.");
    expect(element.textContent).toContain("what the page asks: an answer stands before the first.");
    await draw({ asks: { ...asks, decisions: [], mistakes } });
    expect([count(), named("Send")]).toEqual([undefined, undefined]);
  });

  it("goes on to the next open decision once a pick was seen, and the page with it, but not from where a key picks, or the person is writing or went elsewhere", async () => {
    const { draw, hand } = await drawn();
    await press("Does the bank's reason show?");
    await pressOption("No");
    expect(atHand()).toBe("2");
    await soon();
    expect([atHand(), hand()]).toEqual(["3", { number: 3, goes: true }]);
    expect(document.activeElement?.textContent).toBe("3Who hears of a refused card?");
    await pressOption("Nobody");
    await soon();
    expect([atHand(), hand()]).toEqual(["1", { number: 1, goes: true }]);
    await pick("After a day");
    await soon();
    expect([atHand(), count()]).toEqual(["1", "3 of 3 answered"]);
    await write("on a Monday");
    await pressOption("Once it is paid");
    await soon();
    expect(atHand()).toBe("1");
    await press("Does the bank's reason show?");
    await pressOption("Yes");
    // Pressed in the page.
    await draw({ hand: { number: 1, goes: false } });
    await soon();
    expect(atHand()).toBe("1");
    await press("Does the bank's reason show?");
    await pressOption("No");
    await soon();
    expect(atHand()).toBeUndefined();
  });

  it("has the decision at hand that is pressed in the page, and leaves the focus there", async () => {
    const { draw } = await drawn();
    await draw({ hand: { number: 2, goes: false } });
    expect([atHand(), document.activeElement]).toEqual(["2", document.body]);
  });

  it("is put away by its corner", async () => {
    const { onHide } = await drawn();
    await act(async () =>
      element.querySelector<HTMLElement>('[aria-label="Hide your answers"]')?.click(),
    );
    expect(onHide).toHaveBeenCalledOnce();
  });
});
