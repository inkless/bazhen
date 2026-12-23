import { type ReactNode, createElement } from "react";
import { wireId } from "../../subjects/subjects.fixture.ts";
import type { mounted } from "../needs-you/needs.fixture.ts";
import { settle, taken } from "./forms.fixture.ts";
import type { TaskAgent } from "./sections.ts";
import type { ReadTask } from "./TaskPage.tsx";
import { holderRow, pastRow, readTask, taskAgent } from "./tasks.fixture.ts";

type Task = NonNullable<Parameters<typeof readTask>[0]>;

/** What a test's component is drawn with: the task, and the fleet's agents. */
export type Acting = { task: ReadTask; agents: readonly TaskAgent[] };

/** "Sync", which agent 1 is on, and once that agent is taken off. */
export const HELD = { card: { title: "Sync" }, holders: [holderRow(1)] } satisfies Task;
export const FREE = { ...HELD, holders: [], past: [pastRow(1, "unassigned")] } satisfies Task;

/**
 * Draws `Component` for a task, with lark-1 and lark-2 in the fleet, each action answered by
 * `answer`. `show` and `fleet` draw it again as the views change.
 */
export const actingOn =
  (mount: ReturnType<typeof mounted>["mount"], Component: (props: Acting) => ReactNode) =>
  async (task: Task = HELD, answer: (path: string) => unknown = taken) => {
    const { fake, render } = mount(answer);
    let shown: Task = task;
    let live = [2, 1];
    const draw = () =>
      render(
        createElement(Component, {
          task: readTask(shown),
          agents: live.map((n) => taskAgent(wireId("agent", n), { name: `lark-${n}` })),
        }),
      );
    draw();
    await settle();
    return {
      show: (next: Task) => {
        shown = next;
        draw();
      },
      fleet: (...agents: number[]) => {
        live = agents;
        draw();
      },
      /** Each action posted: its verb, its body and its key. */
      posted: () =>
        fake.sent.flatMap((s) =>
          s.type === "act" ? [[s.path.split("/").at(-1), s.body, s.key]] : [],
        ),
    };
  };
