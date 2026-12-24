import type { TuiTheme } from "@bazhen/protocol/web";
import { useRef, useState } from "react";
import { type ShellActions, useShellActions } from "../../subjects/shells.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";

/** How Settings draws the running shells in a theme, and what it says of those that kept theirs. */
export interface ShellsTheme {
  /** Why some shells aren't in the theme last chosen; null while nothing is known to be wrong. */
  readonly problem: string | null;
  /** Draws the running shells in the theme chosen; null, for the default, leaves them as they are. */
  readonly choose: (theme: TuiTheme | null) => void;
}

const keptWords = (count: number) =>
  count === 1 ? "1 shell kept its old colors." : `${count} shells kept their old colors.`;

/** Draws the running shells in `theme`: null once all are, or why some aren't. */
async function drawn(actions: ShellActions, theme: TuiTheme): Promise<string | null> {
  try {
    const kept = await actions.drawIn(theme, actions.newKey());
    return kept === 0 ? null : keptWords(kept);
  } catch (error) {
    return `The running shells may have kept their old colors. ${failureOf(error)}`;
  }
}

/**
 * Has the shells follow the theme chosen here. Choices are asked for one at a time, as two sent
 * together could arrive the other way round, and one no longer the last is left out.
 */
export function useShellsTheme(): ShellsTheme {
  const actions = useShellActions();
  const [problem, setProblem] = useState<string | null>(null);
  const last = useRef<{ readonly theme: TuiTheme | null }>({ theme: null });
  const queue = useRef(Promise.resolve());
  const choose = (theme: TuiTheme | null) => {
    const choice = { theme };
    last.current = choice;
    setProblem(null);
    if (theme === null) return;
    queue.current = queue.current.then(async () => {
      if (last.current !== choice) return;
      const said = await drawn(actions, theme);
      if (last.current === choice) setProblem(said);
    });
  };
  return { problem, choose };
}
