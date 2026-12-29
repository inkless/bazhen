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
  const onShow = vi.fn<(number: number) => void>();
  const onOther = vi.fn<() => void>();
  let props: AnswersProps = {
    place: "tasks/LK-214/decide.html",
    asks,
    of: OF,
    stands: beside,
    width: null,
    asked: null,
    onShow,
    onOther,
  };
  const draw = (over: Partial<AnswersProps> = {}) => {
    props = { ...props, ...over };
    return act(async () =>
      root.render(createElement(fake.Provide, null, createElement(Answers, props))),
    );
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
  return { draw, sent, become, onShow, onOther };
}

/** The person leaves the page; they come back to it as it is drawn again. */
function leave() {
  act(() => root.unmount());
  const under = document.createElement("div");
  element.append(under);
  root = createRoot(under);
}

/** What `asks` is once decision 1 is what `over` has it, which another hash stands for. */
const changed = (over: Partial<PageDecisions["decisions"][number]>): PageDecisions => {
  const [first, ...rest] = asks.decisions;
  return { ...asks, decisions: [{ ...first!, ...over, shown: "4".repeat(64) }, ...rest] };
};

const named = (words: string) =>
  [...element.querySelectorAll("button")].find((one) => one.textContent.includes(words));
/** What sends them in the sheet, which stands outside `element`. */
const inSheet = () => [...document.querySelectorAll("button")].at(-1);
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
/** Writes `text` in the first field, that of decision 1. */
const write = (text: string) =>
  act(async () => {
    const area = element.querySelector("textarea");
    Reflect.set(HTMLTextAreaElement.prototype, "value", text, area);
    area?.dispatchEvent(new Event("input", { bubbles: true }));
  });
const count = () => element.querySelector('[role="status"]')?.textContent;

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
    await press("Accept all");
    const picked = [...element.querySelectorAll<HTMLInputElement>("input:checked")];
    expect(picked.map((one) => one.closest("label")?.textContent)).toEqual([
      "Once it is paidRecommendeda refused card leaves it as it was",
      "YesRecommendedbeside the card",
    ]);
    expect([count(), sent().length, named("Accept all")]).toEqual([
      "2 of 3 answered",
      0,
      undefined,
    ]);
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

  it("goes on with a send, and who it goes to, as it moves from beside the page to under it", async () => {
    const reply = Promise.withResolvers<unknown>();
    const { draw, sent } = await drawn({ reply: () => reply.promise });
    await pick("After a day");
    await press("Send to");
    await draw({ stands: "under" });
    await draw({ stands: beside });
    await press("Send to");
    await act(async () => reply.resolve({ messageId: wireId("msg", 1) }));
    expect([sent().length, sendButton()?.textContent, count()]).toEqual([
      1,
      "Send to agent @LK-214",
      "1 of 3 answered",
    ]);
  });

  it("takes no press on what sends as the sheet opens, where the bar's button was", async () => {
    const { draw } = await drawn();
    await pick("After a day");
    await draw({ stands: "under" });
    await press("Answer");
    expect([inSheet()?.textContent, inSheet()?.disabled]).toEqual(["Send to agent @LK-214", true]);
    await vi.waitFor(() => expect(inSheet()?.disabled).toBe(false), { timeout: 3000 });
    await draw({ stands: beside });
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

  it("takes the focus to the decision whose link in the page was clicked, and shows one there", async () => {
    const { draw, onShow } = await drawn();
    await draw({ asked: { number: 2 } });
    expect(document.activeElement?.closest("[data-number]")?.getAttribute("data-number")).toBe("2");
    await press("3. Who hears");
    expect(onShow.mock.calls).toEqual([[3]]);
  });

  it("takes the focus there too where the panel was put away, once it is back", async () => {
    const { draw } = await drawn();
    await draw({ stands: "away" });
    expect(element.textContent).toBe("");
    await draw({ asked: { number: 2 } });
    await draw({ stands: beside });
    expect(document.activeElement?.closest("[data-number]")?.getAttribute("data-number")).toBe("2");
  });
});
