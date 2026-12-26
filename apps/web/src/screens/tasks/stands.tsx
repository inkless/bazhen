import type { TaskStands } from "@bazhen/protocol/web";
import type { Tone } from "@bazhen/web-ui/tone.ts";
import type { SubtaskRow } from "../../subjects/task.ts";

export type Chip = { tone: Tone; label: string };

/** Where an open task stands, in the Tasks screen's words. */
export const STANDS: Readonly<Record<TaskStands, Chip>> = {
  held: { tone: "accent", label: "In progress" },
  available: { tone: "neutral", label: "Available" },
  put_off: { tone: "neutral", label: "Backlog" },
};

const ENDS: Readonly<Record<Exclude<SubtaskRow["state"], "open">, Chip>> = {
  done: { tone: "positive", label: "Done" },
  cancelled: { tone: "neutral", label: "Cancelled" },
};

/** What a task's chip says; none for an open one that doesn't say where it stands. */
export function chipOf({ state, stands }: Pick<SubtaskRow, "state" | "stands">): Chip | null {
  if (state !== "open") return ENDS[state];
  return stands === null ? null : STANDS[stands];
}

/** The same as a word in its tone, where a chip on each row would be too many. */
export const Word = ({ tone, label }: Chip) => (
  <span className="task-word" data-tone={tone}>
    {label}
  </span>
);
