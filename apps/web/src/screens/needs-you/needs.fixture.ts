import type { NeedRow, PresetDefinition, ViewBody } from "@bazhen/protocol/web";
import { type ReactNode, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { vi } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { DETAILS_PANE } from "../../shell/ScrollPane.tsx";
import { ToastsProvider } from "../../shell/toasts.tsx";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";

const MESSAGE = `msg_${"0".repeat(12)}7${"0".repeat(3)}8${"0".repeat(15)}`;

/** What the daemon answers an action: a message for a reply or a resend, as theirs carry one. */
export function answered(path: string) {
  return /\/(?:reply|resend)$/.test(path) ? { eventIds: [], messageId: MESSAGE } : { eventIds: [] };
}

/** The fields of a row about the agent named `name`, of `project`. */
export const agentOf = (name: string, project = "web") => ({
  agentId: wireId("agent", 1),
  agentLabel: `@${name}`,
  agentShortLabel: `@${name}`,
  project,
});

/** The fields of a row about no agent: a notice's. */
export const NOTICE = {
  source: "notice",
  agentId: null,
  agentLabel: null,
  agentShortLabel: null,
  project: null,
} as const;

/** What an approval's detail says besides, where it says nothing more. */
export const NO_MORE = {
  input: [],
  says: null,
  titled: false,
} satisfies Partial<NonNullable<NeedRow["detail"]>>;

type Input = NonNullable<NeedRow["detail"]>["input"][number];

/** One thing a tool is called with, whole and harmless, or what `over` makes of it. */
export const inputOf = (name: string, text: string, over: Partial<Input> = {}): Input => ({
  name,
  text,
  cut: false,
  loosens: false,
  ...over,
});

/** An open approval of agent "api" of "web", or what `over` makes of it. */
export function needRow(id: string, over: Partial<NeedRow> = {}): NeedRow {
  return {
    actions: [],
    ...agentOf("api"),
    answersInTerminal: false,
    agentPlace: "here",
    closeText: null,
    closedAt: null,
    detail: null,
    id,
    kind: "approval",
    label: "Approval",
    openedAt: "2026-12-20T10:00:00Z",
    openedEvent: 1,
    refusesAt: null,
    reopenable: false,
    source: "attention",
    summary: `Allow ${id}`,
    summaryCut: false,
    tone: "attention",
    unanswered: false,
    ...over,
  };
}

/** A body of needs_you with these rows, `openCount` open in all, opened by `openings`, and
 * those nobody answered closed at `unansweredAt`. */
export function needsBody(
  open: readonly NeedRow[],
  closed: readonly NeedRow[] = [],
  closedCount = closed.length,
  openCount = open.length,
  openings = open.filter((row) => row.source === "attention").map((row) => row.openedEvent),
  unansweredAt: readonly string[] = [],
): ViewBody {
  return {
    fields: { closedCount, openCount, openings, unansweredAt },
    lists: { open: [...open], closed: [...closed] },
  };
}

/**
 * A page of its own with stores over a fake client, `answer` making each action's reply and
 * `presets` those read already (null for none read yet), a fake host, and the shell's toasts. `unmount` ends every page `mount` made; a test file calls it after each test.
 */
export function mounted() {
  const roots: Root[] = [];
  const mount = (
    answer: (path: string) => unknown = answered,
    presets?: readonly PresetDefinition[] | null,
  ) => {
    const fake = fakeSubjects(answer, undefined, true, presets);
    const host = fakeHost();
    const element = document.createElement("div");
    document.body.append(element);
    const root = createRoot(element);
    roots.push(root);
    const render = (node: ReactNode) =>
      act(() =>
        root.render(
          createElement(
            HostContext,
            { value: host.host },
            createElement(fake.Provide, null, createElement(ToastsProvider, null, node)),
          ),
        ),
      );
    return { fake, host, element, render };
  };
  const unmount = () => {
    for (const root of roots.splice(0)) act(() => root.unmount());
    document.body.replaceChildren();
  };
  return { mount, unmount };
}

/** A page of the notebook that the row `id` asks about, with `count` decisions, those `done` answered. */
export const askedPage = (id: string, count: number, done: number[] = []) => {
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

/** Presses `button` as a finger, pen or mouse does; `.click()` is a screen reader's press. */
export async function point(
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

/**
 * How far what scrolls the cards on `node`, drawn into `page`, goes for a reply's box 60 px past its
 * end, as it gets smaller in a window `width` wide.
 */
export function scrolledIn(
  { fake, element, render }: ReturnType<ReturnType<typeof mounted>["mount"]>,
  node: ReactNode,
  width: number,
) {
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
  render(node);
  const asked = needRow("a", { kind: "question", actions: ["reply"] });
  act(() => fake.view(fake.subOf("needs_you"), needsBody([asked])));
  const pane = element.querySelector<HTMLElement>(`.bz-scroll-pane, .${DETAILS_PANE}`);
  const field = element.querySelector("textarea");
  if (pane === null || field === null) throw new Error("no box in a pane");
  pane.style.overflowY = "auto";
  vi.spyOn(pane, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 100, 300, 200));
  vi.spyOn(field, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 320, 300, 40));
  act(() => field.focus());
  act(() => {
    for (const tell of told) tell();
  });
  return pane.scrollTop;
}
