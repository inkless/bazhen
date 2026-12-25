import type { NeedRow, RoleDefinition, ViewBody } from "@bazhen/protocol/web";
import { type ReactNode, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { ToastsProvider } from "../../shell/toasts.tsx";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";

const MESSAGE = `msg_${"0".repeat(12)}7${"0".repeat(3)}8${"0".repeat(15)}`;

/** What the daemon answers an action: a message for a reply or a resend, as theirs carry one. */
export function answered(path: string) {
  return /\/(?:reply|resend)$/.test(path) ? { eventIds: [], messageId: MESSAGE } : { eventIds: [] };
}

/** A paired phone, as a notice names it. */
export const DEVICE = {
  id: `dev_${"0".repeat(12)}7${"0".repeat(3)}8${"0".repeat(15)}`,
  name: "Pixel",
  origin: "http://bazhen.local:7900",
  address: "192.168.1.20",
};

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

/** An open approval of agent "api" of "web", or what `over` makes of it. */
export function needRow(id: string, over: Partial<NeedRow> = {}): NeedRow {
  return {
    actions: [],
    ...agentOf("api"),
    answersInTerminal: false,
    closeText: null,
    closedAt: null,
    detail: null,
    device: null,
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
 * `roles` those read already (null for none read yet), a fake host, and the shell's toasts. `unmount` ends every page `mount` made; a test file calls it after each test.
 */
export function mounted() {
  const roots: Root[] = [];
  const mount = (
    answer: (path: string) => unknown = answered,
    roles?: readonly RoleDefinition[] | null,
  ) => {
    const fake = fakeSubjects(answer, undefined, true, roles);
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
