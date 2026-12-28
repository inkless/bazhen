/**
 * What a history entry keeps: the paths behind its page, which its way back and those after it lead
 * through. Its own is never among them, and none is twice, so ways back always come to an end.
 */
interface Behind {
  /** The last of them, where its way back leads. */
  readonly from: string;
  /** Those before it, the last one last; an entry of a page loaded before they were kept has none. */
  readonly before?: readonly string[];
}

/** What an entry of an agent says of the file last open in its Details. */
export type FileStands =
  /** The entry is the agent's own, and the file is open in them once they are seen. */
  | "waits"
  /** The file was opened there as the person came to the agent, not by a link to it. */
  | "recalled";

/** The most paths an entry keeps. */
const MOST_BEHIND = 20;

const isBehind = (state: unknown): state is Behind =>
  typeof state === "object" && state !== null && "from" in state && typeof state.from === "string";

const isPath = (path: unknown): path is string => typeof path === "string";

/** The paths behind the page, the last one last. */
export function currentBehind(): readonly string[] {
  const state: unknown = window.history.state;
  if (!isBehind(state)) return [];
  const before: unknown = state.before;
  return [...(Array.isArray(before) ? before.filter(isPath) : []), state.from];
}

/** What an entry with `behind` behind its page keeps, and how its agent's file stands; null for nothing. */
export function entryOf(behind: readonly string[], stands?: FileStands): object | null {
  const from = behind.at(-1);
  const file = stands && { stands };
  if (from === undefined) return file ?? null;
  const before = behind.slice(-MOST_BEHIND, -1);
  return { from, ...(before.length > 0 && { before }), ...file };
}

/** Whether the file of the page's entry `stands` so. */
export function fileStands(stands: FileStands): boolean {
  const state: unknown = window.history.state;
  return (
    typeof state === "object" && state !== null && "stands" in state && state.stands === stands
  );
}
